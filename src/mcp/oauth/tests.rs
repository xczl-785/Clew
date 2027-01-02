use super::*;
use reqwest::redirect::Policy;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};

#[derive(Clone, Debug)]
pub(super) struct Request {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) body: String,
}

pub(super) struct Peer {
    pub(super) url: String,
    pub(super) requests: Arc<Mutex<Vec<Request>>>,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn reply(status: &str, extra: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{extra}\r\n{body}",
        body.len()
    )
}

pub(super) fn json_reply(status: &str, value: &Value) -> String {
    reply(
        status,
        "Content-Type: application/json\r\n",
        &value.to_string(),
    )
}

async fn read_request(socket: &mut TcpStream) -> Request {
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    let end = loop {
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(pos) = bytes.windows(4).position(|s| s == b"\r\n\r\n") {
            break pos + 4;
        }
    };
    let headers = std::str::from_utf8(&bytes[..end]).unwrap();
    let mut start = headers.lines().next().unwrap().split_ascii_whitespace();
    let method = start.next().unwrap().to_owned();
    let path = start.next().unwrap().to_owned();
    let len = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    while bytes.len() < end + len {
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0);
        bytes.extend_from_slice(&chunk[..n]);
    }
    let body = std::str::from_utf8(&bytes[end..end + len])
        .unwrap()
        .to_owned();
    Request { method, path, body }
}

pub(super) async fn peer(
    handler: impl Fn(&str, &Request) -> String + Send + Sync + 'static,
) -> Peer {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let requests: Arc<Mutex<Vec<Request>>> = Arc::default();
    let captured = requests.clone();
    let local_url = url.clone();
    let handler = Arc::new(handler);
    let task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let requests = captured.clone();
            let local_url = local_url.clone();
            let handler = handler.clone();
            tokio::spawn(async move {
                let request = read_request(&mut socket).await;
                requests.lock().unwrap().push(request.clone());
                let response = handler(&local_url, &request);
                let _ = socket.write_all(response.as_bytes()).await;
            });
        }
    });
    Peer {
        url,
        requests,
        task,
    }
}

fn fields(value: &str) -> BTreeMap<String, String> {
    url::form_urlencoded::parse(value.as_bytes())
        .into_owned()
        .collect()
}

fn fake_client() -> OAuthClient {
    OAuthClient::for_tests(
        reqwest::Client::builder()
            .no_proxy()
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .build()
            .unwrap(),
    )
}

#[tokio::test]
async fn refresh_distinguishes_connect_failure_from_a_lost_response_and_rejection() {
    let client = fake_client();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut grant = OAuthGrant {
        binding: OAuthBinding::new(
            "test",
            &Url::parse("https://example.org/mcp").unwrap(),
            &OAuthConfig::default(),
        )
        .unwrap(),
        issuer: "https://example.org".into(),
        client_id: "test".into(),
        token_endpoint: format!("http://{}/token", listener.local_addr().unwrap()),
        access: "expired".into(),
        refresh: Some("synthetic".into()),
        expires_at: Some(0),
        scopes: vec![],
    };
    drop(listener);
    assert_eq!(
        tokens::refresh(&client.http, &grant).await.err(),
        Some(OAuthError::DiscoveryUnavailable)
    );
    let lost = peer(|_, _| String::new()).await;
    grant.token_endpoint = format!("{}/token", lost.url);
    assert_eq!(
        tokens::refresh(&client.http, &grant).await.err(),
        Some(OAuthError::RefreshUnconfirmed)
    );
    assert_eq!(lost.requests.lock().unwrap().len(), 1);
    assert_eq!(
        crate::mcp::transport::auth_error(OAuthError::RefreshUnconfirmed),
        crate::mcp::McpError::Unavailable
    );
    for status in [
        "408 Request Timeout",
        "429 Too Many Requests",
        "503 Service Unavailable",
    ] {
        let outage = peer(move |_, _| json_reply(status, &json!({"error":"invalid_grant"}))).await;
        grant.token_endpoint = format!("{}/token", outage.url);
        assert_eq!(
            tokens::refresh(&client.http, &grant).await.err(),
            Some(OAuthError::RefreshUnconfirmed)
        );
        assert_eq!(outage.requests.lock().unwrap().len(), 1);
    }
    let rejected =
        peer(|_, _| json_reply("400 Bad Request", &json!({"error":"invalid_grant"}))).await;
    grant.token_endpoint = format!("{}/token", rejected.url);
    assert_eq!(
        tokens::refresh(&client.http, &grant).await.err(),
        Some(OAuthError::RefreshRejected)
    );
}

