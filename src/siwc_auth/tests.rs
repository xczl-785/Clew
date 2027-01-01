use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64};
use serde_json::{Value, json};
fn signed(claims: Value) -> String {
    let pair = ring::signature::RsaKeyPair::from_pkcs8(include_bytes!("test-key.pk8")).unwrap();
    let input = format!(
        "{}.{}",
        B64.encode(br#"{"alg":"RS256","kid":"offline-key"}"#),
        B64.encode(serde_json::to_vec(&claims).unwrap())
    );
    let mut sig = vec![0; pair.public().modulus_len()];
    pair.sign(
        &ring::signature::RSA_PKCS1_SHA256,
        &ring::rand::SystemRandom::new(),
        input.as_bytes(),
        &mut sig,
    )
    .unwrap();
    format!("{input}.{}", B64.encode(sig))
}
fn jwks() -> Value {
    serde_json::from_str(include_str!("test-jwks.json")).unwrap()
}
#[test]
fn siwc_oidc_verifies_signature_and_bound_identity() {
    let token = signed(
        json!({"iss":ISSUER,"sub":"offline-subject","aud":"issued-client","exp":5000,"iat":900,"nonce":"attempt","email":"fixture@example.invalid"}),
    );
    assert_eq!(
        oidc::verify(
            &token,
            &jwks(),
            "issued-client",
            Some("attempt"),
            1000,
            None
        )
        .unwrap()
        .subject,
        "offline-subject"
    );
    for (client, nonce, now, kind) in [
        ("different-client", "attempt", 1000, AuthErrorKind::Oidc),
        ("issued-client", "other-attempt", 1000, AuthErrorKind::Oidc),
        (
            "issued-client",
            "attempt",
            5061,
            AuthErrorKind::IdentityExpired,
        ),
    ] {
        assert_eq!(
            oidc::verify(&token, &jwks(), client, Some(nonce), now, None)
                .unwrap_err()
                .kind,
            kind
        );
    }
    assert_eq!(
        oidc::verify(
            &token,
            &json!({"keys":[]}),
            "issued-client",
            Some("attempt"),
            1000,
            None
        )
        .unwrap_err()
        .kind,
        AuthErrorKind::Network
    );
    let mut altered = token.into_bytes();
    let n = altered.len();
    altered[n - 10] = if altered[n - 10] == b'A' { b'B' } else { b'A' };
    assert!(
        oidc::verify(
            std::str::from_utf8(&altered).unwrap(),
            &jwks(),
            "issued-client",
            Some("attempt"),
            1000,
            None
        )
        .is_err()
    );
}
struct Directory(std::path::PathBuf);
impl Directory {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!(
            "siwc-auth-offline-{}",
            new_registration_id().unwrap()
        ));
        std::fs::create_dir_all(&p).unwrap();
        Self(p)
    }
}
impl Drop for Directory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
#[test]
fn siwc_stored_status_reads_only_the_bound_registration() {
    let dir = Directory::new();
    let missing_root = dir.0.join("absent-account-storage");
    assert_eq!(
        SiwcConnection::stored_status(&missing_root, "offline").unwrap(),
        ConnectionStatus::SignedOut
    );
    assert!(!missing_root.exists());
    assert!(SiwcConnection::stored_status(&dir.0, "../outside").is_err());
    let _connection =
        SiwcConnection::test_connection(dir.0.clone(), "offline", "synthetic-access").unwrap();
    std::fs::write(dir.0.join("unrelated.siwc"), b"not an account record").unwrap();
    let path = dir.0.join("offline.siwc");
    let original = std::fs::read(&path).unwrap();
    assert_eq!(
        SiwcConnection::stored_status(&dir.0, "offline").unwrap(),
        ConnectionStatus::Ready
    );
    assert_eq!(std::fs::read(path).unwrap(), original);
    assert!(SiwcConnection::stored_status(&dir.0, "unrelated").is_err());
}
#[tokio::test]
async fn siwc_ready_record_is_protected_and_leases_same_account_token() {
    let dir = Directory::new();
    let conn = SiwcConnection::new(dir.0.clone(), "offline".to_owned()).unwrap();
    let r = Record {
        client_id: Some("issued-client".to_owned()),
        status: ConnectionStatus::Ready,
        identity: Some(oidc::Identity {
            issuer: ISSUER.to_owned(),
            subject: "fixture-sub".to_owned(),
            email: Some("fixture@example.invalid".to_owned()),
        }),
        tokens: Some(Tokens {
            access: "fake-token-protected".to_owned(),
            refresh: Some("fake-refresh".to_owned()),
            id: None,
            scopes: vec!["chatgpt.tokens.use.direct".to_owned()],
            expires_at: now() + 3600,
            earliest_refresh_at: 0,
        }),
        ..Record::default()
    };
    storage::save(&dir.0, "offline", &r).unwrap();
    assert!(
        !std::fs::read(dir.0.join("offline.siwc"))
            .unwrap()
            .windows(b"fake-token-protected".len())
            .any(|w| w == b"fake-token-protected")
    );
    assert_eq!(conn.access_token().await.unwrap(), "fake-token-protected");
    assert!(conn.take_usage_notice().unwrap());
    assert!(!conn.take_usage_notice().unwrap());
    assert_eq!(
        list_connections(&dir.0).unwrap()[0].status,
        ConnectionStatus::Ready
    );
    let other = SiwcConnection::new(dir.0.clone(), "offline".to_owned()).unwrap();
    assert_eq!(conn.scope_id(), other.scope_id());
}
struct FakeHttp {
    responses: std::sync::Mutex<std::collections::VecDeque<Result<HttpResponse, SiwcAuthError>>>,
    requests: std::sync::Mutex<Vec<HttpRequest>>,
}
impl FakeHttp {
    fn new(responses: Vec<Result<HttpResponse, SiwcAuthError>>) -> Arc<Self> {
        Arc::new(Self {
            responses: std::sync::Mutex::new(responses.into()),
            requests: std::sync::Mutex::new(vec![]),
        })
    }
}
impl AuthHttp for FakeHttp {
    fn send(
        &self,
        request: HttpRequest,
    ) -> futures::future::BoxFuture<'_, Result<HttpResponse, SiwcAuthError>> {
        Box::pin(async move {
            self.requests.lock().unwrap().push(request);
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected offline HTTP")
        })
    }
}
fn response(status: u16, body: Value) -> Result<HttpResponse, SiwcAuthError> {
    Ok(HttpResponse {
        status,
        body: serde_json::to_vec(&body).unwrap(),
    })
}
fn discovery() -> Value {
    json!({"issuer":ISSUER,"authorization_endpoint":format!("{ISSUER}/api/accounts/authorize"),"token_endpoint":format!("{ISSUER}/api/accounts/oauth/token"),"revocation_endpoint":format!("{ISSUER}/api/accounts/oauth/revoke"),"jwks_uri":format!("{ISSUER}/.well-known/jwks.json")})
}

