//! Sign in with ChatGPT account lifecycle. Tokens are never configuration or diagnostics.
//! Protocol reference: https://developers.openai.com/siwc/token-sharing-open-source/sign-in
mod login;
mod oidc;
mod storage;
#[cfg(test)]
mod tests;

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use ring::rand::SecureRandom;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use storage::{Record, Tokens};
use tracing::Instrument;
pub const MANAGE_USAGE_URL: &str = "https://chatgpt.com/settings/usage";
pub const ISSUER: &str = "https://auth.openai.com";
pub const RESOURCE: &str = "https://api.openai.com/v1";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConnectionStatus {
    SignedOut,
    IdentityOnly,
    Ready,
    NeedsLogin,
    RefreshUncertain,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AuthErrorKind {
    Cancelled,
    Busy,
    Storage,
    Network,
    Proxy(crate::ModelTransportKind),
    HttpStatus(u16),
    Oidc,
    IdentityExpired,
    IdentityNotYetValid,
    AccountMismatch,
    Callback,
    SignedOut,
    PlanNotEnabled,
    NeedsLogin,
    RefreshUncertain,
    Superseded,
    Protocol,
    UnsupportedPlatform,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SiwcAuthError {
    pub kind: AuthErrorKind,
    pub(crate) storage_detail: Option<String>,
}
impl std::fmt::Display for SiwcAuthError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if let Some(detail) = &self.storage_detail {
            return write!(f, "本机凭据保护存储失败：{detail}");
        }
        if let AuthErrorKind::HttpStatus(status) = self.kind {
            return write!(
                f,
                "ChatGPT 授权服务请求返回 HTTP {status}；请检查网络代理或访问限制后重试"
            );
        }
        f.write_str(match self.kind {
            AuthErrorKind::HttpStatus(_) => unreachable!(),
            AuthErrorKind::Cancelled => "ChatGPT 登录已取消",
            AuthErrorKind::Busy => "其他进程正在操作这份账号连接，请稍后重试",
            AuthErrorKind::Storage => "本机凭据保护存储失败，请检查存储位置后重试",
            AuthErrorKind::Network => "未能连接 ChatGPT 授权服务，请检查网络和代理后重试",
            AuthErrorKind::Proxy(crate::ModelTransportKind::ProxyConfiguration) => {
                "代理配置无效；请检查系统代理或环境代理设置"
            }
            AuthErrorKind::Proxy(crate::ModelTransportKind::ProxyAutomaticUnsupported) => {
                "当前不支持自动代理配置；请使用受支持的系统、手动代理或直连设置"
            }
            AuthErrorKind::Proxy(_) => "代理发现或连接失败；请检查代理是否可用后重试",
            AuthErrorKind::Oidc => "ChatGPT 身份校验失败，请重新登录",
            AuthErrorKind::IdentityExpired => "ChatGPT 身份令牌已过期，凭据保留供再次刷新",
            AuthErrorKind::IdentityNotYetValid => "ChatGPT 身份令牌暂未生效，请检查系统时间后重试",
            AuthErrorKind::AccountMismatch => {
                "浏览器中选择了其他 ChatGPT 账号，请为它添加另一份连接"
            }
            AuthErrorKind::Callback => "ChatGPT 授权未完成或回调无效，请重新登录",
            AuthErrorKind::SignedOut => "这份 ChatGPT 连接已断开，请先登录",
            AuthErrorKind::PlanNotEnabled => "身份已登录，但尚未授权使用 ChatGPT 计划，请重新授权",
            AuthErrorKind::NeedsLogin => "这份 ChatGPT 连接需要重新登录",
            AuthErrorKind::RefreshUncertain => "凭据刷新暂未完成，请检查网络后重试",
            AuthErrorKind::Superseded => "这次登录结果已失效或连接已断开，请重新发起登录",
            AuthErrorKind::Protocol => "ChatGPT 授权响应暂不兼容，请重新登录或检查接入设置",
            AuthErrorKind::UnsupportedPlatform => "账号保护存储当前仅支持 Windows",
        })
    }
}
impl std::error::Error for SiwcAuthError {}
fn error(kind: AuthErrorKind) -> SiwcAuthError {
    SiwcAuthError {
        kind,
        storage_detail: None,
    }
}

