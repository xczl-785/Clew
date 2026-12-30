//! OAuth authority for explicitly configured HTTP MCP resources. It never opens
//! a browser, installs a grant, approves a tool, or replays a tool request.

mod callback;
mod discovery;
pub mod github_device;
pub mod google;
mod http;
mod tokens;

pub(super) use discovery::{has_bearer_challenge, insufficient_scope};
pub(super) use http::{FakeIpScope, PublicDnsFailure, build_resource_client, strict_endpoint};
pub(crate) use http::{fetch_public_metadata, public_metadata_url};

use super::{McpOwner, McpServerConfig};
use crate::TurnCancellation;
use futures::future::BoxFuture;
use reqwest::header::HeaderValue;
use serde::{Deserialize, Serialize};
use std::{fmt, future::Future, time::Duration};
use tokio::time::Instant;
use url::Url;

const NETWORK_DEADLINE: Duration = Duration::from_secs(15);
const CALLBACK_DEADLINE: Duration = Duration::from_secs(300);

// The repository Cargo configuration supplies the public identity for local and release builds.
const PUBLISHED_CLIENT_METADATA_URL: Option<&str> = option_env!("CLEW_MCP_CIMD_URL");

/// HTTP-only public-client registration. No secret or arbitrary auth endpoint.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OAuthConfig {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issuer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
}

impl OAuthConfig {
    fn validate(&self) -> Result<(), OAuthError> {
        if let Some(issuer) = self.issuer.as_deref() {
            http::strict_issuer(issuer)?;
        }
        if self
            .client_id
            .as_deref()
            .is_some_and(|id| self.issuer.is_none() || !tokens::valid_client(id))
        {
            return Err(OAuthError::InvalidConfiguration);
        }
        Ok(())
    }
}

/// The application scopes its vault to a separate, trusted local config
/// namespace. This binding is the exact saved server within that namespace.
#[derive(Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OAuthBinding {
    server_id: String,
    resource: String,
    config: OAuthConfig,
}

impl fmt::Debug for OAuthBinding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthBinding")
            .field("server_id", &self.server_id)
            .finish_non_exhaustive()
    }
}

impl OAuthBinding {
    pub fn for_server(id: &str, server: &McpServerConfig) -> Result<Option<Self>, OAuthError> {
        let endpoint = server
            .endpoint(id)
            .map_err(|_| OAuthError::InvalidConfiguration)?;
        if let super::config::Target::OAuthHttp { binding, .. } = endpoint.target {
            Ok(Some(binding))
        } else {
            Ok(None)
        }
    }

    pub(super) fn new(id: &str, resource: &Url, config: &OAuthConfig) -> Result<Self, OAuthError> {
        config.validate()?;
        http::strict_endpoint(resource.as_str())?;
        Ok(Self {
            server_id: id.into(),
            resource: resource.as_str().into(),
            config: config.clone(),
        })
    }

    pub fn server_id(&self) -> &str {
        &self.server_id
    }
    pub fn resource(&self) -> &str {
        &self.resource
    }
    pub fn config(&self) -> &OAuthConfig {
        &self.config
    }
}

/// Candidate or stored credential, never a GUI/result/log payload. Plaintext
/// serialization is for the host's dedicated protected store only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OAuthGrant {
    binding: OAuthBinding,
    issuer: String,
    client_id: String,
    token_endpoint: String,
    access: String,
    refresh: Option<String>,
    expires_at: Option<u64>,
    scopes: Vec<String>,
}

impl fmt::Debug for OAuthGrant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthGrant").finish_non_exhaustive()
    }
}

impl OAuthGrant {
    pub fn binding(&self) -> &OAuthBinding {
        &self.binding
    }
    pub fn issuer(&self) -> &str {
        &self.issuer
    }
    pub fn client_id(&self) -> &str {
        &self.client_id
    }
    pub fn access_token(&self) -> &str {
        &self.access
    }
    pub fn refresh_token(&self) -> Option<&str> {
        self.refresh.as_deref()
    }
    /// A resource rejected this access token. Keep the grant for the next request.
    pub fn expire_access(&mut self) {
        self.expires_at = Some(0);
    }
    pub fn expires_at(&self) -> Option<u64> {
        self.expires_at
    }
    pub fn scopes(&self) -> &[String] {
        &self.scopes
    }
}

/// A ready bearer from the host, scoped to one grant epoch. A refresh of that
/// grant may rotate access without changing the epoch; a login/logout replaces it.
#[derive(Clone)]
pub struct OAuthAccess {
    pub(super) header: HeaderValue,
    epoch: u64,
}