#[tokio::test]
async fn siwc_failed_discovery_does_not_mutate_account() {
    let dir = Directory::new();
    let mut connection =
        SiwcConnection::new(dir.0.clone(), "failed-initial-attempt".to_owned()).unwrap();
    let http = FakeHttp::new(vec![response(
        403,
        json!({"error":"fixture-discovery-denied"}),
    )]);
    connection.http = http.clone();
    let result = connection
        .begin_login(
            |_| panic!("discovery failed before a browser URL exists"),
            LoginCancellation::new(),
        )
        .await;
    assert_eq!(result.unwrap_err().kind, AuthErrorKind::HttpStatus(403));
    assert_eq!(http.requests.lock().unwrap().len(), 1);
    let record = storage::read(&dir.0, "failed-initial-attempt").unwrap();
    assert_eq!(record.status, ConnectionStatus::SignedOut);
    assert_eq!(record.generation, 0);
    assert!(list_connections(&dir.0).unwrap().is_empty());
    assert!(connection.saved_connection().is_err());
    assert!(!dir.0.join("failed-initial-attempt.siwc").exists());
}

#[tokio::test]
async fn siwc_cancelled_initial_attempt_does_not_persist() {
    let dir = Directory::new();
    let mut connection =
        SiwcConnection::new(dir.0.clone(), "cancelled-initial-attempt".to_owned()).unwrap();
    connection.http = FakeHttp::new(vec![response(200, discovery())]);
    let cancellation = LoginCancellation::new();
    let signal = cancellation.clone();
    assert_eq!(
        connection
            .begin_login(move |_| signal.cancel(), cancellation)
            .await
            .unwrap_err()
            .kind,
        AuthErrorKind::Cancelled
    );
    assert_eq!(
        storage::read(&dir.0, "cancelled-initial-attempt")
            .unwrap()
            .generation,
        0
    );
    assert!(list_connections(&dir.0).unwrap().is_empty());
    assert!(!dir.0.join("cancelled-initial-attempt.siwc").exists());
}

#[test]
fn siwc_account_listing_requires_issued_client_and_verified_identity_but_keeps_disconnected_accounts()
 {
    let dir = Directory::new();
    let identity = oidc::Identity {
        issuer: ISSUER.to_owned(),
        subject: "offline-subject".to_owned(),
        email: None,
    };
    for (id, client, verified) in [
        ("empty-attempt", None, None),
        (
            "client-only-attempt",
            Some("issued-client".to_owned()),
            None,
        ),
        ("identity-only-invalid", None, Some(identity.clone())),
        (
            "empty-client-invalid",
            Some(String::new()),
            Some(identity.clone()),
        ),
    ] {
        storage::save(
            &dir.0,
            id,
            &Record {
                client_id: client,
                identity: verified,
                generation: 7,
                ..Record::default()
            },
        )
        .unwrap();
    }
    for (id, status) in [
        ("disconnected-account", ConnectionStatus::SignedOut),
        ("identity-only-account", ConnectionStatus::IdentityOnly),
        ("expired-account", ConnectionStatus::NeedsLogin),
    ] {
        storage::save(
            &dir.0,
            id,
            &Record {
                client_id: Some("issued-client".to_owned()),
                identity: Some(identity.clone()),
                status,
                ..Record::default()
            },
        )
        .unwrap();
    }
    let listed = list_connections(&dir.0).unwrap();
    assert_eq!(listed.len(), 3);
    assert!(listed.iter().any(
        |connection| connection.registration_id == "disconnected-account"
            && connection.status == ConnectionStatus::SignedOut
    ));
    assert!(listed.iter().any(
        |connection| connection.registration_id == "identity-only-account"
            && connection.status == ConnectionStatus::IdentityOnly
    ));
    assert!(dir.0.join("empty-attempt.siwc").exists());
}
fn expired_connection(dir: &Directory, http: Arc<FakeHttp>) -> SiwcConnection {
    let mut conn =
        SiwcConnection::test_connection(dir.0.clone(), "offline", "fake-old-access").unwrap();
    conn.http = http;
    let mut r = storage::read(&dir.0, "offline").unwrap();
    let t = r.tokens.as_mut().unwrap();
    t.expires_at = now() - 1;
    t.refresh = Some("fake-old-refresh".to_owned());
    storage::save(&dir.0, "offline", &r).unwrap();
    conn
}
#[tokio::test]
async fn siwc_rotation_is_atomic_and_second_connection_reloads_latest_bundle() {
    let dir = Directory::new();
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({"access_token":"fake-new-access","refresh_token":"fake-new-refresh","token_type":"Bearer","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}),
        ),
    ]);
    let conn = expired_connection(&dir, http.clone());
    assert_eq!(conn.access_token().await.unwrap(), "fake-new-access");
    let mut other = SiwcConnection::new(dir.0.clone(), "offline".to_owned()).unwrap();
    other.http = http.clone();
    assert_eq!(other.access_token().await.unwrap(), "fake-new-access");
    let r = storage::read(&dir.0, "offline").unwrap();
    assert_eq!(
        r.tokens.unwrap().refresh.as_deref(),
        Some("fake-new-refresh")
    );
    assert_eq!(http.requests.lock().unwrap().len(), 2);
    let requests = http.requests.lock().unwrap();
    let form = requests[1].form.as_ref().unwrap();
    assert!(
        form.iter()
            .any(|(k, v)| k == "client_id" && v == "offline-issued-client")
    );
    assert!(!form.iter().any(|(k, _)| k == "scope"));
}
#[tokio::test]
async fn siwc_transient_refresh_retries_and_terminal_refresh_requires_login() {
    for terminal in [false, true] {
        let dir = Directory::new();
        let mut responses = vec![
            response(200, discovery()),
            if terminal {
                response(400, json!({"error":"invalid_grant"}))
            } else {
                Err(error(AuthErrorKind::Network))
            },
        ];
        if !terminal {
            responses.extend([
                response(200, discovery()),
                response(
                    200,
                    json!({
                        "access_token":"recovered", "token_type":"Bearer", "expires_in":3600
                    }),
                ),
            ]);
        }
        let http = FakeHttp::new(responses);
        let conn = expired_connection(&dir, http.clone());
        assert_eq!(
            conn.access_token().await.unwrap_err().kind,
            if terminal {
                AuthErrorKind::NeedsLogin
            } else {
                AuthErrorKind::Network
            }
        );
        if terminal {
            assert_eq!(
                conn.access_token().await.unwrap_err().kind,
                AuthErrorKind::NeedsLogin
            );
        } else {
            assert_eq!(conn.access_token().await.unwrap(), "recovered");
        }
        assert_eq!(
            storage::read(&dir.0, "offline").unwrap().tokens.is_none(),
            terminal
        );
    }
}