// The real host owns the durable claim only after prepare_refresh succeeds.
// Exercise delayed route selection with the actual shared client, not a raw
// reqwest adapter or an artificially delayed token response.
#[tokio::test]
async fn refresh_token_route_is_pinned_before_claim_and_not_repeated_after_it() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::sync::Notify;

    let idp = issuer(true, true).await;
    let issuer = format!("{}/tenant", idp.url);
    let resource = resource(&issuer, false, true).await;
    let grant = OAuthGrant {
        binding: binding(&resource, OAuthConfig::default()),
        issuer,
        client_id: "fixture".into(),
        token_endpoint: format!("{}/token", idp.url),
        access: "expired".into(),
        refresh: Some("refresh-first".into()),
        expires_at: Some(0),
        scopes: vec!["files:read".into()],
    };
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let selected = Arc::new(AtomicUsize::new(0));
    let client = OAuthClient {
        http: http::Http::for_tests(
            crate::http_client_builder()
                .no_redirects()
                .no_retries()
                .route_for_tests({
                    let (started, release, selected) =
                        (started.clone(), release.clone(), selected.clone());
                    let token = Url::parse(&grant.token_endpoint).unwrap();
                    move |target| {
                        let (started, release, selected) =
                            (started.clone(), release.clone(), selected.clone());
                        let token = token.clone();
                        async move {
                            if target.path() == "/token" {
                                assert_eq!(target, token);
                                selected.fetch_add(1, Ordering::SeqCst);
                                started.notify_one();
                                release.notified().await;
                            }
                            Ok(None)
                        }
                    }
                })
                .build()
                .unwrap(),
        ),
        client_metadata_url: None,
    };
    let token_requests = || {
        idp.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.path == "/token")
            .count()
    };

    // Cancellation while PAC waits is preclaim, so the previous saved grant
    // remains usable. None of the discovery traffic carries that refresh token.
    let cancel = TurnCancellation::new();
    let mut preparation = Box::pin(client.prepare_refresh(&grant, &cancel));
    tokio::select! {
        result = &mut preparation => panic!("prepare finished before token route: {:?}", result.err()),
        _ = started.notified() => {},
    }
    assert_eq!(selected.load(Ordering::SeqCst), 1);
    assert_eq!(token_requests(), 0);
    cancel.cancel();
    assert_eq!(preparation.await.err(), Some(OAuthError::Cancelled));

    // Advance only after real discovery and the token route are pending.
    // This tests the original overall deadline without a slow wall-clock test.
    let cancel = TurnCancellation::new();
    let mut preparation = Box::pin(client.prepare_refresh(&grant, &cancel));
    tokio::select! {
        result = &mut preparation => panic!("prepare finished before token route: {:?}", result.err()),
        _ = started.notified() => {},
    }
    assert_eq!(selected.load(Ordering::SeqCst), 2);
    tokio::time::pause();
    tokio::time::advance(NETWORK_DEADLINE).await;
    assert_eq!(preparation.await.err(), Some(OAuthError::Timeout));
    tokio::time::resume();
    assert_eq!(token_requests(), 0);
    assert_eq!(grant.refresh_token(), Some("refresh-first"));

    // A subsequent ordinary refresh can consume the unchanged old grant once.
    // No second PAC lookup is allowed between preparation and dispatch.
    let cancel = TurnCancellation::new();
    let mut preparation = Box::pin(client.prepare_refresh(&grant, &cancel));
    tokio::select! {
        result = &mut preparation => panic!("prepare finished before token route: {:?}", result.err()),
        _ = started.notified() => {},
    }
    release.notify_one();
    let prepared = preparation.await.unwrap();
    assert_eq!(selected.load(Ordering::SeqCst), 3);
    assert_eq!(token_requests(), 0);
    let rotated = prepared.send().await.unwrap();
    assert_eq!(rotated.refresh_token(), Some("refresh-next"));
    assert_eq!(selected.load(Ordering::SeqCst), 3);
    assert_eq!(token_requests(), 1);
}