impl OAuthAccess {
    pub fn new(token: &str, grant_epoch: u64) -> Result<Self, OAuthError> {
        if !tokens::valid_access(token) {
            return Err(OAuthError::InvalidToken);
        }
        let mut header = HeaderValue::from_str(&format!("Bearer {token}"))
            .map_err(|_| OAuthError::InvalidToken)?;
        header.set_sensitive(true);
        Ok(Self {
            header,
            epoch: grant_epoch,
        })
    }

    pub(crate) fn authorization_header(&self) -> HeaderValue {
        self.header.clone()
    }

    pub fn grant_epoch(&self) -> u64 {
        self.epoch
    }

    /// Check the exact sent access token without exposing the bearer header.
    pub fn matches_token(&self, token: &str) -> bool {
        self.header.as_bytes().strip_prefix(b"Bearer ") == Some(token.as_bytes())
    }
}

pub enum OAuthRejection<'a> {
    Grant {
        binding: &'a OAuthBinding,
        access: &'a OAuthAccess,
    },
    Bearer {
        id: &'a str,
        url: &'a Url,
        reference: &'a str,
        access: &'a OAuthAccess,
    },
}

pub trait OAuthAuthContext: Send + Sync {
    fn google_current<'a>(&'a self, _binding: &'a super::GoogleBinding) -> BoxFuture<'a, bool> {
        Box::pin(async { false })
    }
    fn google_access<'a>(
        &'a self,
        _binding: &'a super::GoogleBinding,
        _name: &'a str,
        _rejected: Option<&'a str>,
    ) -> BoxFuture<'a, Result<String, OAuthError>> {
        Box::pin(async { Err(OAuthError::Required) })
    }

    /// Load the bound bearer without initiating a refresh, including for session cleanup.
    fn protected_bearer<'a>(
        &'a self,
        _id: &'a str,
        _url: &'a Url,
        _reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        Box::pin(async { Ok(None) })
    }
    /// Only active requests may rotate credentials. Static bearers need no refresh.
    fn request_bearer<'a>(
        &'a self,
        id: &'a str,
        url: &'a Url,
        reference: &'a str,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        self.protected_bearer(id, url, reference)
    }
    /// Load or proactively refresh the actual grant. This is not a login action.
    fn access<'a>(
        &'a self,
        binding: &'a OAuthBinding,
        cancel: &'a TurnCancellation,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>>;

    /// Record an observed rejection in the owning protected-credential context.
    /// Stateless contexts leave their credentials untouched.
    fn mark_rejected<'a>(&'a self, _rejection: OAuthRejection<'a>) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }

    /// Recheck the durable binding/epoch at the actual send boundary. No remote
    /// operation or refresh is allowed from this method.
    fn current<'a>(
        &'a self,
        binding: &'a OAuthBinding,
        grant_epoch: u64,
    ) -> BoxFuture<'a, Result<bool, OAuthError>>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthError {
    InvalidConfiguration,
    PolicyDenied,
    Required,
    InsufficientScope,
    DiscoveryUnavailable,
    NetworkDns,
    NetworkPublicDns,
    NetworkProxy,
    InvalidResource,
    BindingChanged,
    PkceUnsupported,
    ClientRegistrationUnsupported,
    RegistrationFailed,
    CallbackUnavailable,
    CallbackDenied,
    ExchangeFailed,
    InvalidToken,
    RefreshRejected,
    RefreshUnconfirmed,
    Timeout,
    Cancelled,
    Storage,
}

impl OAuthError {
    fn during_stage(self, default: Self) -> Self {
        match self {
            Self::NetworkDns
            | Self::NetworkPublicDns
            | Self::NetworkProxy
            | Self::PolicyDenied
            | Self::Timeout => self,
            _ => default,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidConfiguration => "OAuthInvalidConfiguration",
            Self::PolicyDenied => "OAuthPolicyDenied",
            Self::Required => "OAuthRequired",
            Self::InsufficientScope => "OAuthInsufficientScope",
            Self::DiscoveryUnavailable => "OAuthDiscoveryUnavailable",
            Self::NetworkDns => "OAuthNetworkDns",
            Self::NetworkPublicDns => "OAuthNetworkPublicDns",
            Self::NetworkProxy => "OAuthNetworkProxy",
            Self::InvalidResource => "OAuthInvalidResource",
            Self::BindingChanged => "OAuthBindingChanged",
            Self::PkceUnsupported => "OAuthPkceUnsupported",
            Self::ClientRegistrationUnsupported => "OAuthClientRegistrationUnsupported",
            Self::RegistrationFailed => "OAuthRegistrationFailed",
            Self::CallbackUnavailable => "OAuthCallbackUnavailable",
            Self::CallbackDenied => "OAuthCallbackDenied",
            Self::ExchangeFailed => "OAuthExchangeFailed",
            Self::InvalidToken => "OAuthInvalidToken",
            Self::RefreshRejected => "OAuthRefreshRejected",
            Self::RefreshUnconfirmed => "OAuthRefreshUnconfirmed",
            Self::Timeout => "OAuthTimeout",
            Self::Cancelled => "OAuthCancelled",
            Self::Storage => "OAuthStorage",
        }
    }
}

impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for OAuthError {}

/// Only the application may enter these network operations after the explicit
/// user intent (login/logout) or a valid existing grant (refresh).
#[derive(Clone)]
pub struct OAuthClient {
    http: http::Http,
    client_metadata_url: Option<&'static str>,
}

impl OAuthClient {
    pub fn new() -> Result<Self, OAuthError> {
        Self::with_scope(None)
    }

    /// Select the network policy from the current saved owner, never a token
    /// record, challenge or dynamically discovered authorization server.
    pub fn for_binding(binding: &OAuthBinding, owner: &McpOwner) -> Result<Self, OAuthError> {
        let scope = match owner.catalog_entry(binding.server_id(), binding.resource()) {
            Some(entry) if entry.auth == crate::plugins::AuthKind::Oauth => Some(
                FakeIpScope::BuiltinOAuth(http::strict_endpoint(entry.endpoint)?.origin()),
            ),
            _ => None,
        };
        Self::with_scope(scope)
    }

    fn with_scope(scope: Option<FakeIpScope>) -> Result<Self, OAuthError> {
        Ok(Self {
            http: http::Http::new(scope)?,
            client_metadata_url: PUBLISHED_CLIENT_METADATA_URL.filter(|url| !url.is_empty()),
        })
    }

    /// Prepares a browser URL only after discovering an accepted issuer,
    /// binding the native callback, and choosing a public client registration.
    pub async fn begin_login(
        &self,
        binding: OAuthBinding,
        cancel: &TurnCancellation,
    ) -> Result<OAuthAttempt, OAuthError> {
        time_bound(cancel, NETWORK_DEADLINE, async {
            let discovered = discovery::discover(&self.http, &binding, None).await?;
            self.http
                .check_browser_endpoint(&discovered.authorize)
                .await?;
            // A saved, issuer-pinned registration is not replaced implicitly.
            // The portable CIMD uses a fixed redirect path, so require a
            // validated issuer in the response instead of a per-issuer path.
            let cimd = if binding.config.client_id.is_none()
                && discovered.client_metadata_document_supported
                && discovered.require_iss
            {
                self.client_metadata_url
                    .map(checked_client_metadata_url)
                    .transpose()?
            } else {
                None
            };
            let listener = match cimd {
                Some(_) => callback::Listener::bind_client_metadata().await?,
                None => callback::Listener::bind(&discovered.issuer).await?,
            };
            let client_id = match (binding.config.client_id.as_deref(), cimd) {
                (Some(id), _) | (None, Some(id)) => id.to_owned(),
                (None, None) => {
                    discovery::register(&self.http, &discovered, listener.redirect_uri()).await?
                }
            };
            let (url, state, verifier) =
                tokens::authorize(&binding, &discovered, &client_id, listener.redirect_uri())?;
            Ok(OAuthAttempt {
                http: self.http.clone(),
                binding,
                discovered,
                listener,
                client_id,
                url,
                state,
                verifier,
                callback_deadline: Instant::now() + CALLBACK_DEADLINE,
            })
        })
        .await
    }

    /// A host must own the durable refresh transaction before calling this.
    /// Revalidate the pinned issuer/resource/token endpoint before presenting
    /// the stored refresh token. A failed send is never silently tried again.
    pub async fn refresh(
        &self,
        grant: &OAuthGrant,
        cancel: &TurnCancellation,
    ) -> Result<OAuthGrant, OAuthError> {
        self.prepare_refresh(grant, cancel).await?.send().await
    }

