//! oauth2 5 supplies the typed code/PKCE, token and revocation requests.
//! The Clew HTTP adapter supplies destination/failure policy and body limits.

use super::{
    OAuthBinding, OAuthError, OAuthGrant,
    discovery::{Discovered, checked_scopes},
    http::Http,
};
use oauth2::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, CsrfToken, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, RefreshToken, RequestTokenError, Scope, TokenResponse, TokenUrl,
    basic::{BasicClient, BasicErrorResponseType, BasicTokenResponse, BasicTokenType},
};
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

const MAX_TOKEN_BYTES: usize = 16 * 1024;

pub(super) fn valid_client(id: &str) -> bool {
    !id.is_empty() && id.len() <= 512 && id.bytes().all(|b| (0x21..=0x7e).contains(&b))
}

pub(super) fn valid_access(token: &str) -> bool {
    let body = token.trim_end_matches('=');
    !body.is_empty()
        && token.len() <= MAX_TOKEN_BYTES
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._~+/".contains(&b))
}

fn valid_refresh(token: &str) -> bool {
    !token.is_empty()
        && token.len() <= MAX_TOKEN_BYTES
        && token.bytes().all(|b| (0x20..=0x7e).contains(&b))
}

fn client(client_id: &str) -> Result<BasicClient, OAuthError> {
    if !valid_client(client_id) {
        return Err(OAuthError::InvalidConfiguration);
    }
    Ok(BasicClient::new(ClientId::new(client_id.to_owned())).set_auth_type(AuthType::RequestBody))
}

pub(super) fn authorize(
    binding: &OAuthBinding,
    meta: &Discovered,
    client_id: &str,
    redirect: &str,
) -> Result<(Url, CsrfToken, PkceCodeVerifier), OAuthError> {
    let client = client(client_id)?
        .set_auth_uri(
            AuthUrl::new(meta.authorize.to_string()).map_err(|_| OAuthError::InvalidResource)?,
        )
        .set_redirect_uri(
            RedirectUrl::new(redirect.into()).map_err(|_| OAuthError::CallbackUnavailable)?,
        );
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let mut request = client
        .authorize_url(CsrfToken::new_random)
        .set_pkce_challenge(challenge)
        .add_extra_param("resource", binding.resource());
    for scope in &meta.scopes {
        request = request.add_scope(Scope::new(scope.clone()));
    }
    let (url, state) = request.url();
    Ok((url, state, verifier))
}

pub(super) async fn exchange(
    http: &Http,
    binding: OAuthBinding,
    meta: Discovered,
    client_id: String,
    redirect: &str,
    code: AuthorizationCode,
    verifier: PkceCodeVerifier,
) -> Result<OAuthGrant, OAuthError> {
    let client = client(&client_id)?
        .set_token_uri(
            TokenUrl::new(meta.token.to_string()).map_err(|_| OAuthError::InvalidResource)?,
        )
        .set_redirect_uri(
            RedirectUrl::new(redirect.into()).map_err(|_| OAuthError::CallbackUnavailable)?,
        );
    let result = client
        .exchange_code(code)
        .set_pkce_verifier(verifier)
        .add_extra_param("resource", binding.resource())
        .request_async(&TokenHttp {
            http,
            rotating: false,
        })
        .await
        .map_err(|error| match error {
            RequestTokenError::Request(error) => error.during_stage(OAuthError::ExchangeFailed),
            _ => OAuthError::ExchangeFailed,
        })?;
    let mut grant = OAuthGrant {
        binding,
        issuer: meta.issuer,
        client_id,
        token_endpoint: meta.token.to_string(),
        access: String::new(),
        refresh: None,
        expires_at: None,
        scopes: meta.scopes,
    };
    fill(&mut grant, result, false)?;
    Ok(grant)
}

pub(super) async fn refresh(http: &Http, previous: &OAuthGrant) -> Result<OAuthGrant, OAuthError> {
    let refresh = previous
        .refresh
        .as_deref()
        .filter(|token| valid_refresh(token))
        .ok_or(OAuthError::Required)?;
    let refresh = RefreshToken::new(refresh.into());
    let client = client(&previous.client_id)?.set_token_uri(
        TokenUrl::new(previous.token_endpoint.clone()).map_err(|_| OAuthError::BindingChanged)?,
    );
    let result = client
        .exchange_refresh_token(&refresh)
        .add_extra_param("resource", previous.binding.resource())
        .request_async(&TokenHttp {
            http,
            rotating: true,
        })
        .await
        .map_err(|error| match error {
            RequestTokenError::ServerResponse(error)
                if *error.error() == BasicErrorResponseType::InvalidGrant =>
            {
                OAuthError::RefreshRejected
            }
            RequestTokenError::Request(error) => error,
            _ => OAuthError::RefreshUnconfirmed,
        })?;
    let mut grant = previous.clone();
    fill(&mut grant, result, true).map_err(|_| OAuthError::RefreshUnconfirmed)?;
    Ok(grant)
}

fn fill(
    grant: &mut OAuthGrant,
    token: BasicTokenResponse,
    rotation: bool,
) -> Result<(), OAuthError> {
    if token.token_type() != &BasicTokenType::Bearer || !valid_access(token.access_token().secret())
    {
        return Err(OAuthError::InvalidToken);
    }
    if let Some(refresh) = token.refresh_token() {
        if !valid_refresh(refresh.secret()) {
            return Err(OAuthError::InvalidToken);
        }
        grant.refresh = Some(refresh.secret().to_owned());
    }
    if let Some(requested) = token.scopes() {
        let scopes = checked_scopes(
            requested
                .iter()
                .map(|scope| scope.as_ref().to_owned())
                .collect(),
        )
        .map_err(|_| OAuthError::InvalidToken)?;
        if (rotation || !grant.scopes.is_empty())
            && scopes.iter().any(|scope| !grant.scopes.contains(scope))
        {
            return Err(OAuthError::InvalidToken);
        }
        grant.scopes = scopes;
    }
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| OAuthError::InvalidToken)?
        .as_secs();
    grant.expires_at = token
        .expires_in()
        .map(|duration| {
            now.checked_add(duration.as_secs())
                .ok_or(OAuthError::InvalidToken)
        })
        .transpose()?;
    grant.access = token.access_token().secret().to_owned();
    Ok(())
}

struct TokenHttp<'a> {
    http: &'a Http,
    rotating: bool,
}

impl<'a> oauth2::AsyncHttpClient<'a> for TokenHttp<'_> {
    type Error = OAuthError;
    type Future = futures::future::BoxFuture<'a, Result<oauth2::HttpResponse, Self::Error>>;

    fn call(&'a self, request: oauth2::HttpRequest) -> Self::Future {
        Box::pin(self.http.oauth2(request, self.rotating))
    }
}