#[tokio::test]
async fn siwc_disconnect_preserves_registration_and_blocks_late_generations() {
    let dir = Directory::new();
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        Ok(HttpResponse {
            status: 200,
            body: vec![],
        }),
    ]);
    let conn = expired_connection(&dir, http.clone());
    let generation = conn.saved_connection().unwrap().generation;
    assert!(conn.disconnect().await.unwrap().remote_revoked);
    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::SignedOut
    );
    let r = storage::read(&dir.0, "offline").unwrap();
    assert!(r.tokens.is_none());
    assert!(r.client_id.is_some());
    assert!(r.identity.is_some());
    assert!(r.generation > generation);
    let requests = http.requests.lock().unwrap();
    let form = requests[1].form.as_ref().unwrap();
    assert!(
        form.iter()
            .any(|(k, v)| k == "token" && v == "fake-old-refresh")
    );
    assert!(
        form.iter()
            .any(|(k, v)| k == "token_type_hint" && v == "refresh_token")
    );
}

#[tokio::test]
async fn siwc_disconnect_revokes_access_when_no_refresh_token_exists() {
    let dir = Directory::new();
    let mut connection =
        SiwcConnection::test_connection(dir.0.clone(), "offline", "fake-access-only").unwrap();
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(400, json!({"error":"offline-revocation-rejected"})),
    ]);
    connection.http = http.clone();

    assert!(!connection.disconnect().await.unwrap().remote_revoked);
    assert_eq!(connection.status().unwrap(), ConnectionStatus::SignedOut);
    assert!(storage::read(&dir.0, "offline").unwrap().tokens.is_none());
    let requests = http.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    let form = requests[1].form.as_ref().unwrap();
    assert!(
        form.iter()
            .any(|(k, v)| k == "token" && v == "fake-access-only")
    );
    assert!(
        form.iter()
            .any(|(k, v)| k == "token_type_hint" && v == "access_token")
    );
}
#[test]
fn siwc_valid_identity_without_plan_scope_is_not_inference_permission() {
    let tokens=parse_tokens(&json!({"access_token":"fake-identity-access","token_type":"Bearer","expires_in":3600,"scope":"openid profile email"}),None).unwrap();
    assert_eq!(token_status(&tokens), ConnectionStatus::IdentityOnly);
    assert!(
        !format!(
            "{:?}",
            LoginProgress {
                url: "https://auth.openai.com/authorize?id_token_hint=SECRET".to_owned(),
                browser_opened: false
            }
        )
        .contains("SECRET")
    );
}
struct LoginHttp {
    nonce: std::sync::Mutex<String>,
    challenge: std::sync::Mutex<String>,
    subject: String,
    scope: String,
    block: bool,
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    requests: std::sync::Mutex<Vec<HttpRequest>>,
}
impl LoginHttp {
    fn new(subject: &str, scope: &str, block: bool) -> Arc<Self> {
        Arc::new(Self {
            nonce: std::sync::Mutex::new(String::new()),
            challenge: std::sync::Mutex::new(String::new()),
            subject: subject.to_owned(),
            scope: scope.to_owned(),
            block,
            entered: tokio::sync::Notify::new(),
            release: tokio::sync::Notify::new(),
            requests: std::sync::Mutex::new(vec![]),
        })
    }
}
impl AuthHttp for LoginHttp {
    fn send(
        &self,
        request: HttpRequest,
    ) -> futures::future::BoxFuture<'_, Result<HttpResponse, SiwcAuthError>> {
        Box::pin(async move {
            let url = request.url.clone();
            let form = request.form.clone();
            self.requests.lock().unwrap().push(request);
            if url.ends_with("openid-configuration") {
                return response(200, discovery());
            }
            if url.ends_with("jwks.json") {
                return response(200, jwks());
            }
            if url.ends_with("revoke") {
                return Ok(HttpResponse {
                    status: 200,
                    body: vec![],
                });
            }
            let form = form.unwrap();
            let get = |k: &str| form.iter().find(|(key, _)| key == k).unwrap().1.as_str();
            assert_eq!(get("grant_type"), "authorization_code");
            assert_eq!(get("resource"), RESOURCE);
            assert_eq!(
                B64.encode(
                    ring::digest::digest(&ring::digest::SHA256, get("code_verifier").as_bytes())
                        .as_ref()
                ),
                *self.challenge.lock().unwrap()
            );
            self.entered.notify_one();
            if self.block {
                self.release.notified().await;
            }
            let nonce = self.nonce.lock().unwrap().clone();
            let id = signed(
                json!({"iss":ISSUER,"sub":self.subject,"aud":get("client_id"),"exp":now()+3600,"iat":now(),"nonce":nonce,"email":"fixture@example.invalid"}),
            );
            response(
                200,
                json!({"access_token":"fake-login-access","refresh_token":"fake-login-refresh","id_token":id,"token_type":"Bearer","expires_in":3600,"scope":self.scope}),
            )
        })
    }
}
async fn call_callback(uri: &str, state: &str, client: Option<&str>) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut u = url::Url::parse(uri).unwrap();
    {
        let mut q = u.query_pairs_mut();
        q.append_pair("state", state)
            .append_pair("code", "offline-code");
        if let Some(id) = client {
            q.append_pair("client_id", id);
        }
    }
    let mut socket = tokio::net::TcpStream::connect(("127.0.0.1", u.port().unwrap()))
        .await
        .unwrap();
    socket
        .write_all(
            format!(
                "GET {}?{} HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n",
                u.path(),
                u.query().unwrap()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut text = String::new();
    tokio::time::timeout(Duration::from_secs(3), socket.read_to_string(&mut text))
        .await
        .unwrap()
        .unwrap();
    text
}
fn progress(http: Arc<LoginHttp>, include_client: bool) -> impl Fn(LoginProgress) + Send + Sync {
    move |p| {
        assert!(
            !p.browser_opened,
            "offline tests must never launch a real OAuth browser"
        );
        let u = url::Url::parse(&p.url).unwrap();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        *http.nonce.lock().unwrap() = q["nonce"].clone();
        *http.challenge.lock().unwrap() = q["code_challenge"].clone();
        let redirect = q["redirect_uri"].clone();
        let state = q["state"].clone();
        tokio::spawn(async move {
            assert!(
                call_callback(&redirect, "wrong-state", None)
                    .await
                    .starts_with("HTTP/1.1 400")
            );
            assert!(
                call_callback(
                    &redirect,
                    &state,
                    if include_client {
                        Some("issued-client")
                    } else {
                        None
                    }
                )
                .await
                .starts_with("HTTP/1.1 200")
            );
        });
    }
}
#[tokio::test]
async fn siwc_login_real_loopback_validates_identity_scope_and_reuses_registration() {
    for plan in [false, true] {
        let dir = Directory::new();
        let http = LoginHttp::new(
            "fixture-sub",
            if plan {
                "openid chatgpt.tokens.use.direct"
            } else {
                "openid profile email"
            },
            false,
        );
        let mut conn = SiwcConnection::new(dir.0.clone(), "offline".to_owned()).unwrap();
        conn.http = http.clone();
        let state = conn
            .begin_login(progress(http.clone(), true), LoginCancellation::new())
            .await
            .unwrap();
        assert_eq!(
            state,
            if plan {
                ConnectionStatus::Ready
            } else {
                ConnectionStatus::IdentityOnly
            }
        );
        assert_eq!(
            conn.saved_connection().unwrap().client_id.as_deref(),
            Some("issued-client")
        );
        if !plan {
            assert_eq!(
                conn.access_token().await.unwrap_err().kind,
                AuthErrorKind::PlanNotEnabled
            );
        } else {
            assert_eq!(conn.access_token().await.unwrap(), "fake-login-access");
        }
        let captured = std::sync::Mutex::new(String::new());
        let p = progress(http.clone(), false);
        conn.begin_login(
            |value| {
                *captured.lock().unwrap() = value.url.clone();
                p(value)
            },
            LoginCancellation::new(),
        )
        .await
        .unwrap();
        let u = url::Url::parse(&captured.into_inner().unwrap()).unwrap();
        let q: std::collections::HashMap<_, _> = u.query_pairs().into_owned().collect();
        assert_eq!(q["client_id"], "issued-client");
        assert!(q.contains_key("id_token_hint"));
        assert!(!q.contains_key("agent_name_hint"));
    }
}
#[tokio::test]
async fn siwc_cancel_closes_only_owned_callback_and_old_result_cannot_reactivate() {
    let dir = Directory::new();
    let http = LoginHttp::new("fixture-sub", "chatgpt.tokens.use.direct", true);
    let mut conn = SiwcConnection::new(dir.0.clone(), "offline".to_owned()).unwrap();
    conn.http = http.clone();
    let conn = Arc::new(conn);
    let task = {
        let c = conn.clone();
        let h = http.clone();
        tokio::spawn(async move {
            c.begin_login(progress(h, true), LoginCancellation::new())
                .await
        })
    };
    http.entered.notified().await;
    assert!(conn.disconnect().await.unwrap().remote_revoked);
    http.release.notify_one();
    assert_eq!(
        task.await.unwrap().unwrap_err().kind,
        AuthErrorKind::Superseded
    );
    assert_eq!(conn.status().unwrap(), ConnectionStatus::SignedOut);
    let unrelated = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let cancel = LoginCancellation::new();
    let callback = std::sync::Mutex::new(None);
    let other = cancel.clone();
    assert_eq!(
        conn.begin_login(
            |p| {
                let u = url::Url::parse(&p.url).unwrap();
                let redirect = u
                    .query_pairs()
                    .find(|(k, _)| k == "redirect_uri")
                    .unwrap()
                    .1
                    .into_owned();
                *callback.lock().unwrap() =
                    Some(url::Url::parse(&redirect).unwrap().port().unwrap());
                other.cancel();
            },
            cancel
        )
        .await
        .unwrap_err()
        .kind,
        AuthErrorKind::Cancelled
    );
    let port = callback.into_inner().unwrap().unwrap();
    assert_ne!(
        port, 1455,
        "offline login tests must not share the production callback port"
    );
    let released = tokio::net::TcpListener::bind(("127.0.0.1", port))
        .await
        .unwrap();
    drop(released);
    let client = tokio::net::TcpStream::connect(unrelated.local_addr().unwrap())
        .await
        .unwrap();
    let (_, peer) = tokio::time::timeout(Duration::from_secs(3), unrelated.accept())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(peer, client.local_addr().unwrap());
}
#[tokio::test]
async fn siwc_reauthorization_wrong_subject_does_not_replace_working_identity() {
    let dir = Directory::new();
    let http = LoginHttp::new("different-subject", "chatgpt.tokens.use.direct", false);
    let mut conn =
        SiwcConnection::test_connection(dir.0.clone(), "offline", "fake-existing-access").unwrap();
    conn.http = http.clone();
    assert_eq!(
        conn.begin_login(progress(http, false), LoginCancellation::new())
            .await
            .unwrap_err()
            .kind,
        AuthErrorKind::AccountMismatch
    );
    assert_eq!(conn.access_token().await.unwrap(), "fake-existing-access");
    assert_eq!(
        storage::read(&dir.0, "offline")
            .unwrap()
            .identity
            .unwrap()
            .subject,
        "offline-fixture-subject"
    );
}
struct RefreshDuringCancel {
    entered: tokio::sync::Notify,
    release: tokio::sync::Notify,
    refreshes: std::sync::atomic::AtomicUsize,
}
impl AuthHttp for RefreshDuringCancel {
    fn send(
        &self,
        request: HttpRequest,
    ) -> futures::future::BoxFuture<'_, Result<HttpResponse, SiwcAuthError>> {
        Box::pin(async move {
            if request.url.ends_with("openid-configuration") {
                return response(200, discovery());
            }
            if request.url.ends_with("jwks.json") {
                self.entered.notify_one();
                self.release.notified().await;
                return response(200, jwks());
            }
            self.refreshes
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let id = signed(
                json!({"iss":ISSUER,"sub":"offline-fixture-subject","aud":"offline-issued-client","exp":now()+3600}),
            );
            response(
                200,
                json!({"access_token":"fake-owned-access","refresh_token":"fake-owned-refresh","id_token":id,"token_type":"Bearer","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}),
            )
        })
    }
}
#[tokio::test]
async fn siwc_cancelled_lease_wait_keeps_completed_rotation_and_serializes_other_connection() {
    let dir = Directory::new();
    let mut conn = SiwcConnection::test_connection(dir.0.clone(), "offline", "fake-old").unwrap();
    let mut r = storage::read(&dir.0, "offline").unwrap();
    r.tokens.as_mut().unwrap().expires_at = now() - 1;
    r.tokens.as_mut().unwrap().refresh = Some("old-refresh".to_owned());
    storage::save(&dir.0, "offline", &r).unwrap();
    let http = Arc::new(RefreshDuringCancel {
        entered: tokio::sync::Notify::new(),
        release: tokio::sync::Notify::new(),
        refreshes: std::sync::atomic::AtomicUsize::new(0),
    });
    conn.http = http.clone();
    let mut second = SiwcConnection::new(dir.0.clone(), "offline".to_owned()).unwrap();
    second.http = http.clone();
    let first = tokio::spawn(async move { conn.access_token().await });
    http.entered.notified().await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    let second = tokio::spawn(async move { second.access_token().await });
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert_eq!(http.refreshes.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert!(!second.is_finished());
    http.release.notify_one();
    assert_eq!(second.await.unwrap().unwrap(), "fake-owned-access");
    let r = storage::read(&dir.0, "offline").unwrap();
    assert_eq!(r.status, ConnectionStatus::Ready);
    assert_eq!(
        r.tokens.unwrap().refresh.as_deref(),
        Some("fake-owned-refresh")
    );
    assert_eq!(http.refreshes.load(std::sync::atomic::Ordering::SeqCst), 1);
}
#[cfg(windows)]
struct SaveFailureHttp {
    inner: Arc<FakeHttp>,
    path: std::path::PathBuf,
}
#[cfg(windows)]
impl AuthHttp for SaveFailureHttp {
    fn send(
        &self,
        request: HttpRequest,
    ) -> futures::future::BoxFuture<'_, Result<HttpResponse, SiwcAuthError>> {
        Box::pin(async move {
            if request.form.is_some() {
                let mut permissions = std::fs::metadata(&self.path).unwrap().permissions();
                permissions.set_readonly(true);
                std::fs::set_permissions(&self.path, permissions).unwrap();
            }
            self.inner.send(request).await
        })
    }
}
#[tokio::test]
#[cfg(windows)]
#[allow(clippy::permissions_set_readonly_false)] // Windows readonly attribute, not Unix permissions.
async fn siwc_successful_rotation_save_failure_reports_storage_without_issuing_token() {
    let dir = Directory::new();
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({"access_token":"fake-new-access","refresh_token":"fake-new-refresh","token_type":"Bearer","expires_in":3600,"scope":"chatgpt.tokens.use.direct"}),
        ),
    ]);
    let mut conn = expired_connection(&dir, http.clone());
    let path = dir.0.join("offline.siwc");
    conn.http = Arc::new(SaveFailureHttp {
        inner: http.clone(),
        path: path.clone(),
    });
    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::Storage
    );
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(false);
    std::fs::set_permissions(path, permissions).unwrap();
    assert_eq!(conn.status().unwrap(), ConnectionStatus::Ready);
    assert_eq!(http.requests.lock().unwrap().len(), 2);
}
#[tokio::test]
async fn siwc_refresh_http_and_non_json_failures_remain_retryable() {
    for failed in [
        response(408, json!({})),
        response(429, json!({})),
        response(500, json!({})),
        Ok(HttpResponse {
            status: 200,
            body: b"not json".to_vec(),
        }),
    ] {
        let dir = Directory::new();
        let http = FakeHttp::new(vec![
            response(200, discovery()),
            failed,
            response(200, discovery()),
            response(
                200,
                json!({"access_token":"recovered", "token_type":"Bearer", "expires_in":3600}),
            ),
        ]);
        let conn = expired_connection(&dir, http);
        assert!(conn.access_token().await.is_err());
        assert_eq!(conn.status().unwrap(), ConnectionStatus::Ready);
        assert_eq!(conn.access_token().await.unwrap(), "recovered");
        assert_eq!(
            storage::read(&dir.0, "offline")
                .unwrap()
                .tokens
                .unwrap()
                .refresh
                .as_deref(),
            Some("fake-old-refresh")
        );
    }
}