fn auth_reason(kind: AuthErrorKind) -> &'static str {
    match kind {
        AuthErrorKind::Cancelled => "cancelled",
        AuthErrorKind::Busy => "busy",
        AuthErrorKind::Storage => "storage",
        AuthErrorKind::Network => "network",
        AuthErrorKind::Proxy(_) => "proxy",
        AuthErrorKind::HttpStatus(_) => "http_status",
        AuthErrorKind::Oidc => "identity_validation",
        AuthErrorKind::IdentityExpired => "identity_expired",
        AuthErrorKind::IdentityNotYetValid => "identity_not_yet_valid",
        AuthErrorKind::AccountMismatch => "account_mismatch",
        AuthErrorKind::Callback => "callback",
        AuthErrorKind::SignedOut => "signed_out",
        AuthErrorKind::PlanNotEnabled => "plan_not_enabled",
        AuthErrorKind::NeedsLogin => "needs_login",
        AuthErrorKind::RefreshUncertain => "refresh_uncertain",
        AuthErrorKind::Superseded => "superseded",
        AuthErrorKind::Protocol => "protocol",
        AuthErrorKind::UnsupportedPlatform => "unsupported_platform",
    }
}

fn auth_finished<T>(stage: &'static str, result: &Result<T, SiwcAuthError>) {
    match result {
        Ok(_) => tracing::info!(
            event = "account_operation_finished",
            stage,
            result = "success"
        ),
        Err(error)
            if matches!(
                error.kind,
                AuthErrorKind::Cancelled | AuthErrorKind::Superseded
            ) =>
        {
            tracing::info!(
                event = "account_operation_finished",
                stage,
                result = "cancelled",
                reason = auth_reason(error.kind)
            )
        }
        Err(error) => tracing::error!(
            event = "account_operation_finished",
            stage,
            result = "failed",
            reason = auth_reason(error.kind)
        ),
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedConnection {
    pub registration_id: String,
    pub email: Option<String>,
    pub client_id: Option<String>,
    pub status: ConnectionStatus,
    pub generation: u64,
    pub usage_notice_pending: bool,
}
#[derive(Clone, Debug)]
pub struct DisconnectResult {
    pub remote_revoked: bool,
}
#[derive(Clone)]
pub struct LoginProgress {
    pub url: String,
    pub browser_opened: bool,
}
impl std::fmt::Debug for LoginProgress {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LoginProgress")
            .field("url", &"REDACTED")
            .field("browser_opened", &self.browser_opened)
            .finish()
    }
}
#[derive(Clone)]
pub struct LoginCancellation(tokio::sync::watch::Sender<bool>);
impl Default for LoginCancellation {
    fn default() -> Self {
        Self::new()
    }
}
impl LoginCancellation {
    pub fn new() -> Self {
        let (tx, _) = tokio::sync::watch::channel(false);
        Self(tx)
    }
    pub fn cancel(&self) {
        self.0.send_replace(true);
    }
    pub fn is_cancelled(&self) -> bool {
        *self.0.borrow()
    }
    pub async fn cancelled(&self) {
        let mut rx = self.0.subscribe();
        while !*rx.borrow_and_update() {
            if rx.changed().await.is_err() {
                break;
            }
        }
    }
}
struct HttpRequest {
    url: String,
    form: Option<Vec<(String, String)>>,
}
struct HttpResponse {
    status: u16,
    body: Vec<u8>,
}
type AuthResponseFuture<'a> = futures::future::BoxFuture<'a, Result<HttpResponse, SiwcAuthError>>;
trait AuthHttp: Send + Sync {
    fn send(&self, request: HttpRequest) -> AuthResponseFuture<'_>;
    // Resolve the host route before exchanging a rotating token. Preparing never sends.
    fn prepare(
        &self,
        request: HttpRequest,
    ) -> futures::future::BoxFuture<'_, Result<AuthResponseFuture<'_>, SiwcAuthError>> {
        Box::pin(async move { Ok(self.send(request)) })
    }
}
struct NetworkHttp(crate::HttpClient);
impl NetworkHttp {
    fn transport_error(error_value: crate::HttpError) -> SiwcAuthError {
        use crate::ModelTransportKind;
        match ModelTransportKind::from_http(&error_value) {
            fact @ (ModelTransportKind::ProxyConfiguration
            | ModelTransportKind::ProxyAutomaticUnsupported
            | ModelTransportKind::ProxyUnavailable) => error(AuthErrorKind::Proxy(fact)),
            _ => error(AuthErrorKind::Network),
        }
    }
    fn request(
        client: &crate::HttpClient,
        request: HttpRequest,
    ) -> Result<reqwest::Request, SiwcAuthError> {
        let request = if let Some(form) = request.form {
            let encoded = url::form_urlencoded::Serializer::new(String::new())
                .extend_pairs(form)
                .finish();
            client
                .post(&request.url)
                .header("Content-Type", "application/x-www-form-urlencoded")
                .body(encoded)
        } else {
            client.get(&request.url)
        };
        request.build().map_err(|_| error(AuthErrorKind::Network))
    }
    async fn execute(
        client: &crate::HttpClient,
        request: reqwest::Request,
    ) -> Result<HttpResponse, SiwcAuthError> {
        let response = client
            .execute(request)
            .await
            .map_err(Self::transport_error)?;
        let status = response.status().as_u16();
        let body = response
            .bytes()
            .await
            .map_err(|_| error(AuthErrorKind::Network))?
            .to_vec();
        if body.len() > 1024 * 1024 {
            return Err(error(AuthErrorKind::Protocol));
        }
        Ok(HttpResponse { status, body })
    }
}
impl AuthHttp for NetworkHttp {
    fn send(&self, request: HttpRequest) -> AuthResponseFuture<'_> {
        Box::pin(async move { Self::execute(&self.0, Self::request(&self.0, request)?).await })
    }
    fn prepare(
        &self,
        request: HttpRequest,
    ) -> futures::future::BoxFuture<'_, Result<AuthResponseFuture<'_>, SiwcAuthError>> {
        Box::pin(async move {
            let request = Self::request(&self.0, request)?;
            let pinned = self
                .0
                .pin_no_redirect(request.url())
                .await
                .map_err(Self::transport_error)?;
            let send: AuthResponseFuture<'_> =
                Box::pin(async move { Self::execute(&pinned, request).await });
            Ok(send)
        })
    }
}
#[derive(Deserialize)]
struct Discovery {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    revocation_endpoint: String,
    jwks_uri: String,
}
#[derive(Clone)]
pub struct SiwcConnection {
    root: PathBuf,
    registration_id: String,
    host_id: String,
    scope_id: String,
    http: Arc<dyn AuthHttp>,
    jwks: Arc<tokio::sync::Mutex<Option<(std::time::Instant, Value)>>>,
}
impl std::fmt::Debug for SiwcConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SiwcConnection")
            .field("scope_id", &self.scope_id)
            .finish_non_exhaustive()
    }
}
fn entropy(bytes: &mut [u8]) -> Result<(), SiwcAuthError> {
    ring::rand::SystemRandom::new()
        .fill(bytes)
        .map_err(|_| error(AuthErrorKind::Protocol))
}
pub fn new_registration_id() -> Result<String, SiwcAuthError> {
    let mut bytes = [0; 18];
    entropy(&mut bytes)?;
    Ok(B64.encode(bytes))
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}
fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
impl SiwcConnection {
    pub fn new(root: PathBuf, registration_id: String) -> Result<Self, SiwcAuthError> {
        if !valid_id(&registration_id) {
            return Err(error(AuthErrorKind::Storage));
        }
        storage::prepare_root(&root)?;
        let host_id = storage::host_id(&root)?;
        let client = crate::http_client_builder()
            .no_redirects()
            .timeout(Duration::from_secs(20))
            .build()
            .map_err(|_| error(AuthErrorKind::Network))?;
        let scope_id = format!("siwc:{host_id}:{registration_id}");
        Ok(Self {
            root,
            registration_id,
            host_id,
            scope_id,
            http: Arc::new(NetworkHttp(client)),
            jwks: Arc::default(),
        })
    }
    pub fn scope_id(&self) -> &str {
        &self.scope_id
    }
    pub fn registration_id(&self) -> &str {
        &self.registration_id
    }
    #[cfg(test)]
    pub(crate) fn test_connection(
        root: PathBuf,
        registration_id: &str,
        access: &str,
    ) -> Result<Self, SiwcAuthError> {
        let connection = Self::new(root, registration_id.to_owned())?;
        let record = Record {
            client_id: Some("offline-issued-client".to_owned()),
            identity: Some(oidc::Identity {
                issuer: ISSUER.to_owned(),
                subject: "offline-fixture-subject".to_owned(),
                email: None,
            }),
            status: ConnectionStatus::Ready,
            tokens: Some(Tokens {
                access: access.to_owned(),
                refresh: None,
                id: None,
                scopes: vec!["chatgpt.tokens.use.direct".to_owned()],
                expires_at: now() + 3600,
                earliest_refresh_at: 0,
            }),
            ..Record::default()
        };
        storage::save(&connection.root, &connection.registration_id, &record)?;
        Ok(connection)
    }
    pub fn status(&self) -> Result<ConnectionStatus, SiwcAuthError> {
        Ok(storage::read(&self.root, &self.registration_id)?.status)
    }
    /// Read a bound registration without preparing storage or creating an HTTP client.
    pub fn stored_status(
        root: &Path,
        registration: &str,
    ) -> Result<ConnectionStatus, SiwcAuthError> {
        if !valid_id(registration) {
            return Err(error(AuthErrorKind::Storage));
        }
        storage::read_status(root, registration)
    }
    pub fn saved_connection(&self) -> Result<SavedConnection, SiwcAuthError> {
        let r = storage::read(&self.root, &self.registration_id)?;
        saved(&self.registration_id, &r).ok_or_else(|| error(AuthErrorKind::SignedOut))
    }
    pub fn take_usage_notice(&self) -> Result<bool, SiwcAuthError> {
        let _lock = storage::lock(&self.root, &self.registration_id)?;
        let mut r = storage::read(&self.root, &self.registration_id)?;
        if r.status != ConnectionStatus::Ready || r.usage_notice_seen {
            return Ok(false);
        }
        r.usage_notice_seen = true;
        storage::save(&self.root, &self.registration_id, &r)?;
        Ok(true)
    }
    pub fn usage_notice_pending(&self) -> Result<bool, SiwcAuthError> {
        let r = storage::read(&self.root, &self.registration_id)?;
        Ok(r.status == ConnectionStatus::Ready && !r.usage_notice_seen)
    }
    pub fn acknowledge_usage_notice(&self) -> Result<(), SiwcAuthError> {
        let _lock = storage::lock(&self.root, &self.registration_id)?;
        let mut r = storage::read(&self.root, &self.registration_id)?;
        if r.status == ConnectionStatus::Ready && !r.usage_notice_seen {
            r.usage_notice_seen = true;
            storage::save(&self.root, &self.registration_id, &r)?;
        }
        Ok(())
    }
    pub async fn access_token(&self) -> Result<String, SiwcAuthError> {
        // A Turn owns its wait, not this shared credential transaction. Dropping the JoinHandle detaches.
        let connection = self.clone();
        let operation = crate::logging::new_operation_id();
        let span = tracing::info_span!("credential_access", operation_id = operation.as_str());
        tokio::spawn(
            async move {
                tracing::debug!(event = "credential_access_started");
                let result =
                    tokio::time::timeout(Duration::from_secs(65), connection.access_token_owned())
                        .await
                        .unwrap_or_else(|_| Err(error(AuthErrorKind::Network)));
                if let Err(error) = &result {
                    tracing::error!(
                        event = "credential_access_failed",
                        reason = auth_reason(error.kind)
                    );
                } else {
                    tracing::debug!(event = "credential_access_finished", result = "success");
                }
                result
            }
            .instrument(span),
        )
        .await
        .map_err(|_| error(AuthErrorKind::Network))?
    }
    async fn access_token_owned(&self) -> Result<String, SiwcAuthError> {
        let _lock = self.acquire().await?;
        let mut r = storage::read(&self.root, &self.registration_id)?;
        match r.status {
            ConnectionStatus::SignedOut => return Err(error(AuthErrorKind::SignedOut)),
            ConnectionStatus::IdentityOnly => return Err(error(AuthErrorKind::PlanNotEnabled)),
            ConnectionStatus::NeedsLogin => return Err(error(AuthErrorKind::NeedsLogin)),
            // Older versions persisted uncertainty before sending. It is retryable,
            // not evidence of revoked authorization.
            ConnectionStatus::RefreshUncertain | ConnectionStatus::Ready => {}
        }
        let mut renew_identity = false;
        if r.pending_identity_validation {
            let discovery = self.discovery().await?;
            match self.finish_pending_identity(&mut r, &discovery).await {
                Ok(()) => {}
                // The verified signature and binding were sound, but the ID
                // receipt has aged out while awaiting JWKS. Refresh the durable
                // grant instead of clearing it or leasing the pending access.
                Err(e) if e.kind == AuthErrorKind::IdentityExpired => renew_identity = true,
                Err(e) => return Err(e),
            }
        }
        let old = r
            .tokens
            .clone()
            .ok_or_else(|| error(AuthErrorKind::Protocol))?;
        if !old.scopes.iter().any(|s| s == "chatgpt.tokens.use.direct") {
            return Err(error(AuthErrorKind::PlanNotEnabled));
        }
        let current = now();
        if !renew_identity
            && (old.expires_at > current + 300
                || (old.earliest_refresh_at > current && old.expires_at > current + 5))
        {
            tracing::debug!(
                event = "credential_refresh_decision",
                result = "cached_token"
            );
            return Ok(old.access);
        }
        if old.earliest_refresh_at > current {
            return Err(error(AuthErrorKind::Network));
        }
        tracing::info!(event = "credential_refresh_started");
        let result = self.refresh_token(r, old, renew_identity).await;
        match &result {
            Ok(_) => tracing::info!(event = "credential_refresh_finished", result = "success"),
            Err(error) => tracing::error!(
                event = "credential_refresh_finished",
                result = "failed",
                reason = auth_reason(error.kind)
            ),
        }
        result
    }

