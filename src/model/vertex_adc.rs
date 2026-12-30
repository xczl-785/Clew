//! Standard Google ADC for one prepared model/Turn.
//!
//! Preparation captures an authorized-user ADC document without starting the SDK.
//! The first actual model request builds credentials lazily: Google's builder may
//! start a background refresh task. Never build it while opening settings or
//! listing models. Clones share the same credential provider and token cache.

use super::{ModelError, ModelErrorKind, ModelFailureFacts, ModelTransportKind};
use google_cloud_auth::{
    credentials::{self, CacheableResource, Credentials},
    errors::CredentialsError,
    http_client::{RequestOptions, Transport},
};
use http::Extensions;
use reqwest::header::HeaderMap;
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde_json::Value;
use std::{
    fmt,
    sync::{Arc, Mutex, MutexGuard, Weak},
};
use tokio::sync::OnceCell;

// This bounds eager local capture, not the SDK's supported credential formats.
// Larger/non-regular sources remain the official SDK chain at actual request.
const MAX_CAPTURE_BYTES: u64 = 256 * 1024;
const CLOUD_PLATFORM_SCOPE: &str = "https://www.googleapis.com/auth/cloud-platform";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VertexAdcError {
    SourceUnavailable,
    InvalidSource,
    UnsupportedSource,
    TokenUnavailable,
    TokenTemporarilyUnavailable,
    HostTransport {
        kind: ModelTransportKind,
        transient: bool,
    },
    InvalidHeaders,
    LeaseUnavailable,
}
impl VertexAdcError {
    pub fn code(self) -> &'static str {
        match self {
            Self::SourceUnavailable => "vertex_adc_source_unavailable",
            Self::InvalidSource => "vertex_adc_source_invalid",
            Self::UnsupportedSource => "vertex_adc_source_unsupported",
            Self::TokenUnavailable => "vertex_adc_token_unavailable",
            Self::TokenTemporarilyUnavailable => "vertex_adc_token_temporarily_unavailable",
            Self::HostTransport { .. } => "vertex_adc_host_transport",
            Self::InvalidHeaders => "vertex_adc_headers_invalid",
            Self::LeaseUnavailable => "vertex_adc_lease_unavailable",
        }
    }
    pub fn into_model_error(self) -> ModelError {
        if let Self::HostTransport { kind, transient } = self {
            let failure = if kind == ModelTransportKind::Timeout {
                ModelErrorKind::DeadlineExceeded
            } else {
                ModelErrorKind::Unavailable
            };
            let error = if transient {
                ModelError::transient(failure, kind.diagnostic())
            } else {
                ModelError::new(failure, kind.diagnostic())
            };
            return error.with_facts(ModelFailureFacts::Transport(kind));
        }
        match self {
            Self::TokenTemporarilyUnavailable => {
                ModelError::transient(ModelErrorKind::Unavailable, self.code())
            }
            Self::InvalidHeaders | Self::LeaseUnavailable => {
                ModelError::new(ModelErrorKind::InvalidResponse, self.code())
            }
            _ => ModelError::new(ModelErrorKind::Authentication, self.code()),
        }
        .with_facts(ModelFailureFacts::VertexAdc(self))
    }
}
impl fmt::Display for VertexAdcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for VertexAdcError {}

#[derive(Clone)]
pub struct VertexAdcCredentials(Arc<State>);
type CredentialCell = OnceCell<Result<Credentials, VertexAdcError>>;

struct State {
    source: Source,
    scope: String,
    credentials: Mutex<Weak<CredentialCell>>,
}

impl State {
    fn active_cell(&self) -> MutexGuard<'_, Weak<CredentialCell>> {
        // All operations under the lock are local Arc reads/replacements.
        self.credentials
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    fn sampling_cell(&self) -> Option<Arc<CredentialCell>> {
        self.active_cell().upgrade()
    }
}
enum Source {
    AuthorizedUser {
        json: Value,
        quota_override: Option<String>,
    },
    StandardChain,
}
impl fmt::Debug for VertexAdcCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VertexAdcCredentials")
            .field(
                "source",
                &match self.0.source {
                    Source::AuthorizedUser { .. } => "standard_authorized_user_snapshot",
                    Source::StandardChain => "standard_adc_chain",
                },
            )
            .finish_non_exhaustive()
    }
}
impl PartialEq for VertexAdcCredentials {
    fn eq(&self, other: &Self) -> bool {
        self.0.scope == other.0.scope
    }
}
impl Eq for VertexAdcCredentials {}