#[tokio::test]
async fn siwc_unadopted_access_only_candidate_revoke_has_no_secret_diagnostic() {
    let http = FakeHttp::new(vec![Ok(HttpResponse {
        status: 200,
        body: vec![],
    })]);
    drop(CandidateRevoke::new(
        http.clone(),
        format!("{ISSUER}/api/accounts/oauth/revoke"),
        "fake-issued-client".to_owned(),
        &json!({"access_token":"fake-access-only"}),
    ));
    for _ in 0..30 {
        if !http.requests.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let requests = http.requests.lock().unwrap();
    let form = requests[0].form.as_ref().unwrap();
    assert!(
        form.iter()
            .any(|(k, v)| k == "token" && v == "fake-access-only")
    );
    assert!(
        form.iter()
            .any(|(k, v)| k == "token_type_hint" && v == "access_token")
    );
}

#[tokio::test]
async fn siwc_prepare_resolves_route_without_http_and_pins_the_send() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let endpoint = format!("http://{}/token", listener.local_addr().unwrap());
    let routes = Arc::new(AtomicUsize::new(0));
    let http = NetworkHttp(
        crate::http_client_builder()
            .no_redirects()
            .timeout(Duration::from_secs(2))
            .route_for_tests({
                let routes = Arc::clone(&routes);
                move |_| {
                    let attempt = routes.fetch_add(1, Ordering::SeqCst);
                    async move {
                        if attempt == 0 {
                            Err(crate::network_policy::RouteError::InvalidConfiguration)
                        } else {
                            Ok(None)
                        }
                    }
                }
            })
            .build()
            .unwrap(),
    );
    let request = || HttpRequest {
        url: endpoint.clone(),
        form: Some(vec![("refresh_token".into(), "fake-old-refresh".into())]),
    };
    let failure = http.prepare(request()).await.err().expect("route failure");
    assert_eq!(
        failure.kind,
        AuthErrorKind::Proxy(crate::ModelTransportKind::ProxyConfiguration)
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
    let prepared = http.prepare(request()).await.unwrap();
    assert_eq!(routes.load(Ordering::SeqCst), 2);
    assert!(
        tokio::time::timeout(Duration::from_millis(20), listener.accept())
            .await
            .is_err()
    );
    let receive = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut bytes = Vec::new();
        while !bytes.ends_with(b"refresh_token=fake-old-refresh") {
            let mut buffer = [0; 1024];
            let n = stream.read(&mut buffer).await.unwrap();
            assert!(n > 0 && bytes.len() < 8192);
            bytes.extend_from_slice(&buffer[..n]);
        }
        assert!(bytes.starts_with(b"POST /token HTTP/1.1"));
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}")
            .await
            .unwrap();
    });
    assert_eq!(prepared.await.unwrap().status, 200);
    receive.await.unwrap();
    assert_eq!(
        routes.load(Ordering::SeqCst),
        2,
        "pinned request must not resolve again"
    );
}