    async fn refresh_token(
        &self,
        mut r: Record,
        old: Tokens,
        verified_expired_identity: bool,
    ) -> Result<String, SiwcAuthError> {
        let Some(refresh) = &old.refresh else {
            r.status = ConnectionStatus::NeedsLogin;
            storage::save(&self.root, &self.registration_id, &r)?;
            return Err(error(AuthErrorKind::NeedsLogin));
        };
        let client = r
            .client_id
            .as_deref()
            .ok_or_else(|| error(AuthErrorKind::Protocol))?;
        let discovery = self.discovery().await?;
        let response = self
            .http
            .prepare(HttpRequest {
                url: discovery.token_endpoint.clone(),
                form: Some(form(&[
                    ("grant_type", "refresh_token"),
                    ("client_id", client),
                    ("refresh_token", refresh),
                    ("resource", RESOURCE),
                ])),
            })
            .await?
            .await?;
        // A transport/server failure is not proof of revocation. Keep the last
        // durable bundle available for the next ordinary request to retry.
        let body: Value =
            serde_json::from_slice(&response.body).map_err(|_| error(AuthErrorKind::Network))?;
        if response.status != 200 {
            if matches!(
                body["error"].as_str(),
                Some(
                    "invalid_grant"
                        | "invalid_refresh_token"
                        | "token_expired"
                        | "refresh_token_expired"
                        | "refresh_token_invalidated"
                        | "refresh_token_reused"
                )
            ) {
                self.require_login(&mut r)?;
                return Err(error(AuthErrorKind::NeedsLogin));
            }
            return Err(error(AuthErrorKind::HttpStatus(response.status)));
        }
        // Rotation is durable before parsing optional metadata or fetching JWKS.
        // Do not lose the only usable refresh token if those later steps fail.
        if let Some(refresh) = body["refresh_token"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            r.tokens
                .as_mut()
                .ok_or_else(|| error(AuthErrorKind::Protocol))?
                .refresh = Some(refresh.to_owned());
            storage::save(&self.root, &self.registration_id, &r)?;
        }
        let next = parse_tokens(&body, Some(&old))?;
        if !same_scopes(&next.scopes, &old.scopes) {
            r.generation += 1;
        }
        // A signature- and binding-verified expired ID proves the saved grant's
        // identity, but cannot release the old access. Only a successful refresh
        // can now clear its pending marker. OIDC permits a new access token
        // without an ID token; when a new ID is supplied, verify it separately.
        if verified_expired_identity {
            r.pending_identity_validation = false;
        }
        r.pending_identity_validation |= body["id_token"].as_str().is_some();
        r.status = token_status(&next);
        r.tokens = Some(next);
        storage::save(&self.root, &self.registration_id, &r)?;
        if r.pending_identity_validation {
            self.finish_pending_identity(&mut r, &discovery).await?;
        }
        if r.status == ConnectionStatus::Ready {
            Ok(r.tokens.as_ref().unwrap().access.clone())
        } else {
            Err(error(AuthErrorKind::PlanNotEnabled))
        }
    }