    /// Acquire durable ownership only after discovery proves the issuer is
    /// still bound. A failed discovery cannot consume a rotating token.
    pub async fn prepare_refresh<'a>(
        &'a self,
        grant: &'a OAuthGrant,
        cancel: &'a TurnCancellation,
    ) -> Result<PreparedRefresh<'a>, OAuthError> {
        if grant.refresh.is_none() {
            return Err(OAuthError::Required);
        }
        let deadline = Instant::now() + NETWORK_DEADLINE;
        let current = time_bound_until(cancel, deadline, async {
            discovery::discover(&self.http, &grant.binding, Some(&grant.issuer)).await
        })
        .await?;
        if current.issuer != grant.issuer
            || current.token.as_str() != grant.token_endpoint
            || grant
                .binding
                .config
                .client_id
                .as_ref()
                .is_some_and(|id| &grant.client_id != id)
        {
            return Err(OAuthError::BindingChanged);
        }
        Ok(PreparedRefresh {
            http: &self.http,
            grant,
            cancel,
            deadline,
        })
    }

    #[cfg(test)]
    fn for_tests(client: reqwest::Client) -> Self {
        Self {
            http: http::Http::for_tests(client),
            client_metadata_url: None,
        }
    }
}

/// One issuer-validated, bounded token exchange.
pub struct PreparedRefresh<'a> {
    http: &'a http::Http,
    grant: &'a OAuthGrant,
    cancel: &'a TurnCancellation,
    deadline: Instant,
}

impl PreparedRefresh<'_> {
    pub async fn send(self) -> Result<OAuthGrant, OAuthError> {
        if self.cancel.is_cancelled() {
            return Err(OAuthError::Cancelled);
        }
        if Instant::now() >= self.deadline {
            return Err(OAuthError::Timeout);
        }
        tokio::select! {
            biased;
            _ = self.cancel.cancelled() => Err(OAuthError::RefreshUnconfirmed),
            _ = tokio::time::sleep_until(self.deadline) => Err(OAuthError::RefreshUnconfirmed),
            result = tokens::refresh(self.http, self.grant) => result,
        }
    }
}

fn checked_client_metadata_url(value: &str) -> Result<&str, OAuthError> {
    let url = http::strict_issuer(value).map_err(|_| OAuthError::InvalidConfiguration)?;
    if !tokens::valid_client(value) || url.path() == "/" || url.as_str() != value {
        return Err(OAuthError::InvalidConfiguration);
    }
    // Preserve the exact URL that the published document declares as client_id.
    Ok(value)
}

/// Unique in-memory attempt; dropping it closes the owned callback listener.
/// Its URL is for the explicit external browser only, never generic status.
pub struct OAuthAttempt {
    http: http::Http,
    binding: OAuthBinding,
    discovered: discovery::Discovered,
    listener: callback::Listener,
    client_id: String,
    url: Url,
    state: oauth2::CsrfToken,
    verifier: oauth2::PkceCodeVerifier,
    callback_deadline: Instant,
}

impl OAuthAttempt {
    pub fn authorization_url(&self) -> &str {
        self.url.as_str()
    }

    pub async fn complete(self, cancel: &TurnCancellation) -> Result<OAuthGrant, OAuthError> {
        let Self {
            http,
            binding,
            discovered,
            listener,
            client_id,
            state,
            verifier,
            callback_deadline,
            ..
        } = self;
        let redirect = listener.redirect_uri().to_owned();
        let code = time_bound_until(
            cancel,
            callback_deadline,
            listener.wait(&state, &discovered.issuer, discovered.require_iss),
        )
        .await?;
        let grant = time_bound(
            cancel,
            NETWORK_DEADLINE,
            tokens::exchange(
                &http, binding, discovered, client_id, &redirect, code, verifier,
            ),
        )
        .await?;
        if cancel.is_cancelled() {
            return Err(OAuthError::Cancelled);
        }
        Ok(grant)
    }
}

async fn time_bound<T>(
    cancel: &TurnCancellation,
    timeout: Duration,
    operation: impl Future<Output = Result<T, OAuthError>>,
) -> Result<T, OAuthError> {
    time_bound_until(cancel, Instant::now() + timeout, operation).await
}

async fn time_bound_until<T>(
    cancel: &TurnCancellation,
    deadline: Instant,
    operation: impl Future<Output = Result<T, OAuthError>>,
) -> Result<T, OAuthError> {
    tokio::select! {
        biased;
        _ = cancel.cancelled() => Err(OAuthError::Cancelled),
        _ = tokio::time::sleep_until(deadline) => Err(OAuthError::Timeout),
        result = operation => result,
    }
}

#[cfg(test)]
mod tests;