#[tokio::test]
async fn siwc_refresh_prepare_failure_keeps_protected_ready_record() {
    struct FailingPrepare(Arc<FakeHttp>);
    impl AuthHttp for FailingPrepare {
        fn send(&self, request: HttpRequest) -> AuthResponseFuture<'_> {
            self.0.send(request)
        }
        fn prepare(
            &self,
            _request: HttpRequest,
        ) -> futures::future::BoxFuture<'_, Result<AuthResponseFuture<'_>, SiwcAuthError>> {
            Box::pin(async {
                Err(error(AuthErrorKind::Proxy(
                    crate::ModelTransportKind::ProxyConfiguration,
                )))
            })
        }
    }
    let dir = Directory::new();
    let fake = FakeHttp::new(vec![response(200, discovery())]);
    let mut conn = expired_connection(&dir, fake.clone());
    let original = std::fs::read(dir.0.join("offline.siwc")).unwrap();
    conn.http = Arc::new(FailingPrepare(fake.clone()));
    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::Proxy(crate::ModelTransportKind::ProxyConfiguration)
    );
    assert_eq!(conn.status().unwrap(), ConnectionStatus::Ready);
    assert_eq!(std::fs::read(dir.0.join("offline.siwc")).unwrap(), original);
    let requests = fake.requests.lock().unwrap();
    assert_eq!(requests.len(), 1, "only read-only discovery may dispatch");
    assert!(requests[0].form.is_none());
}