    fn require_login(&self, r: &mut Record) -> Result<(), SiwcAuthError> {
        r.status = ConnectionStatus::NeedsLogin;
        r.tokens = None;
        r.pending_identity_validation = false;
        r.generation += 1;
        storage::save(&self.root, &self.registration_id, r)
    }

    async fn finish_pending_identity(
        &self,
        r: &mut Record,
        d: &Discovery,
    ) -> Result<(), SiwcAuthError> {
        let id = r
            .tokens
            .as_ref()
            .and_then(|t| t.id.as_deref())
            .ok_or_else(|| error(AuthErrorKind::Protocol))?;
        let client = r
            .client_id
            .as_deref()
            .ok_or_else(|| error(AuthErrorKind::Protocol))?;
        let Some(bound) = r.identity.as_ref().filter(|i| i.issuer == ISSUER) else {
            self.require_login(r)?;
            return Err(error(AuthErrorKind::AccountMismatch));
        };
        let identity = match self
            .validate_id(d, id, client, None, Some(&bound.subject))
            .await
        {
            Ok(identity) => identity,
            Err(e) if matches!(e.kind, AuthErrorKind::Oidc | AuthErrorKind::AccountMismatch) => {
                self.require_login(r)?;
                return Err(e);
            }
            Err(e) => return Err(e),
        };
        r.identity = Some(identity);
        r.pending_identity_validation = false;
        storage::save(&self.root, &self.registration_id, r)
    }
    pub async fn begin_login(
        &self,
        progress: impl Fn(LoginProgress) + Send + Sync,
        cancel: LoginCancellation,
    ) -> Result<ConnectionStatus, SiwcAuthError> {
        let operation = crate::logging::new_operation_id();
        let span = if tracing::Span::current().is_none() {
            tracing::info_span!("account_login", operation_id = operation.as_str())
        } else {
            tracing::info_span!("account_login")
        };
        async {
            tracing::info!(event = "account_operation_started", stage = "login");
            let result = tokio::select! {biased;_ = cancel.cancelled()=>Err(error(AuthErrorKind::Cancelled)),result=self.login_inner(progress,&cancel)=>result};
            auth_finished("login", &result);
            result
        }.instrument(span).await
    }
    async fn login_inner(
        &self,
        progress: impl Fn(LoginProgress) + Send + Sync,
        cancel: &LoginCancellation,
    ) -> Result<ConnectionStatus, SiwcAuthError> {
        let mut original = {
            let _lock = self.acquire().await?;
            storage::read(&self.root, &self.registration_id)?
        };
        let discovery = self.discovery().await?;
        let callback =
            login::authorize(&discovery, &self.host_id, &original, progress, cancel).await?;
        let response = self
            .http
            .send(HttpRequest {
                url: discovery.token_endpoint.clone(),
                form: Some(form(&[
                    ("grant_type", "authorization_code"),
                    ("client_id", &callback.client_id),
                    ("code", &callback.code),
                    ("code_verifier", &callback.verifier),
                    ("redirect_uri", &callback.redirect_uri),
                    ("resource", RESOURCE),
                ])),
            })
            .await?;
        if response.status != 200 {
            return Err(error(AuthErrorKind::Protocol));
        }
        let body: Value =
            serde_json::from_slice(&response.body).map_err(|_| error(AuthErrorKind::Protocol))?;
        let mut candidate = CandidateRevoke::new(
            self.http.clone(),
            discovery.revocation_endpoint.clone(),
            callback.client_id.clone(),
            &body,
        );
        let id = body["id_token"]
            .as_str()
            .ok_or_else(|| error(AuthErrorKind::Oidc))?;
        let identity = self
            .validate_id(
                &discovery,
                id,
                &callback.client_id,
                Some(&callback.nonce),
                None,
            )
            .await?;
        if original
            .identity
            .as_ref()
            .is_some_and(|old| old.issuer != identity.issuer || old.subject != identity.subject)
        {
            return Err(error(AuthErrorKind::AccountMismatch));
        }
        let tokens = parse_tokens(&body, None)?;
        let _lock = self.acquire().await?;
        let current = storage::read(&self.root, &self.registration_id)?;
        if cancel.is_cancelled() {
            return Err(error(AuthErrorKind::Cancelled));
        }
        if current.generation != original.generation {
            return Err(error(AuthErrorKind::Superseded));
        }
        original.generation += 1;
        original.pending_identity_validation = false;
        original.client_id = Some(callback.client_id);
        original.identity = Some(identity);
        original.status = token_status(&tokens);
        original.tokens = Some(tokens);
        storage::save(&self.root, &self.registration_id, &original)?;
        candidate.armed = false;
        Ok(original.status)
    }
    pub async fn disconnect(&self) -> Result<DisconnectResult, SiwcAuthError> {
        let operation = crate::logging::new_operation_id();
        let span = if tracing::Span::current().is_none() {
            tracing::info_span!("account_disconnect", operation_id = operation.as_str())
        } else {
            tracing::info_span!("account_disconnect")
        };
        async {
            tracing::info!(event = "account_operation_started", stage = "disconnect");
            let result = self.disconnect_inner().await;
            auth_finished("disconnect", &result);
            if result.as_ref().is_ok_and(|result| !result.remote_revoked) {
                tracing::warn!(event = "account_remote_revocation_unconfirmed");
            }
            result
        }
        .instrument(span)
        .await
    }