async fn issuer(s256: bool, require_iss: bool) -> Peer {
    issuer_with_registration(s256, require_iss, false, true).await
}

async fn issuer_with_registration(s256: bool, require_iss: bool, cimd: bool, dcr: bool) -> Peer {
    peer(
        move |origin, request| match (request.method.as_str(), request.path.as_str()) {
            ("GET", "/.well-known/oauth-authorization-server/tenant") => {
                reply("404 Not Found", "", "")
            }
            ("GET", "/.well-known/openid-configuration/tenant") => {
                let mut value = json!({
                    "issuer": format!("{origin}/tenant"),
                    "authorization_endpoint": format!("{origin}/authorize"),
                    "token_endpoint": format!("{origin}/token"),
                    "authorization_response_iss_parameter_supported": require_iss,
                    "token_endpoint_auth_methods_supported": ["none"],
                    "response_types_supported": ["code"]
                });
                if dcr {
                    value["registration_endpoint"] = json!(format!("{origin}/register"));
                }
                if cimd {
                    value["client_id_metadata_document_supported"] = json!(true);
                }
                if s256 {
                    value["code_challenge_methods_supported"] = json!(["S256"]);
                }
                json_reply("200 OK", &value)
            }
            ("POST", "/register") if dcr => {
                let body: Value = serde_json::from_str(&request.body).unwrap();
                assert_eq!(body["token_endpoint_auth_method"], "none");
                assert_eq!(body["application_type"], "native");
                json_reply(
                    "201 Created",
                    &json!({
                        "client_id": "dcr-only", "redirect_uris": body["redirect_uris"],
                        "token_endpoint_auth_method": "none"
                    }),
                )
            }
            ("POST", "/token") => {
                let body = fields(&request.body);
                if body["grant_type"] == "authorization_code" {
                    json_reply(
                        "200 OK",
                        &json!({
                            "access_token": "access-first", "refresh_token": "refresh-first",
                            "token_type": "Bearer", "expires_in": 15, "scope": "files:read"
                        }),
                    )
                } else {
                    assert_eq!(body["grant_type"], "refresh_token");
                    assert_eq!(body["refresh_token"], "refresh-first");
                    json_reply(
                        "200 OK",
                        &json!({
                            "access_token": "access-next", "refresh_token": "refresh-next",
                            "token_type": "Bearer", "expires_in": 120, "scope": "files:read"
                        }),
                    )
                }
            }
            _ => panic!("unexpected synthetic issuer request"),
        },
    )
    .await
}