#[test]
fn siwc_clock_skew_is_bounded_and_scopes_are_unordered() {
    let token = signed(json!({"iss":ISSUER,"sub":"s","aud":"c","exp":950,"iat":1180,"nbf":1180}));
    assert!(oidc::verify(&token, &jwks(), "c", None, 1000, None).is_ok());
    assert!(oidc::verify(&token, &jwks(), "c", None, 1010, None).is_err());
    let future = signed(json!({"iss":ISSUER,"sub":"s","aud":"c","exp":5000,"iat":1181}));
    assert!(oidc::verify(&future, &jwks(), "c", None, 1000, None).is_err());
    assert!(same_scopes(
        &["b".into(), "a".into(), "a".into()],
        &["a".into(), "b".into()]
    ));
}

#[tokio::test]
async fn siwc_rotated_refresh_survives_jwks_outage_and_identity_is_validated_before_use() {
    let dir = Directory::new();
    let token = signed(
        json!({"iss":ISSUER,"sub":"offline-fixture-subject","aud":"offline-issued-client","exp":now()+3600}),
    );
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"new-access", "refresh_token":"new-refresh", "id_token":token,
                "token_type":"Bearer", "expires_in":3600
            }),
        ),
        Err(error(AuthErrorKind::Network)),
        response(200, discovery()),
        response(200, jwks()),
    ]);
    let conn = expired_connection(&dir, http.clone());
    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::Network
    );
    let record = storage::read(&dir.0, "offline").unwrap();
    assert!(record.pending_identity_validation);
    assert_eq!(
        record.tokens.unwrap().refresh.as_deref(),
        Some("new-refresh")
    );
    assert_eq!(conn.access_token().await.unwrap(), "new-access");
    assert!(
        !storage::read(&dir.0, "offline")
            .unwrap()
            .pending_identity_validation
    );
    assert_eq!(
        http.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.form.is_some())
            .count(),
        1
    );
}