    async fn disconnect_inner(&self) -> Result<DisconnectResult, SiwcAuthError> {
        let old = {
            let _lock = self.acquire().await?;
            let mut r = storage::read(&self.root, &self.registration_id)?;
            let old = r.clone();
            r.generation += 1;
            r.status = ConnectionStatus::SignedOut;
            r.tokens = None;
            storage::save(&self.root, &self.registration_id, &r)?;
            old
        };
        let Some((client, tokens)) = old.client_id.as_deref().zip(old.tokens.as_ref()) else {
            return Ok(DisconnectResult {
                remote_revoked: true,
            });
        };
        let (token, token_hint) = match tokens.refresh.as_deref() {
            Some(refresh) => (refresh, "refresh_token"),
            None => (tokens.access.as_str(), "access_token"),
        };
        let remote = async {
            let d = self.discovery().await?;
            for attempt in 0..2 {
                match self
                    .http
                    .send(HttpRequest {
                        url: d.revocation_endpoint.clone(),
                        form: Some(form(&[
                            ("token", token),
                            ("token_type_hint", token_hint),
                            ("client_id", client),
                        ])),
                    })
                    .await
                {
                    Ok(r) if r.status == 200 => return Ok(true),
                    Ok(r) if r.status < 500 => return Ok(false),
                    _ => {
                        if attempt == 0 {
                            tokio::time::sleep(Duration::from_millis(200)).await;
                        }
                    }
                }
            }
            Ok::<_, SiwcAuthError>(false)
        };
        let confirmed = tokio::time::timeout(Duration::from_secs(25), remote)
            .await
            .ok()
            .and_then(Result::ok)
            .unwrap_or(false);
        Ok(DisconnectResult {
            remote_revoked: confirmed,
        })
    }
    async fn acquire(&self) -> Result<std::fs::File, SiwcAuthError> {
        let start = tokio::time::Instant::now();
        loop {
            match storage::lock(&self.root, &self.registration_id) {
                Err(e)
                    if e.kind == AuthErrorKind::Busy
                        && start.elapsed() < Duration::from_secs(65) =>
                {
                    tokio::time::sleep(Duration::from_millis(20)).await
                }
                result => return result,
            }
        }
    }
    async fn discovery(&self) -> Result<Discovery, SiwcAuthError> {
        let response = self
            .http
            .send(HttpRequest {
                url: format!("{ISSUER}/.well-known/openid-configuration"),
                form: None,
            })
            .await?;
        if response.status != 200 {
            return Err(error(AuthErrorKind::HttpStatus(response.status)));
        }
        let d: Discovery =
            serde_json::from_slice(&response.body).map_err(|_| error(AuthErrorKind::Protocol))?;
        if d.issuer != ISSUER
            || [
                &d.authorization_endpoint,
                &d.token_endpoint,
                &d.revocation_endpoint,
                &d.jwks_uri,
            ]
            .iter()
            .any(|u| {
                url::Url::parse(u).ok().is_none_or(|v| {
                    v.scheme() != "https"
                        || v.host_str() != Some("auth.openai.com")
                        || !v.username().is_empty()
                        || v.password().is_some()
                })
            })
        {
            return Err(error(AuthErrorKind::Oidc));
        }
        Ok(d)
    }
    async fn validate_id(
        &self,
        d: &Discovery,
        token: &str,
        client: &str,
        nonce: Option<&str>,
        bound_subject: Option<&str>,
    ) -> Result<oidc::Identity, SiwcAuthError> {
        let mut cache = self.jwks.lock().await;
        let cached = cache
            .as_ref()
            .filter(|(at, _)| at.elapsed() < Duration::from_secs(300))
            .map(|(_, keys)| keys.clone());
        let was_cached = cached.is_some();
        let mut keys = match cached {
            Some(keys) => keys,
            None => self.fetch_jwks(d).await?,
        };
        // Key rotation: a missing kid gets one fresh fetch, not a permanent failure
        // based on a previously cached key set.
        let missing_key = !oidc::has_key(token, &keys);
        if missing_key {
            keys = self.fetch_jwks(d).await?;
        }
        if !was_cached || missing_key {
            *cache = Some((std::time::Instant::now(), keys.clone()));
        }
        oidc::verify(token, &keys, client, nonce, now(), bound_subject)
    }