async fn resource(issuer: &str, wrong_resource: bool, directed: bool) -> Peer {
    let issuer = issuer.to_owned();
    peer(move |origin, request| match (request.method.as_str(), request.path.as_str()) {
        ("POST", "/mcp") => {
            let body: Value = serde_json::from_str(&request.body).unwrap();
            assert_eq!(body["method"], "initialize");
            let header = if directed {
                format!("WWW-Authenticate: Basic realm=\"ignore, here\"\r\nWWW-Authenticate: Bearer resource_metadata=\"{origin}/protected\", scope=\"files:read\"\r\n")
            } else {
                "WWW-Authenticate: Bearer scope=\"files:read\"\r\n".into()
            };
            reply("401 Unauthorized", &header, "")
        }
        ("GET", "/protected") | ("GET", "/.well-known/oauth-protected-resource/mcp") => {
            json_reply("200 OK", &json!({
                "resource": if wrong_resource { origin.to_owned() } else { format!("{origin}/mcp") },
                "authorization_servers": [issuer],
                "scopes_supported": ["do-not-ask"],
                "bearer_methods_supported": ["header"],
            }))
        }
        _ => panic!("unexpected synthetic resource request"),
    }).await
}

fn binding(resource: &Peer, config: OAuthConfig) -> OAuthBinding {
    OAuthBinding {
        server_id: "fixture".into(),
        resource: format!("{}/mcp", resource.url),
        config,
    }
}

async fn browser_callback(redirect: &Url, state: &str, issuer: Option<&str>) -> bool {
    let mut query = url::form_urlencoded::Serializer::new(String::new());
    query
        .append_pair("code", "fixture-code")
        .append_pair("state", state);
    if let Some(issuer) = issuer {
        query.append_pair("iss", issuer);
    }
    let query = query.finish();
    let addr = format!("127.0.0.1:{}", redirect.port().unwrap());
    let mut socket = TcpStream::connect(&addr).await.unwrap();
    socket
        .write_all(
            format!(
                "GET {}?{query} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n",
                redirect.path()
            )
            .as_bytes(),
        )
        .await
        .unwrap();
    let mut response = String::new();
    socket.read_to_string(&mut response).await.unwrap();
    assert!(response.contains("Cache-Control: no-store"));
    assert!(!response.contains("fixture-code"));
    response.starts_with("HTTP/1.1 200")
}