#[tokio::test]
async fn siwc_expired_pending_identity_refreshes_durable_grant_after_restart() {
    let dir = Directory::new();
    let expired = signed(json!({
        "iss":ISSUER,"sub":"offline-fixture-subject","aud":"offline-issued-client",
        "exp":now().saturating_sub(3600)
    }));
    let first = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"pending-access","refresh_token":"rotated-refresh",
                "id_token":expired,"token_type":"Bearer","expires_in":3600
            }),
        ),
        Err(error(AuthErrorKind::Network)),
    ]);
    let conn = expired_connection(&dir, first);
    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::Network
    );
    drop(conn);
    let record = storage::read(&dir.0, "offline").unwrap();
    assert!(record.pending_identity_validation);
    assert_eq!(
        record.tokens.unwrap().refresh.as_deref(),
        Some("rotated-refresh")
    );

    let resumed = FakeHttp::new(vec![
        response(200, discovery()),
        response(200, jwks()),
        response(200, discovery()),
        // Even after proving the old identity's binding, a failed refresh
        // must not release its pending old access token.
        Err(error(AuthErrorKind::Network)),
        response(200, discovery()),
        response(200, discovery()),
        // OIDC permits refresh responses to omit ID tokens indefinitely.
        response(
            200,
            json!({
                "access_token":"verified-access","refresh_token":"rotated-again",
                "token_type":"Bearer","expires_in":3600
            }),
        ),
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"next-access","token_type":"Bearer","expires_in":3600
            }),
        ),
    ]);
    let mut reopened = SiwcConnection::new(dir.0.clone(), "offline".into()).unwrap();
    reopened.http = resumed.clone();
    assert_eq!(
        reopened.access_token().await.unwrap_err().kind,
        AuthErrorKind::Network
    );
    let record = storage::read(&dir.0, "offline").unwrap();
    assert!(record.pending_identity_validation);
    assert_eq!(record.status, ConnectionStatus::Ready);
    assert_eq!(
        record.tokens.unwrap().refresh.as_deref(),
        Some("rotated-refresh")
    );

    assert_eq!(reopened.access_token().await.unwrap(), "verified-access");
    let mut record = storage::read(&dir.0, "offline").unwrap();
    assert!(!record.pending_identity_validation);
    assert_eq!(
        record.tokens.as_ref().unwrap().refresh.as_deref(),
        Some("rotated-again")
    );
    let calls = resumed.requests.lock().unwrap().len();
    assert_eq!(reopened.access_token().await.unwrap(), "verified-access");
    assert_eq!(resumed.requests.lock().unwrap().len(), calls);

    // Later regular refresh also succeeds without ID; no sticky pending loop.
    record.tokens.as_mut().unwrap().expires_at = now().saturating_sub(1);
    storage::save(&dir.0, "offline", &record).unwrap();
    assert_eq!(reopened.access_token().await.unwrap(), "next-access");
    let record = storage::read(&dir.0, "offline").unwrap();
    assert!(!record.pending_identity_validation);
    assert_eq!(
        record.tokens.unwrap().refresh.as_deref(),
        Some("rotated-again")
    );
    let requests = resumed.requests.lock().unwrap();
    let refresh_tokens: Vec<_> = requests
        .iter()
        .filter_map(|r| {
            r.form
                .as_ref()?
                .iter()
                .find(|(k, _)| k == "refresh_token")
                .map(|(_, v)| v.as_str())
        })
        .collect();
    assert_eq!(
        refresh_tokens,
        ["rotated-refresh", "rotated-refresh", "rotated-again"]
    );
}

#[tokio::test]
async fn siwc_expired_pending_identity_does_not_bypass_new_id_verification() {
    let dir = Directory::new();
    let expired = signed(json!({
        "iss":ISSUER,"sub":"offline-fixture-subject","aud":"offline-issued-client",
        "exp":now().saturating_sub(3600)
    }));
    let mismatch = signed(json!({
        "iss":ISSUER,"sub":"another-account","aud":"offline-issued-client",
        "exp":now()+3600
    }));
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(200, jwks()),
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"wrong-account-access","id_token":mismatch,
                "token_type":"Bearer","expires_in":3600
            }),
        ),
    ]);
    let conn = expired_connection(&dir, http);
    let mut record = storage::read(&dir.0, "offline").unwrap();
    record.pending_identity_validation = true;
    record.tokens.as_mut().unwrap().id = Some(expired);
    storage::save(&dir.0, "offline", &record).unwrap();

    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::AccountMismatch
    );
    let record = storage::read(&dir.0, "offline").unwrap();
    assert_eq!(record.status, ConnectionStatus::NeedsLogin);
    assert!(record.tokens.is_none());
}