impl VertexAdcCredentials {
    /// Purely local preparation. No token exchange or metadata request.
    ///
    /// This is a source fingerprint, not a verified principal. The exact captured
    /// authorized-user JSON is later passed to Google's official builder. Other
    /// standard ADC types retain SDK discovery, with a fresh replay scope because
    /// the SDK does not expose their resolved identity.
    pub fn prepare_standard() -> Result<Self, VertexAdcError> {
        if let Some((bytes, json)) = captured_authorized_user() {
            let quota_override = std::env::var("GOOGLE_CLOUD_QUOTA_PROJECT").ok();
            return Ok(Self::from_authorized_user(bytes, json, quota_override));
        }
        let mut nonce = [0u8; 32];
        SystemRandom::new()
            .fill(&mut nonce)
            .map_err(|_| VertexAdcError::LeaseUnavailable)?;
        Ok(Self(Arc::new(State {
            source: Source::StandardChain,
            scope: format!("vertex-adc-lease:{}", hex(&nonce)),
            credentials: Mutex::new(Weak::new()),
        })))
    }
    fn from_authorized_user(bytes: String, json: Value, quota_override: Option<String>) -> Self {
        let material = serde_json::to_vec(&("vertex-adc-user-v1", bytes, &quota_override))
            .expect("strings serialize");
        let scope = format!(
            "vertex-adc-user:{}",
            hex(digest::digest(&digest::SHA256, &material).as_ref())
        );
        Self(Arc::new(State {
            source: Source::AuthorizedUser {
                json,
                quota_override,
            },
            scope,
            credentials: Mutex::new(Weak::new()),
        }))
    }
    /// Locally recheck the same known ADC source without fetching a token.
    /// An unresolved standard chain cannot bind a cold cache across processes.
    pub fn catalog_source(&self) -> String {
        static AMBIENT_SCOPE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        if self.can_reopen_captured_identity() {
            return self.credential_scope().to_owned();
        }
        let process = AMBIENT_SCOPE.get_or_init(|| self.credential_scope().to_owned());
        // For the opaque SDK chain, detect a changed standard local file/quota
        // selection. Its principal still is not observable without networking;
        // avoid attributing those in-process catalog facts after a restart.
        let path = selected_adc_path();
        let mut source = digest::Context::new(&digest::SHA256);
        source.update(process.as_bytes());
        if let Some(path) = path {
            source.update(path.as_os_str().as_encoded_bytes());
            if let Some(bytes) = read_adc_file(&path) {
                source.update(bytes.as_bytes());
            }
        }
        let quota = std::env::var_os("GOOGLE_CLOUD_QUOTA_PROJECT").unwrap_or_default();
        source.update(quota.as_encoded_bytes());
        hex(source.finish().as_ref())
    }

    pub fn credential_scope(&self) -> &str {
        &self.0.scope
    }

    pub(super) fn can_reopen_captured_identity(&self) -> bool {
        matches!(&self.0.source, Source::AuthorizedUser { .. })
    }

    /// A new sampling lifecycle owns the SDK worker even when the model and
    /// source snapshot remain available for selection and history projection.
    /// The Agent serializes scopes for the same model, including tool steps.
    pub fn begin_sampling_scope(&self) -> Box<dyn Send> {
        let cell = Arc::new(OnceCell::new());
        *self.0.active_cell() = Arc::downgrade(&cell);
        // Only the scope and any in-flight requests hold a strong reference.
        // On completion/Stop the SDK worker drops even if the config survives.
        Box::new(cell)
    }

    /// Used only for an actual request. Complete auth headers, including quota.
    pub async fn request_headers(&self) -> Result<HeaderMap, VertexAdcError> {
        // One-shot paths such as title generation do not open a sampling
        // scope. Do not keep the SDK refresh worker after assembling headers.
        let cell = self.0.sampling_cell().unwrap_or_default();
        let credentials = cell
            .get_or_init(|| async {
                // Build only on the first actual ADC request. The Google SDK
                // continues to own source detection, credentials and refresh;
                // only its non-metadata HTTP requests use the host transport.
                let client = crate::http_client_builder()
                    .no_redirects()
                    .no_retries()
                    .build()
                    .map_err(|_| VertexAdcError::TokenUnavailable)?;
                let transport = host_adc_transport(client);
                match &self.0.source {
                    Source::AuthorizedUser {
                        json,
                        quota_override,
                    } => {
                        let mut builder = credentials::user_account::Builder::new(json.clone())
                            .with_scopes([CLOUD_PLATFORM_SCOPE])
                            .with_http_transport(transport.clone());
                        if let Some(quota) = quota_override {
                            builder = builder.with_quota_project_id(quota);
                        }
                        builder.build().map_err(map_build_error)
                    }
                    Source::StandardChain => credentials::Builder::default()
                        .with_scopes([CLOUD_PLATFORM_SCOPE])
                        .with_http_transport(transport)
                        .build()
                        .map_err(map_build_error),
                }
            })
            .await
            .as_ref()
            .map_err(|e| *e)?;
        match credentials.headers(Extensions::new()).await {
            Ok(CacheableResource::New { mut data, .. }) => {
                // Do not serialize/format provider headers. Mark sensitive values
                // in case reqwest diagnostics format their request objects.
                let authorization = data
                    .get_mut(reqwest::header::AUTHORIZATION)
                    .filter(|value| !value.is_empty())
                    .ok_or(VertexAdcError::InvalidHeaders)?;
                authorization.set_sensitive(true);
                Ok(data)
            }
            // No EntityTag is provided, so the SDK contract requires New.
            Ok(CacheableResource::NotModified) => Err(VertexAdcError::InvalidHeaders),
            Err(error) => Err(map_credential_error(error)),
        }
    }
}
impl super::gemini::GeminiHeaders for VertexAdcCredentials {
    fn sampling_scope(&self) -> Option<Box<dyn Send>> {
        Some(self.begin_sampling_scope())
    }

    fn headers(&self) -> futures::future::BoxFuture<'_, Result<HeaderMap, ModelError>> {
        Box::pin(async move {
            self.request_headers()
                .await
                .map_err(VertexAdcError::into_model_error)
        })
    }
}