    async fn fetch_jwks(&self, d: &Discovery) -> Result<Value, SiwcAuthError> {
        let response = self
            .http
            .send(HttpRequest {
                url: d.jwks_uri.clone(),
                form: None,
            })
            .await?;
        if response.status != 200 {
            return Err(error(AuthErrorKind::HttpStatus(response.status)));
        }
        let keys: Value =
            serde_json::from_slice(&response.body).map_err(|_| error(AuthErrorKind::Network))?;
        if !keys["keys"].is_array() {
            return Err(error(AuthErrorKind::Network));
        }
        Ok(keys)
    }
}
fn form(values: &[(&str, &str)]) -> Vec<(String, String)> {
    values
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
fn same_scopes(a: &[String], b: &[String]) -> bool {
    a.iter().collect::<std::collections::BTreeSet<_>>()
        == b.iter().collect::<std::collections::BTreeSet<_>>()
}
fn token_status(tokens: &Tokens) -> ConnectionStatus {
    if tokens
        .scopes
        .iter()
        .any(|s| s == "chatgpt.tokens.use.direct")
    {
        ConnectionStatus::Ready
    } else {
        ConnectionStatus::IdentityOnly
    }
}
fn parse_tokens(value: &Value, old: Option<&Tokens>) -> Result<Tokens, SiwcAuthError> {
    let access = value["access_token"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| error(AuthErrorKind::Protocol))?
        .to_owned();
    if value["token_type"]
        .as_str()
        .is_none_or(|s| !s.eq_ignore_ascii_case("Bearer"))
    {
        return Err(error(AuthErrorKind::Protocol));
    }
    let expires = value["expires_in"]
        .as_u64()
        .filter(|n| *n > 0 && *n < 86400 * 365)
        .ok_or_else(|| error(AuthErrorKind::Protocol))?;
    let scopes = match value.get("scope") {
        Some(Value::String(s)) => s.split_whitespace().map(str::to_owned).collect(),
        None if old.is_some() => old.unwrap().scopes.clone(),
        None => vec![],
        _ => return Err(error(AuthErrorKind::Protocol)),
    };
    let optional = |key: &str| -> Result<Option<String>, SiwcAuthError> {
        match value.get(key) {
            Some(Value::String(s)) if !s.trim().is_empty() => Ok(Some(s.clone())),
            None | Some(Value::Null) => Ok(None),
            _ => Err(error(AuthErrorKind::Protocol)),
        }
    };
    let refresh = optional("refresh_token")?.or_else(|| old.and_then(|t| t.refresh.clone()));
    let id = optional("id_token")?.or_else(|| old.and_then(|t| t.id.clone()));
    let earliest_refresh_at = match value.get("earliest_refresh_at") {
        None | Some(Value::Null) => 0,
        Some(Value::Number(n)) => n.as_u64().ok_or_else(|| error(AuthErrorKind::Protocol))?,
        Some(Value::String(s)) => s
            .parse::<u64>()
            .ok()
            .or_else(|| {
                chrono::DateTime::parse_from_rfc3339(s)
                    .ok()
                    .and_then(|d| u64::try_from(d.timestamp()).ok())
            })
            .ok_or_else(|| error(AuthErrorKind::Protocol))?,
        _ => return Err(error(AuthErrorKind::Protocol)),
    };
    Ok(Tokens {
        access,
        refresh,
        id,
        scopes,
        expires_at: now() + expires,
        earliest_refresh_at,
    })
}
struct CandidateRevoke {
    http: Arc<dyn AuthHttp>,
    url: String,
    client: String,
    token: Option<String>,
    token_hint: &'static str,
    armed: bool,
}
impl CandidateRevoke {
    fn new(http: Arc<dyn AuthHttp>, url: String, client: String, body: &Value) -> Self {
        let refresh = body["refresh_token"]
            .as_str()
            .filter(|s| !s.trim().is_empty());
        Self {
            http,
            url,
            client,
            token: refresh
                .or_else(|| {
                    body["access_token"]
                        .as_str()
                        .filter(|s| !s.trim().is_empty())
                })
                .map(str::to_owned),
            token_hint: if refresh.is_some() {
                "refresh_token"
            } else {
                "access_token"
            },
            armed: true,
        }
    }
}
impl Drop for CandidateRevoke {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        if let Some(token) = self.token.take() {
            let http = self.http.clone();
            let url = self.url.clone();
            let client = self.client.clone();
            let hint = self.token_hint;
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(20),
                        http.send(HttpRequest {
                            url,
                            form: Some(form(&[
                                ("token", &token),
                                ("token_type_hint", hint),
                                ("client_id", &client),
                            ])),
                        }),
                    )
                    .await;
                });
            }
        }
    }
}
fn saved(id: &str, r: &Record) -> Option<SavedConnection> {
    // Attempts become selectable accounts only after client issuance and OIDC validation.
    if r.client_id.as_deref().is_none_or(str::is_empty) || r.identity.is_none() {
        return None;
    }
    Some(SavedConnection {
        registration_id: id.to_owned(),
        email: r.identity.as_ref().and_then(|i| i.email.clone()),
        client_id: r.client_id.clone(),
        status: r.status,
        generation: r.generation,
        usage_notice_pending: r.status == ConnectionStatus::Ready && !r.usage_notice_seen,
    })
}
pub fn list_connections(root: &Path) -> Result<Vec<SavedConnection>, SiwcAuthError> {
    let entries = match std::fs::read_dir(root) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(_) => return Err(error(AuthErrorKind::Storage)),
    };
    let mut rows = vec![];
    for entry in entries {
        let Ok(entry) = entry else {
            tracing::warn!(event = "account_listing_entry_unreadable");
            continue;
        };
        let p = entry.path();
        if p.extension().is_some_and(|v| v == "siwc") {
            let Some(id) = p
                .file_stem()
                .and_then(|s| s.to_str())
                .filter(|s| valid_id(s))
            else {
                tracing::warn!(event = "account_listing_invalid_filename");
                continue;
            };
            match storage::read(root, id) {
                Ok(record) => {
                    if let Some(connection) = saved(id, &record) {
                        rows.push(connection);
                    }
                }
                Err(_) => tracing::warn!(event = "account_listing_record_unreadable"),
            }
        }
    }
    rows.sort_by(|a, b| a.registration_id.cmp(&b.registration_id));
    Ok(rows)
}

/// Open the account page using the platform browser. Shared by login and management.
pub fn open_browser(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("rundll32.exe");
        command
            .arg("url.dll,FileProtocolHandler")
            .creation_flags(0x0800_0000);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(url).spawn().map(|_| ())
}