#[tokio::test]
async fn siwc_pending_identity_future_clock_keeps_refresh_without_leasing_access() {
    let dir = Directory::new();
    let future = signed(json!({
        "iss":ISSUER,"sub":"offline-fixture-subject","aud":"offline-issued-client",
        "exp":now()+3600,"nbf":now()+600
    }));
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"not-yet-valid","refresh_token":"rotated-refresh",
                "id_token":future,"token_type":"Bearer","expires_in":3600
            }),
        ),
        response(200, jwks()),
        response(200, discovery()),
    ]);
    let conn = expired_connection(&dir, http.clone());
    for _ in 0..2 {
        assert_eq!(
            conn.access_token().await.unwrap_err().kind,
            AuthErrorKind::IdentityNotYetValid
        );
    }
    let record = storage::read(&dir.0, "offline").unwrap();
    assert!(record.pending_identity_validation);
    assert_eq!(record.status, ConnectionStatus::Ready);
    assert_eq!(
        record.tokens.unwrap().refresh.as_deref(),
        Some("rotated-refresh")
    );
    assert_eq!(
        http.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|r| r.form.is_some())
            .count(),
        1
    );
}

#[tokio::test]
async fn siwc_invalid_rotated_identity_requires_login_without_leasing_access() {
    let dir = Directory::new();
    let token = signed(
        json!({"iss":ISSUER,"sub":"another-account","aud":"offline-issued-client","exp":now().saturating_sub(3600)}),
    );
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"untrusted-access","refresh_token":"new-refresh","id_token":token,
                "token_type":"Bearer","expires_in":3600
            }),
        ),
        response(200, jwks()),
    ]);
    let conn = expired_connection(&dir, http);
    assert_eq!(
        conn.access_token().await.unwrap_err().kind,
        AuthErrorKind::AccountMismatch
    );
    assert_eq!(conn.status().unwrap(), ConnectionStatus::NeedsLogin);
    assert!(storage::read(&dir.0, "offline").unwrap().tokens.is_none());
}

#[tokio::test]
async fn siwc_jwks_cache_is_short_lived_and_miss_reloads_once() {
    let dir = Directory::new();
    let mut conn = SiwcConnection::new(dir.0.clone(), "offline".into()).unwrap();
    let http = FakeHttp::new(vec![
        response(200, jwks()),
        response(200, jwks()),
        response(200, jwks()),
    ]);
    conn.http = http.clone();
    let token = signed(json!({"iss":ISSUER,"sub":"s","aud":"c","exp":now()+3600}));
    let d: Discovery = serde_json::from_value(discovery()).unwrap();
    conn.validate_id(&d, &token, "c", None, None).await.unwrap();
    conn.validate_id(&d, &token, "c", None, None).await.unwrap();
    assert_eq!(http.requests.lock().unwrap().len(), 1);
    *conn.jwks.lock().await = Some((std::time::Instant::now(), json!({"keys":[]})));
    conn.validate_id(&d, &token, "c", None, None).await.unwrap();
    assert_eq!(http.requests.lock().unwrap().len(), 2);
    *conn.jwks.lock().await = Some((std::time::Instant::now() - Duration::from_secs(301), jwks()));
    conn.validate_id(&d, &token, "c", None, None).await.unwrap();
    assert_eq!(http.requests.lock().unwrap().len(), 3);
}

#[test]
fn siwc_record_extensions_and_corrupt_neighbor_do_not_hide_valid_account() {
    let dir = Directory::new();
    SiwcConnection::test_connection(dir.0.clone(), "offline", "synthetic-access").unwrap();
    let record = storage::read(&dir.0, "offline").unwrap();
    let mut value = serde_json::to_value(record).unwrap();
    value["future"] = json!({"some":"metadata"});
    value["tokens"]["future"] = json!(true);
    let record: Record = serde_json::from_value(value).unwrap();
    storage::save(&dir.0, "offline", &record).unwrap();
    std::fs::write(dir.0.join("bad.siwc"), b"corrupt").unwrap();
    assert_eq!(list_connections(&dir.0).unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn siwc_root_symlink_is_supported_but_record_symlink_is_rejected() {
    use std::os::unix::{fs::PermissionsExt, fs::symlink};
    let dir = Directory::new();
    let real = dir.0.join("real");
    std::fs::create_dir(&real).unwrap();
    let linked = dir.0.join("linked");
    symlink(&real, &linked).unwrap();
    let conn = SiwcConnection::test_connection(linked.clone(), "offline", "fake").unwrap();
    assert_eq!(conn.status().unwrap(), ConnectionStatus::Ready);
    assert_eq!(
        std::fs::metadata(real.join("offline.siwc"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
    symlink(real.join("offline.siwc"), real.join("alias.siwc")).unwrap();
    assert!(SiwcConnection::stored_status(&linked, "alias").is_err());
}

#[tokio::test]
async fn siwc_legacy_uncertainty_recovers_and_scope_order_does_not_change_generation() {
    let dir = Directory::new();
    let http = FakeHttp::new(vec![
        response(200, discovery()),
        response(
            200,
            json!({
                "access_token":"recovered","token_type":"Bearer","expires_in":3600,
                "scope":"profile openid chatgpt.tokens.use.direct"
            }),
        ),
    ]);
    let conn = expired_connection(&dir, http);
    let mut r = storage::read(&dir.0, "offline").unwrap();
    r.status = ConnectionStatus::RefreshUncertain;
    r.generation = 7;
    r.tokens.as_mut().unwrap().scopes = vec![
        "openid".into(),
        "chatgpt.tokens.use.direct".into(),
        "profile".into(),
    ];
    storage::save(&dir.0, "offline", &r).unwrap();
    assert_eq!(conn.access_token().await.unwrap(), "recovered");
    let r = storage::read(&dir.0, "offline").unwrap();
    assert_eq!(r.generation, 7);
    assert_eq!(r.status, ConnectionStatus::Ready);
}