/// Only the SDK's standard path priority is mirrored, and only to capture a
/// user-account document once. All other types/errors remain the SDK's concern.
fn selected_adc_path() -> Option<std::path::PathBuf> {
    std::env::var_os("GOOGLE_APPLICATION_CREDENTIALS")
        .map(std::path::PathBuf::from)
        .or_else(standard_adc_path)
}
fn captured_authorized_user() -> Option<(String, Value)> {
    capture_authorized_user_file(&selected_adc_path()?)
}
fn capture_authorized_user_file(path: &std::path::Path) -> Option<(String, Value)> {
    let bytes = read_adc_file(path)?;
    let json: Value = serde_json::from_str(&bytes).ok()?;
    (json.get("type").and_then(Value::as_str) == Some("authorized_user")).then_some((bytes, json))
}
fn read_adc_file(path: &std::path::Path) -> Option<String> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK);
    }
    let file = options.open(path).ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_CAPTURE_BYTES {
        return None;
    }
    use std::io::Read;
    let mut bytes = String::new();
    file.take(MAX_CAPTURE_BYTES + 1)
        .read_to_string(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= MAX_CAPTURE_BYTES).then_some(bytes)
}
#[cfg(windows)]
fn standard_adc_path() -> Option<std::path::PathBuf> {
    std::env::var_os("APPDATA")
        .map(|p| std::path::PathBuf::from(p).join("gcloud/application_default_credentials.json"))
}
#[cfg(not(windows))]
fn standard_adc_path() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME").map(|p| {
        std::path::PathBuf::from(p).join(".config/gcloud/application_default_credentials.json")
    })
}
// The vendor's HTTP factory owns Google authentication semantics (including
// retries). The host receives each finished HTTP request and selects its
// actual, complete URL route; it adds neither retry nor redirect behavior.
fn host_adc_transport(client: crate::HttpClient) -> Transport {
    Transport::new(
        move |mut request: reqwest::Request, options: RequestOptions| {
            let client = client.clone();
            async move {
                if let Some(timeout) = options.timeout {
                    let effective = request
                        .timeout()
                        .copied()
                        .map_or(timeout, |own| own.min(timeout));
                    *request.timeout_mut() = Some(effective);
                }
                client.execute(request).await.map_err(|error| {
                    let fact = ModelTransportKind::from_http(&error);
                    // Mirror the official SDK's reqwest connection/request error
                    // retry class; known host configuration failures cannot recover.
                    let transient = !matches!(
                        fact,
                        ModelTransportKind::ProxyConfiguration
                            | ModelTransportKind::ProxyAutomaticUnsupported
                    ) && !matches!(
                        &error,
                        crate::HttpError::Redirect
                            | crate::HttpError::Route(crate::network_policy::RouteError::Closed)
                    ) && (error.is_timeout()
                        || error.is_connect()
                        || error.is_request());
                    CredentialsError::from_source(transient, error)
                })
            }
        },
    )
}

fn map_credential_error(error: CredentialsError) -> VertexAdcError {
    // Retain host network facts without examining or formatting SDK/provider
    // messages, which may include sensitive response bodies.
    use std::error::Error as _;
    let mut source = error.source();
    while let Some(cause) = source {
        if let Some(http) = cause.downcast_ref::<crate::HttpError>() {
            return VertexAdcError::HostTransport {
                kind: ModelTransportKind::from_http(http),
                transient: error.is_transient(),
            };
        }
        source = cause.source();
    }
    if error.is_transient() {
        VertexAdcError::TokenTemporarilyUnavailable
    } else {
        VertexAdcError::TokenUnavailable
    }
}