#[tokio::test]
async fn oauth_dcr_discovery_actual_callback_pkce_resource_and_refresh_are_bound() {
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    let idp = issuer(true, true).await;
    let issuer = format!("{}/tenant", idp.url);
    let resource = resource(&issuer, false, true).await;
    let binding = binding(&resource, OAuthConfig::default());
    let client = fake_client();
    let attempt = client
        .begin_login(binding.clone(), &TurnCancellation::new())
        .await
        .unwrap();
    let url = Url::parse(attempt.authorization_url()).unwrap();
    let query = fields(url.query().unwrap());
    assert_eq!(url.path(), "/authorize");
    assert_eq!(query["resource"], binding.resource());
    assert_eq!(query["scope"], "files:read");
    assert_eq!(query["client_id"], "dcr-only");
    assert_eq!(query["code_challenge_method"], "S256");
    let redirect = Url::parse(&query["redirect_uri"]).unwrap();
    assert_eq!(redirect.host_str(), Some("127.0.0.1"));
    let completion = tokio::spawn(async move { attempt.complete(&TurnCancellation::new()).await });
    assert!(!browser_callback(&redirect, "wrong-state", Some(&issuer)).await);
    assert!(!browser_callback(&redirect, &query["state"], Some("https://wrong.invalid")).await);
    assert!(!browser_callback(&redirect, &query["state"], None).await);
    assert!(browser_callback(&redirect, &query["state"], Some(&issuer)).await);
    let grant = completion.await.unwrap().unwrap();
    assert_eq!(grant.binding(), &binding);
    assert_eq!(grant.issuer(), issuer);
    assert_eq!(grant.access_token(), "access-first");
    assert_eq!(grant.refresh_token(), Some("refresh-first"));
    assert!(!format!("{grant:?}").contains("access-first"));
    assert!(
        TcpStream::connect(("127.0.0.1", redirect.port().unwrap()))
            .await
            .is_err()
    );

    let refreshed = client
        .refresh(&grant, &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(refreshed.access_token(), "access-next");
    assert_eq!(refreshed.refresh_token(), Some("refresh-next"));
    let recorded = idp.requests.lock().unwrap();
    let exchanges: Vec<_> = recorded
        .iter()
        .filter(|request| request.path == "/token")
        .collect();
    assert_eq!(exchanges.len(), 2);
    let token_request = fields(&exchanges[0].body);
    assert_eq!(token_request["redirect_uri"], query["redirect_uri"]);
    assert_eq!(token_request["resource"], query["resource"]);
    assert_eq!(token_request["code"], "fixture-code");
    let expected = URL_SAFE_NO_PAD.encode(
        ring::digest::digest(
            &ring::digest::SHA256,
            token_request["code_verifier"].as_bytes(),
        )
        .as_ref(),
    );
    assert_eq!(expected, query["code_challenge"]);
    assert_eq!(fields(&exchanges[1].body)["resource"], query["resource"]);
    assert_eq!(
        recorded
            .iter()
            .filter(|request| request.path == "/register")
            .count(),
        1
    );
}

#[test]
fn repository_cimd_matches_native_callback_and_default_build() {
    let document: Value = serde_json::from_str(include_str!(
        "../../../assets/mcp-oauth/client-metadata.json"
    ))
    .unwrap();
    let url = document["client_id"].as_str().unwrap();
    assert!(
        include_str!("../../../.cargo/config.toml")
            .lines()
            .any(|line| line == format!("CLEW_MCP_CIMD_URL = {url:?}"))
    );
    assert_eq!(
        document["redirect_uris"],
        json!([format!(
            "http://127.0.0.1{}",
            callback::CLIENT_METADATA_CALLBACK_PATH
        )])
    );
}

const PUBLISHED_FIXTURE: &str = "https://clew.example.test/mcp/client-metadata.json";

#[tokio::test]
async fn oauth_cimd_uses_exact_document_id_and_validated_issuer_without_registration() {
    let idp = issuer_with_registration(true, true, true, true).await;
    let expected_issuer = format!("{}/tenant", idp.url);
    let resource = resource(&expected_issuer, false, true).await;
    let mut client = fake_client();
    client.client_metadata_url = Some(PUBLISHED_FIXTURE);
    let attempt = client
        .begin_login(
            binding(&resource, OAuthConfig::default()),
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    let url = Url::parse(attempt.authorization_url()).unwrap();
    let query = fields(url.query().unwrap());
    assert_eq!(query["client_id"], PUBLISHED_FIXTURE);

    let mut redirect = Url::parse(&query["redirect_uri"]).unwrap();
    let template: Value = serde_json::from_str(include_str!(
        "../../../assets/mcp-oauth/client-metadata.json"
    ))
    .unwrap();
    checked_client_metadata_url(template["client_id"].as_str().unwrap()).unwrap();
    assert_eq!(template["token_endpoint_auth_method"], "none");
    assert_eq!(
        template["grant_types"],
        json!(["authorization_code", "refresh_token"])
    );
    assert_eq!(redirect.host_str(), Some("127.0.0.1"));
    let original_redirect = redirect.clone();
    assert!(redirect.port().is_some());
    redirect.set_port(None).unwrap();
    assert_eq!(template["redirect_uris"], json!([redirect.as_str()]));

    let complete = tokio::spawn(async move { attempt.complete(&TurnCancellation::new()).await });
    assert!(!browser_callback(&original_redirect, &query["state"], None).await);
    assert!(browser_callback(&original_redirect, &query["state"], Some(&expected_issuer)).await);
    let grant = complete.await.unwrap().unwrap();
    assert_eq!(grant.client_id(), PUBLISHED_FIXTURE);
    assert_eq!(grant.issuer(), expected_issuer);
    let refreshed = client
        .refresh(&grant, &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(refreshed.refresh_token(), Some("refresh-next"));

    let recorded = idp.requests.lock().unwrap();
    assert!(recorded.iter().all(|req| req.path != "/register"));
    let token_calls: Vec<_> = recorded.iter().filter(|req| req.path == "/token").collect();
    assert_eq!(token_calls.len(), 2);
    assert!(token_calls.iter().all(|req| {
        let params = fields(&req.body);
        params["client_id"] == PUBLISHED_FIXTURE && !params.contains_key("client_secret")
    }));
}

#[tokio::test]
async fn oauth_automatic_registration_falls_back_when_cimd_is_unavailable() {
    for (advertised, issuer_check, published) in [
        (true, true, None),
        (false, true, Some(PUBLISHED_FIXTURE)),
        (true, false, Some(PUBLISHED_FIXTURE)),
    ] {
        let idp = issuer_with_registration(true, issuer_check, advertised, true).await;
        let resource = resource(&format!("{}/tenant", idp.url), false, false).await;
        let mut client = fake_client();
        client.client_metadata_url = published;
        let attempt = client
            .begin_login(
                binding(&resource, OAuthConfig::default()),
                &TurnCancellation::new(),
            )
            .await
            .unwrap();
        let url = Url::parse(attempt.authorization_url()).unwrap();
        let query = fields(url.query().unwrap());
        assert_eq!(query["client_id"], "dcr-only");
        assert_ne!(
            Url::parse(&query["redirect_uri"]).unwrap().path(),
            callback::CLIENT_METADATA_CALLBACK_PATH
        );
        assert_eq!(
            idp.requests
                .lock()
                .unwrap()
                .iter()
                .filter(|r| r.path == "/register")
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn oauth_requires_configured_client_when_no_automatic_registration_is_available() {
    let idp = issuer_with_registration(true, true, true, false).await;
    let expected_issuer = format!("{}/tenant", idp.url);
    let resource = resource(&expected_issuer, false, false).await;
    let client = fake_client();
    assert!(matches!(
        client
            .begin_login(
                binding(&resource, OAuthConfig::default()),
                &TurnCancellation::new()
            )
            .await,
        Err(OAuthError::ClientRegistrationUnsupported)
    ));

    let mut client = client;
    client.client_metadata_url = Some(PUBLISHED_FIXTURE);
    let attempt = client
        .begin_login(
            binding(
                &resource,
                OAuthConfig {
                    issuer: Some(expected_issuer),
                    client_id: Some("server-preregistered".into()),
                },
            ),
            &TurnCancellation::new(),
        )
        .await
        .unwrap();
    let url = Url::parse(attempt.authorization_url()).unwrap();
    let query = fields(url.query().unwrap());
    assert_eq!(query["client_id"], "server-preregistered");
    assert_ne!(
        Url::parse(&query["redirect_uri"]).unwrap().path(),
        callback::CLIENT_METADATA_CALLBACK_PATH
    );
    assert!(
        idp.requests
            .lock()
            .unwrap()
            .iter()
            .all(|req| req.method == "GET")
    );
}

#[test]
fn oauth_cimd_release_url_must_be_exact_https_document() {
    assert_eq!(
        checked_client_metadata_url(PUBLISHED_FIXTURE),
        Ok(PUBLISHED_FIXTURE)
    );
    // Owner HTTPS document URLs share host DNS/TLS regardless of address scope.
    assert_eq!(
        checked_client_metadata_url("https://127.0.0.1/client.json"),
        Ok("https://127.0.0.1/client.json")
    );
    for value in [
        "https://clew.example.test",
        "https://clew.example.test/",
        "http://clew.example.test/client.json",
        "https://clew.example.test/a/../client.json",
        "https://clew.example.test/client.json?x=1",
        "https://clew.example.test/client.json#fragment",
    ] {
        assert_eq!(
            checked_client_metadata_url(value),
            Err(OAuthError::InvalidConfiguration)
        );
    }
}

#[tokio::test]
async fn oauth_preregistered_callback_cancel_skips_dcr_and_closes_actual_listener() {
    let idp = issuer(true, false).await;
    let issuer = format!("{}/tenant", idp.url);
    let resource = resource(&issuer, false, false).await;
    let binding = binding(
        &resource,
        OAuthConfig {
            issuer: Some(issuer),
            client_id: Some("pre-registered".into()),
        },
    );
    let attempt = fake_client()
        .begin_login(binding, &TurnCancellation::new())
        .await
        .unwrap();
    let url = Url::parse(attempt.authorization_url()).unwrap();
    let query = fields(url.query().unwrap());
    assert_eq!(query["client_id"], "pre-registered");
    let redirect = Url::parse(&query["redirect_uri"]).unwrap();
    let cancel = TurnCancellation::new();
    cancel.cancel();
    assert!(matches!(
        attempt.complete(&cancel).await,
        Err(OAuthError::Cancelled)
    ));
    assert!(
        TcpStream::connect(("127.0.0.1", redirect.port().unwrap()))
            .await
            .is_err()
    );
    assert_eq!(
        idp.requests
            .lock()
            .unwrap()
            .iter()
            .filter(|request| request.method == "POST")
            .count(),
        0
    );
    assert!(
        resource
            .requests
            .lock()
            .unwrap()
            .iter()
            .any(|request| request.path == "/.well-known/oauth-protected-resource/mcp")
    );
}

#[tokio::test]
async fn oauth_rejects_wrong_prm_binding_and_missing_pkce_before_browser_or_registration() {
    let idp = issuer(false, true).await;
    let issuer = format!("{}/tenant", idp.url);
    let unrelated = resource(&issuer, true, true).await;
    let client = fake_client();
    assert!(matches!(
        client
            .begin_login(
                binding(&unrelated, OAuthConfig::default()),
                &TurnCancellation::new()
            )
            .await,
        Err(OAuthError::InvalidResource)
    ));
    assert!(idp.requests.lock().unwrap().is_empty());
    let protected = resource(&issuer, false, true).await;
    assert!(matches!(
        client
            .begin_login(
                binding(&protected, OAuthConfig::default()),
                &TurnCancellation::new()
            )
            .await,
        Err(OAuthError::PkceUnsupported)
    ));
    assert!(
        idp.requests
            .lock()
            .unwrap()
            .iter()
            .all(|request| request.method == "GET")
    );
}

#[tokio::test]
async fn saved_anonymous_check_classifies_actual_bearer_only_without_login_or_tools() {
    use crate::mcp::{McpProbeStatus, McpSession, McpTransport};
    let peer = peer(|_, request| {
        assert_eq!(request.method, "POST");
        let rpc: Value = serde_json::from_str(&request.body).unwrap();
        assert_eq!(rpc["method"], "initialize");
        match request.path.as_str() {
            "/bearer" => reply("401 Unauthorized", "WWW-Authenticate: Bearer resource_metadata=\"https://fixture.example/metadata\"\r\n", ""),
            "/basic" => reply("401 Unauthorized", "WWW-Authenticate: Basic realm=\"ignore\"\r\n", ""),
            _ => reply("401 Unauthorized", "", ""),
        }
    }).await;
    for (path, status) in [
        ("/bearer", McpProbeStatus::NeedsAuthorization),
        ("/basic", McpProbeStatus::Unavailable),
        ("/absent", McpProbeStatus::Unavailable),
    ] {
        let config = McpServerConfig {
            denied_tools: None,
            plugin_headers: None,
            trust_read_only_hints: false,
            invalid_config: None,
            owner: crate::mcp::McpOwner::Manual,
            enabled: false,
            transport: McpTransport::StreamableHttp,
            url: format!("{}{}", peer.url, path),
            description: None,
            enabled_tools: vec![],
            allow_resources: false,
        };
        let result =
            McpSession::probe_saved("fixture", &config, None, &TurnCancellation::new()).await;
        assert_eq!(result.status, status);
    }
    assert_eq!(peer.requests.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn refresh_uses_saved_endpoint_even_when_resource_discovery_is_offline_and_keeps_rotation_scope()
 {
    let token = peer(|_, request| {
        assert_eq!(request.path, "/token");
        assert_eq!(request.method, "POST");
        json_reply("200 OK", &json!({"access_token":"new-access", "refresh_token":"rotated-refresh", "token_type":"Bearer", "scope":"canonical:read extra:read"}))
    }).await;
    let grant = OAuthGrant {
        binding: OAuthBinding::new(
            "offline",
            &Url::parse("https://offline.example.test/mcp").unwrap(),
            &OAuthConfig::default(),
        )
        .unwrap(),
        issuer: "https://issuer.example.test".into(),
        client_id: "client".into(),
        token_endpoint: format!("{}/token", token.url),
        access: "old".into(),
        refresh: Some("old-refresh".into()),
        expires_at: Some(0),
        scopes: vec!["read".into()],
    };
    let rotated = fake_client()
        .refresh(&grant, &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(rotated.refresh_token(), Some("rotated-refresh"));
    assert_eq!(rotated.scopes, vec!["canonical:read", "extra:read"]);
    assert_eq!(token.requests.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn discovery_defaults_scope_and_accepts_json_suffix_cross_origin_and_path_fallback() {
    let auth = peer(|origin, request| match request.path.as_str() {
        "/.well-known/oauth-authorization-server" => json_reply("500 Server Error", &json!({})),
        "/.well-known/openid-configuration" => reply("200 OK", "Content-Type: application/oauth+json; charset=utf-8\r\n", &json!({
            "issuer": origin, "authorization_endpoint":"https://login.example.test/authorize",
            "token_endpoint":"https://tokens.example.test/token", "code_challenge_methods_supported":["S256"]
        }).to_string()),
        _ => panic!("unexpected request"),
    }).await;
    let issuer = auth.url.clone();
    let resource = peer(move |origin, request| match request.path.as_str() {
        "/mcp" => reply("401 Unauthorized", "WWW-Authenticate: Basic realm=\"example\"\r\nWWW-Authenticate: Bearer realm=\"tools\"\r\n", ""),
        "/.well-known/oauth-protected-resource/mcp" => json_reply("403 Forbidden", &json!({})),
        "/.well-known/oauth-protected-resource" => json_reply("200 OK", &json!({"resource":format!("{origin}/mcp/"),"authorization_servers":[issuer],"scopes_supported":["read","write","admin"]})),
        _ => panic!("unexpected request"),
    }).await;
    let found = discovery::discover(
        &fake_client().http,
        &binding(&resource, OAuthConfig::default()),
        None,
    )
    .await
    .unwrap();
    assert!(found.scopes.is_empty());
    assert_eq!(found.token.as_str(), "https://tokens.example.test/token");
    assert!(!found.require_iss);
}

#[tokio::test]
async fn dynamic_registration_accepts_omitted_echo_fields_for_public_client() {
    let peer = peer(|_, _| {
        json_reply(
            "201 Created",
            &json!({"client_id":"registered-client","future_metadata":"ignored"}),
        )
    })
    .await;
    let meta = discovery::Discovered {
        issuer: "https://issuer.example.test".into(),
        authorize: Url::parse("https://issuer.example.test/authorize").unwrap(),
        token: Url::parse("https://issuer.example.test/token").unwrap(),
        registration: Some(Url::parse(&peer.url).unwrap()),
        client_metadata_document_supported: false,
        require_iss: false,
        scopes: vec![],
    };
    assert_eq!(
        discovery::register(
            &fake_client().http,
            &meta,
            "http://127.0.0.1:12345/callback"
        )
        .await
        .unwrap(),
        "registered-client"
    );
}