fn map_build_error(error: google_cloud_auth::build_errors::Error) -> VertexAdcError {
    if error.is_loading() {
        VertexAdcError::SourceUnavailable
    } else if error.is_unknown_type() || error.is_not_supported() {
        VertexAdcError::UnsupportedSource
    } else {
        VertexAdcError::InvalidSource
    }
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use google_cloud_auth::credentials::{CredentialsProvider, EntityTag};
    use http::HeaderValue;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[derive(Debug)]
    struct SyntheticHeaders {
        calls: Arc<AtomicUsize>,
    }
    impl CredentialsProvider for SyntheticHeaders {
        async fn headers(
            &self,
            _: Extensions,
        ) -> Result<CacheableResource<HeaderMap>, google_cloud_auth::errors::CredentialsError>
        {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let mut data = HeaderMap::new();
            data.insert(
                "authorization",
                HeaderValue::from_static("Bearer synthetic-only"),
            );
            data.insert(
                "x-goog-user-project",
                HeaderValue::from_static("billing-fixture"),
            );
            Ok(CacheableResource::New {
                entity_tag: EntityTag::new(),
                data,
            })
        }
        async fn universe_domain(&self) -> Option<String> {
            None
        }
    }
    fn with_credentials(credentials: Credentials) -> (VertexAdcCredentials, Arc<CredentialCell>) {
        let cell = Arc::new(OnceCell::new_with(Some(Ok(credentials))));
        let auth = VertexAdcCredentials(Arc::new(State {
            source: Source::StandardChain,
            scope: "synthetic-test-lease".into(),
            credentials: Mutex::new(Arc::downgrade(&cell)),
        }));
        (auth, cell)
    }
    #[tokio::test]
    async fn complete_headers_and_redacted_debug_from_shared_provider() {
        let calls = Arc::new(AtomicUsize::new(0));
        let (auth, _scope) = with_credentials(Credentials::from(SyntheticHeaders {
            calls: calls.clone(),
        }));
        assert_eq!(auth, auth.clone());
        let headers = auth.request_headers().await.unwrap();
        assert_eq!(headers["authorization"], "Bearer synthetic-only");
        assert_eq!(headers["x-goog-user-project"], "billing-fixture");
        assert!(headers["authorization"].is_sensitive());
        assert!(!format!("{auth:?}").contains("synthetic-only"));
        auth.clone().request_headers().await.unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }
    #[tokio::test]
    async fn sdk_errors_are_typed_without_their_payload() {
        for transient in [false, true] {
            let (auth, _scope) =
                with_credentials(credentials::testing::error_credentials(transient));
            let error = auth.request_headers().await.unwrap_err();
            assert_eq!(
                error,
                if transient {
                    VertexAdcError::TokenTemporarilyUnavailable
                } else {
                    VertexAdcError::TokenUnavailable
                }
            );
            assert!(!format!("{error:?} {error}").contains("test-only"));
            let model_error = error.into_model_error();
            assert_eq!(
                model_error.facts(),
                Some(ModelFailureFacts::VertexAdc(error))
            );
            assert_eq!(model_error.is_retryable(), transient);
            assert!(!format!("{model_error:?}").contains("test-only"));
        }
    }
    fn user_json(endpoint: &str, refresh: &str, quota: &str) -> Value {
        serde_json::json!({"type":"authorized_user","client_id":"synthetic-client","client_secret":"synthetic-secret","refresh_token":refresh,"quota_project_id":quota,"token_uri":endpoint})
    }
    #[tokio::test]
    async fn official_sdk_token_requests_route_by_full_url_not_only_origin() {
        async fn token_proxy(
            token: &'static str,
        ) -> (reqwest::Url, tokio::task::JoinHandle<String>) {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();
            let worker = tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let request = read_request(&mut socket).await;
                token_response(&mut socket, token, 3600).await;
                request
            });
            (
                reqwest::Url::parse(&format!("http://{address}")).unwrap(),
                worker,
            )
        }
        let (first_proxy, first_worker) = token_proxy("synthetic-one").await;
        let (second_proxy, second_worker) = token_proxy("synthetic-two").await;
        let selected = Arc::new(Mutex::new(Vec::<String>::new()));
        let seen = selected.clone();
        let client = crate::http_client_builder()
            .no_redirects()
            .no_retries()
            .timeout(std::time::Duration::from_secs(3))
            .route_for_tests(move |url| {
                seen.lock().unwrap().push(url.as_str().into());
                let proxy = if url.query() == Some("lane=two") {
                    second_proxy.clone()
                } else {
                    first_proxy.clone()
                };
                async move { Ok(Some(proxy)) }
            })
            .build()
            .unwrap();
        let transport = host_adc_transport(client);
        for (lane, token) in [("one", "synthetic-one"), ("two", "synthetic-two")] {
            let url = format!("http://adc.fixture.invalid/token?lane={lane}");
            let provider = credentials::user_account::Builder::new(user_json(
                &url,
                "synthetic-refresh",
                "quota",
            ))
            .with_scopes([CLOUD_PLATFORM_SCOPE])
            .with_http_transport(transport.clone())
            .build()
            .unwrap();
            let (auth, _scope) = with_credentials(provider);
            let headers = auth.request_headers().await.unwrap();
            assert_eq!(headers["authorization"], format!("Bearer {token}"));
        }
        assert_eq!(
            selected.lock().unwrap().as_slice(),
            [
                "http://adc.fixture.invalid/token?lane=one",
                "http://adc.fixture.invalid/token?lane=two"
            ]
        );
        assert!(
            first_worker
                .await
                .unwrap()
                .starts_with("POST http://adc.fixture.invalid/token?lane=one ")
        );
        assert!(
            second_worker
                .await
                .unwrap()
                .starts_with("POST http://adc.fixture.invalid/token?lane=two ")
        );
    }

    #[tokio::test]
    async fn local_snapshot_does_not_start_auth_and_scope_tracks_source_not_access_token() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let json = user_json(
            &format!("http://{}/token", listener.local_addr().unwrap()),
            "synthetic-refresh",
            "quota-a",
        );
        let bytes = json.to_string();
        let auth = VertexAdcCredentials::from_authorized_user(bytes.clone(), json.clone(), None);
        let same = VertexAdcCredentials::from_authorized_user(bytes.clone(), json.clone(), None);
        let changed =
            VertexAdcCredentials::from_authorized_user(bytes, json, Some("quota-b".into()));
        assert_eq!(auth, same);
        assert_ne!(auth, changed);
        assert!(!auth.credential_scope().contains("synthetic"));
        assert!(!format!("{auth:?}").contains("synthetic"));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(30), listener.accept())
                .await
                .is_err()
        );
        assert!(auth.0.sampling_cell().is_none());
    }
    #[tokio::test]
    async fn official_user_account_loopback_preserves_quota_and_reuses_token() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = read_request(&mut socket).await;
            assert!(request.contains("synthetic-refresh"));
            assert!(request.contains(r#""grant_type":"refresh_token""#));
            let body =
                r#"{"access_token":"synthetic-access","token_type":"Bearer","expires_in":3600}"#;
            socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
            // A shared provider must not request another token for each tool step.
            assert!(
                tokio::time::timeout(std::time::Duration::from_millis(100), listener.accept())
                    .await
                    .is_err()
            );
        });
        let json = user_json(&endpoint, "synthetic-refresh", "quota-json");
        let auth = VertexAdcCredentials::from_authorized_user(
            json.to_string(),
            json,
            Some("quota-env".into()),
        );
        let _scope = auth.begin_sampling_scope();
        let first = auth.request_headers().await.unwrap();
        assert_eq!(first["authorization"], "Bearer synthetic-access");
        assert_eq!(first["x-goog-user-project"], "quota-env");
        assert_eq!(first, auth.clone().request_headers().await.unwrap());
        server.await.unwrap();
    }
    const VERTEX_TEST_PATH: &str = "/v1/projects/resource-project/locations/us-central1/publishers/google/models/gemini-2.5-flash:streamGenerateContent?alt=sse";
    const INITIAL_TOKEN_TTL_SECS: u64 = 3600;

    #[test]
    fn official_adc_token_requests_use_host_proxy_and_its_configuration_errors() {
        run_isolated_adc_case("proxy");
        run_isolated_adc_case("proxy-invalid");
        run_isolated_adc_case("redirect");
    }

    #[test]
    fn standard_adc_lookup_snapshot_and_metadata_in_isolated_processes() {
        for mode in [
            "known",
            "explicit",
            "missing",
            "malformed",
            "unknown",
            "metadata",
        ] {
            run_isolated_adc_case(mode);
        }
    }

    #[test]
    fn official_adc_refresh_flows_through_native_vertex_transport() {
        run_isolated_adc_case("transport");
    }

    // Process isolation is deliberate: ADC uses environment variables. No test
    // mutates this process's HOME/credential environment or reads the user's ADC.
    fn run_isolated_adc_case(mode: &'static str) {
        use std::{
            io::Write,
            sync::{Mutex, atomic::AtomicBool},
            time::Duration,
        };
        let dir = tempfile::tempdir().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let address = listener.local_addr().unwrap();
        let endpoint = if matches!(mode, "proxy" | "proxy-invalid") {
            "http://adc.fixture.invalid/token?path=host-route".to_owned()
        } else {
            format!("http://{address}/token")
        };
        let path = match mode {
            "known" => {
                #[cfg(windows)]
                let relative = "gcloud/application_default_credentials.json";
                #[cfg(not(windows))]
                let relative = ".config/gcloud/application_default_credentials.json";
                dir.path().join(relative)
            }
            _ => dir.path().join("explicit.json"),
        };
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        match mode {
            "known" | "explicit" | "transport" | "proxy" | "proxy-invalid" | "redirect" => {
                std::fs::write(
                    &path,
                    user_json(&endpoint, "synthetic-original-refresh", "quota-json").to_string(),
                )
                .unwrap()
            }
            "malformed" => std::fs::write(&path, "{invalid synthetic-json").unwrap(),
            "unknown" => std::fs::write(&path, r#"{"type":"synthetic_unknown"}"#).unwrap(),
            _ => {}
        }
        let stop = Arc::new(AtomicBool::new(false));
        let captured = Arc::new(Mutex::new(Vec::<String>::new()));
        let thread_stop = stop.clone();
        let thread_captured = captured.clone();
        let server = std::thread::spawn(move || {
            let mut token_requests = 0;
            let mut generation_requests = 0;
            while !thread_stop.load(Ordering::SeqCst) {
                let Ok((mut socket, _)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(2));
                    continue;
                };
                // Do not inherit the listener's nonblocking mode. A client
                // may also open and cancel a TCP connection without an HTTP
                // request; it must not count as OAuth or a generation.
                socket.set_nonblocking(false).unwrap();
                socket
                    .set_write_timeout(Some(Duration::from_secs(8)))
                    .unwrap();
                let Some(request) = read_isolated_request(&mut socket) else {
                    continue;
                };
                if mode == "redirect" && request.starts_with("POST /token ") {
                    thread_captured.lock().unwrap().push(request);
                    let response = format!(
                        "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://{address}/forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    socket.write_all(response.as_bytes()).unwrap();
                    continue;
                }
                let (content_type, body) = if mode == "transport" {
                    if request.starts_with("POST /token ") {
                        token_requests += 1;
                        let (token, expiry) = if token_requests == 1 {
                            ("synthetic-initial-token", INITIAL_TOKEN_TTL_SECS)
                        } else {
                            ("synthetic-renewed-token", 3600)
                        };
                        (
                            "application/json",
                            serde_json::json!({
                                "access_token": token, "token_type": "Bearer", "expires_in": expiry
                            })
                            .to_string(),
                        )
                    } else {
                        generation_requests += 1;
                        let event = serde_json::json!({
                            "candidates": [{
                                "content": {"role":"model", "parts":[{"text":format!("Native Vertex reply {generation_requests}")}]},
                                "finishReason":"STOP"
                            }]
                        });
                        ("text/event-stream", format!("data: {event}\n\n"))
                    }
                } else if request.starts_with("GET /computeMetadata/v1/universe/universe-domain") {
                    ("application/json", "googleapis.com".to_owned())
                } else if request.contains("synthetic-new-refresh") {
                    ("application/json", r#"{"access_token":"synthetic-new-token","token_type":"Bearer","expires_in":3600}"#.to_owned())
                } else {
                    ("application/json", r#"{"access_token":"synthetic-original-token","token_type":"Bearer","expires_in":3600}"#.to_owned())
                };
                thread_captured.lock().unwrap().push(request);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nMetadata-Flavor: Google\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                socket.write_all(response.as_bytes()).unwrap();
            }
        });
        let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
        cmd.arg("--exact")
            .arg("model::vertex_adc::tests::isolated_standard_adc_child")
            .arg("--nocapture")
            .env("CLEW_VERTEX_ADC_TEST_MODE", mode)
            .env("CLEW_VERTEX_ADC_TEST_FILE", &path)
            .env("HOME", dir.path())
            .env("APPDATA", dir.path())
            .env("GCE_METADATA_HOST", address.to_string())
            .env("GOOGLE_CLOUD_QUOTA_PROJECT", "quota-env")
            .env_remove("GOOGLE_APPLICATION_CREDENTIALS")
            .env_remove("CLOUDSDK_CONFIG")
            .env_remove("RUST_LOG");
        for name in [
            "http_proxy",
            "https_proxy",
            "all_proxy",
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "ALL_PROXY",
        ] {
            cmd.env_remove(name);
        }
        cmd.env("CLEW_PROXY_MODE", "auto")
            .env_remove("no_proxy")
            .env("NO_PROXY", "*");
        if matches!(mode, "proxy" | "proxy-invalid") {
            cmd.env_remove("NO_PROXY")
                .env("HTTP_PROXY", format!("http://{address}"));
            if mode == "proxy-invalid" {
                cmd.env("CLEW_PROXY_MODE", "invalid-fixture-mode");
            }
        }
        if mode == "metadata" {
            // Google's credential implementation, not a user proxy, owns
            // GCE/AWS metadata traffic. A configured proxy must not receive it.
            let unavailable = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let proxy = unavailable.local_addr().unwrap();
            drop(unavailable);
            cmd.env_remove("NO_PROXY")
                .env("ALL_PROXY", format!("http://{proxy}"));
        }
        if !matches!(mode, "known" | "metadata") {
            cmd.env("GOOGLE_APPLICATION_CREDENTIALS", &path);
        }
        if mode == "transport" {
            // Exercise the empty cancelled connection path every time.
            drop(std::net::TcpStream::connect(address).unwrap());
        }
        let output = cmd.output().unwrap();
        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
        assert!(
            output.status.success(),
            "mode {mode}: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        let requests = captured.lock().unwrap();
        match mode {
            "known" | "explicit" | "proxy" => {
                assert_eq!(requests.len(), 2, "{mode}");
                if mode == "proxy" {
                    assert!(
                        requests.iter().all(|request| request
                            .starts_with("POST http://adc.fixture.invalid/token?path=host-route "))
                    );
                }
                assert!(requests[0].contains("synthetic-original-refresh"));
                assert!(requests[1].contains("synthetic-new-refresh"));
            }
            "proxy-invalid" => assert!(
                requests.is_empty(),
                "invalid host configuration must not send ADC tokens"
            ),
            "redirect" => {
                assert_eq!(
                    requests.len(),
                    1,
                    "ADC refresh token must not be redirected or replayed"
                );
                assert!(requests[0].starts_with("POST /token "));
            }
            "metadata" => {
                assert!(requests.iter().any(|r| r.starts_with(
                    "GET /computeMetadata/v1/instance/service-accounts/default/token"
                )))
            }
            "transport" => {
                assert_eq!(requests.len(), 4);
                for (oauth, generation, token) in [
                    (&requests[0], &requests[1], "synthetic-initial-token"),
                    (&requests[2], &requests[3], "synthetic-renewed-token"),
                ] {
                    assert!(oauth.starts_with("POST /token "));
                    assert!(oauth.contains("synthetic-original-refresh"));
                    assert!(oauth.contains(r#""grant_type":"refresh_token""#));
                    let (head, body) = generation.split_once("\r\n\r\n").unwrap();
                    assert!(head.starts_with(&format!("POST {VERTEX_TEST_PATH} ")));
                    let headers = head.to_ascii_lowercase();
                    assert!(headers.contains(&format!("authorization: bearer {token}")));
                    assert!(headers.contains("x-goog-user-project: quota-env"));
                    assert!(!headers.contains("x-goog-api-key:"));
                    let json: Value = serde_json::from_str(body).unwrap();
                    assert_eq!(json["contents"][0]["role"], "user");
                    assert_eq!(
                        json["contents"][0]["parts"][0]["text"],
                        "Vertex ADC native fixture"
                    );
                    assert_eq!(json["generationConfig"]["maxOutputTokens"], 128);
                }
            }
            _ => assert!(
                requests.is_empty(),
                "invalid explicit ADC must not fall back to metadata"
            ),
        }
        assert!(std::net::TcpStream::connect(address).is_err());
    }

    fn read_isolated_request(socket: &mut std::net::TcpStream) -> Option<String> {
        use std::{
            io::{ErrorKind, Read},
            time::{Duration, Instant},
        };
        let deadline = Instant::now() + Duration::from_secs(8);
        let mut bytes = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                assert!(bytes.is_empty(), "incomplete ADC fixture HTTP request");
                return None;
            }
            socket.set_read_timeout(Some(remaining)).unwrap();
            match socket.read(&mut chunk) {
                Ok(0) => {
                    assert!(bytes.is_empty(), "truncated ADC fixture HTTP request");
                    return None;
                }
                Ok(n) => bytes.extend_from_slice(&chunk[..n]),
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(error)
                    if bytes.is_empty()
                        && matches!(
                            error.kind(),
                            ErrorKind::TimedOut
                                | ErrorKind::WouldBlock
                                | ErrorKind::ConnectionReset
                        ) =>
                {
                    return None;
                }
                Err(error) => panic!("failed to read ADC fixture HTTP request: {error}"),
            }
            if let Some(end) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                let header = std::str::from_utf8(&bytes[..end]).unwrap();
                let length = header
                    .lines()
                    .find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("content-length")
                            .then(|| value.trim().parse::<usize>().unwrap())
                    })
                    .unwrap_or(0);
                if bytes.len() >= end + 4 + length {
                    return Some(String::from_utf8(bytes).unwrap());
                }
            }
        }
    }

    #[tokio::test]
    async fn isolated_standard_adc_child() {
        let Ok(mode) = std::env::var("CLEW_VERTEX_ADC_TEST_MODE") else {
            return;
        };
        if mode == "transport" {
            use crate::model::{GeminiProviderConfig, Model, ModelRequest, ModelResponse};
            use std::time::Duration;
            let config = GeminiProviderConfig::vertex(
                "vertex-fixture",
                "gemini-2.5-flash",
                "resource-project",
                "us-central1",
                Duration::from_secs(5),
                Duration::from_secs(10),
                128,
            )
            .unwrap();
            let address: std::net::SocketAddr =
                std::env::var("GCE_METADATA_HOST").unwrap().parse().unwrap();
            assert!(address.ip().is_loopback());
            let mut model = config
                .connect()
                .unwrap()
                .with_test_endpoint(format!("http://{address}{VERTEX_TEST_PATH}"));
            let _scope = model.sampling_scope().expect("Vertex sampling scope");
            let request = || {
                ModelRequest::new(
                    String::new(),
                    vec![crate::HistoryEntry::UserMessage(
                        "Vertex ADC native fixture".to_owned(),
                    )],
                    vec![],
                )
            };
            let first = tokio::time::timeout(Duration::from_secs(14), model.sample(request()))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                first.into_assistant_parts().0,
                ModelResponse::FinalText("Native Vertex reply 1".into())
            );
            // Advance only this child's clock between real HTTP requests.
            // SDK token expiry and scheduled renewal are still exercised,
            // independently of wall-clock load in the parent Cargo suite.
            tokio::time::pause();
            tokio::time::advance(Duration::from_secs(INITIAL_TOKEN_TTL_SECS + 1)).await;
            tokio::time::resume();
            let renewed = tokio::time::timeout(Duration::from_secs(14), model.sample(request()))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                renewed.into_assistant_parts().0,
                ModelResponse::FinalText("Native Vertex reply 2".into())
            );
            return;
        }
        let path = std::path::PathBuf::from(std::env::var_os("CLEW_VERTEX_ADC_TEST_FILE").unwrap());
        let auth = VertexAdcCredentials::prepare_standard().unwrap();
        assert!(auth.0.sampling_cell().is_none());
        assert_eq!(
            auth.can_reopen_captured_identity(),
            matches!(
                mode.as_str(),
                "known" | "explicit" | "proxy" | "proxy-invalid" | "redirect"
            ),
            "do not reuse non-captured identity for an auxiliary request"
        );
        match mode.as_str() {
            "known" | "explicit" | "proxy" => {
                let mut replacement: Value =
                    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                replacement["refresh_token"] = Value::String("synthetic-new-refresh".into());
                std::fs::write(&path, replacement.to_string()).unwrap();
                let next = VertexAdcCredentials::prepare_standard().unwrap();
                assert_ne!(auth, next);
                let _scope = auth.begin_sampling_scope();
                let headers = auth.request_headers().await.unwrap();
                assert_eq!(headers["authorization"], "Bearer synthetic-original-token");
                assert_eq!(headers["x-goog-user-project"], "quota-env");
                assert_eq!(headers, auth.clone().request_headers().await.unwrap());
                let next_headers = next.request_headers().await.unwrap();
                assert_eq!(next_headers["authorization"], "Bearer synthetic-new-token");
            }
            "proxy-invalid" => {
                let got = auth.request_headers().await.unwrap_err();
                assert_eq!(
                    got,
                    VertexAdcError::HostTransport {
                        kind: ModelTransportKind::ProxyConfiguration,
                        transient: false,
                    }
                );
                let model = got.into_model_error();
                assert!(!model.is_retryable());
                assert_eq!(
                    model.facts(),
                    Some(ModelFailureFacts::Transport(
                        ModelTransportKind::ProxyConfiguration
                    ))
                );
            }
            "redirect" => {
                assert!(auth.request_headers().await.is_err());
            }
            "missing" | "malformed" | "unknown" => {
                let expected = match mode.as_str() {
                    "missing" => VertexAdcError::SourceUnavailable,
                    "malformed" => VertexAdcError::InvalidSource,
                    _ => VertexAdcError::UnsupportedSource,
                };
                assert_eq!(auth.request_headers().await.unwrap_err(), expected);
            }
            "metadata" => {
                let next = VertexAdcCredentials::prepare_standard().unwrap();
                assert_ne!(auth, next); // no unsupported claim of stable principal
                let headers =
                    tokio::time::timeout(std::time::Duration::from_secs(5), auth.request_headers())
                        .await
                        .unwrap()
                        .unwrap();
                assert_eq!(headers["authorization"], "Bearer synthetic-original-token");
                assert_eq!(headers["x-goog-user-project"], "quota-env");
            }
            _ => unreachable!(),
        }
    }

    async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
        let mut bytes = Vec::new();
        let mut chunk = [0; 4096];
        loop {
            let n = socket.read(&mut chunk).await.unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&chunk[..n]);
            if let Some(end) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
                let header = String::from_utf8_lossy(&bytes[..end]);
                let length = header
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("content-length: ")
                            .and_then(|n| n.parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                if bytes.len() >= end + 4 + length {
                    return String::from_utf8(bytes).unwrap();
                }
            }
        }
    }
    async fn token_response(socket: &mut tokio::net::TcpStream, token: &str, expires: u64) {
        let body =
            serde_json::json!({"access_token":token,"token_type":"Bearer","expires_in":expires})
                .to_string();
        socket.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await.unwrap();
    }
    #[tokio::test]
    async fn official_token_refresh_uses_same_captured_source() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            for (token, expiry) in [("synthetic-first", 1), ("synthetic-renewed", 3600)] {
                let (mut socket, _) =
                    tokio::time::timeout(std::time::Duration::from_secs(13), listener.accept())
                        .await
                        .unwrap()
                        .unwrap();
                let request = read_request(&mut socket).await;
                assert!(request.contains("synthetic-frozen-refresh"));
                token_response(&mut socket, token, expiry).await;
            }
        });
        let json = user_json(&endpoint, "synthetic-frozen-refresh", "quota-json");
        let auth = VertexAdcCredentials::from_authorized_user(json.to_string(), json, None);
        let scope = auth.credential_scope().to_owned();
        let _scope = auth.begin_sampling_scope();
        let first = auth.request_headers().await.unwrap();
        assert_eq!(first["authorization"], "Bearer synthetic-first");
        // Let the first token expire. Official SDK refresh cadence is ten seconds
        // for short-lived tokens; request_headers waits for that same provider.
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
        let next = tokio::time::timeout(std::time::Duration::from_secs(13), auth.request_headers())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(next["authorization"], "Bearer synthetic-renewed");
        assert_eq!(next["x-goog-user-project"], "quota-json");
        assert_eq!(auth.credential_scope(), scope);
        server.await.unwrap();
    }
    #[tokio::test]
    async fn idle_model_and_one_shot_title_leave_no_official_refresh() {
        tokio::join!(verify_refresh_stops(true), verify_refresh_stops(false));
    }

    async fn verify_refresh_stops(scoped: bool) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            read_request(&mut socket).await;
            token_response(&mut socket, "synthetic-first", 1).await;
            drop(socket);
            rx.await.unwrap();
            assert!(
                tokio::time::timeout(std::time::Duration::from_millis(10400), listener.accept())
                    .await
                    .is_err()
            );
        });
        let json = user_json(&endpoint, "synthetic-refresh", "quota-json");
        let auth = VertexAdcCredentials::from_authorized_user(json.to_string(), json, None);
        let retained = auth.clone();
        let scope = scoped.then(|| auth.begin_sampling_scope());
        auth.request_headers().await.unwrap();
        assert_eq!(retained.0.sampling_cell().is_some(), scoped);
        drop(scope);
        assert!(retained.0.sampling_cell().is_none());
        tx.send(()).unwrap();
        server.await.unwrap();
        assert!(retained.0.sampling_cell().is_none());
    }

    #[test]
    fn ending_old_sampling_scope_keeps_newer_scope() {
        let json = user_json(
            "http://127.0.0.1:1/token",
            "synthetic-refresh",
            "quota-json",
        );
        let auth = VertexAdcCredentials::from_authorized_user(json.to_string(), json, None);
        let old = auth.begin_sampling_scope();
        let current = auth.begin_sampling_scope();
        let cell = auth.0.active_cell().clone();
        drop(old);
        assert!(Weak::ptr_eq(&auth.0.active_cell(), &cell));
        assert!(auth.0.sampling_cell().is_some());
        drop(current);
        assert!(auth.0.sampling_cell().is_none());
    }

    #[test]
    fn eager_capture_skips_nonregular_and_oversized_sources() {
        let dir = tempfile::tempdir().unwrap();
        assert!(capture_authorized_user_file(dir.path()).is_none());
        let large = dir.path().join("large.json");
        std::fs::write(&large, " ".repeat(MAX_CAPTURE_BYTES as usize + 1)).unwrap();
        assert!(capture_authorized_user_file(&large).is_none());
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let fifo = dir.path().join("credentials.fifo");
            let c_path = std::ffi::CString::new(fifo.as_os_str().as_bytes()).unwrap();
            // An isolated synthetic FIFO, never the user's credential path.
            assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
            let start = std::time::Instant::now();
            assert!(capture_authorized_user_file(&fifo).is_none());
            assert!(start.elapsed() < std::time::Duration::from_secs(1));
        }
    }
}
