//! Verify the shipping (non-cfg-test) OAuth route policy. No user config,
//! auth browser, credential vault or external service is opened here.
use clew::TurnCancellation;
use clew::mcp::{
    McpConfig,
    oauth::{OAuthBinding, OAuthClient, OAuthError},
};
use serde_json::{Value, json};
use std::time::Duration;
use tokio::{net::TcpListener, time::timeout};

fn saved(resource: &str, oauth: Option<Value>) -> Result<McpConfig, serde_json::Error> {
    let mut server = json!({
        "transport":"streamable_http",
        "url":resource,
        "enabled":true,
        "enabled_tools":["lookup"]
    });
    if let Some(oauth) = oauth {
        server["oauth"] = oauth;
    }
    serde_json::from_value(json!({"servers":{"fixture":server}}))
}

#[test]
fn oauth_settings_public_clients_allow_loopback_http_and_https_without_address_classification() {
    let anonymous = saved("http://127.0.0.1:1234/mcp", None).unwrap();
    anonymous.validate().unwrap();
    assert!(
        OAuthBinding::for_server("fixture", &anonymous.servers["fixture"])
            .unwrap()
            .is_none()
    );
    let resource = "https://mcp.example.test/mcp";
    let publisher = "https://authorization.example.test/tenant";
    let dynamic = saved(resource, Some(json!({}))).unwrap();
    dynamic.validate().unwrap();
    let dynamic_binding = OAuthBinding::for_server("fixture", &dynamic.servers["fixture"])
        .unwrap()
        .unwrap();
    assert_eq!(dynamic_binding.resource(), resource);
    assert_eq!(dynamic_binding.server_id(), "fixture");
    let explicit = saved(
        resource,
        Some(json!({"issuer":publisher,"client_id":"public-fixture"})),
    )
    .unwrap();
    explicit.validate().unwrap();
    let explicit_binding = OAuthBinding::for_server("fixture", &explicit.servers["fixture"])
        .unwrap()
        .unwrap();
    assert_ne!(dynamic_binding, explicit_binding);
    for location in [
        "https://127.0.0.1:1234/mcp",
        "https://[::1]:1234/mcp",
        "https://192.168.10.20/mcp",
        "https://fixture.local/mcp",
        "http://localhost:1234/mcp",
        "http://127.0.0.1:1234/mcp",
        "http://[::1]:1234/mcp",
    ] {
        let config = saved(location, Some(json!({}))).unwrap();
        let binding = OAuthBinding::for_server("fixture", &config.servers["fixture"])
            .unwrap()
            .expect("valid address must produce an OAuth binding");
        assert_eq!(binding.resource(), location);
    }
    for bad in [
        json!({"client_id":"unbound-public-fixture"}),
        json!({"issuer":"http://remote.example.test/tenant","client_id":"public-fixture"}),
    ] {
        let cfg = saved(resource, Some(bad)).unwrap();
        assert!(
            OAuthBinding::for_server("fixture", &cfg.servers["fixture"]).is_err(),
            "invalid public client must not produce an OAuth binding"
        );
    }
    let remote_http = saved("http://remote.example.test/mcp", Some(json!({}))).unwrap();
    assert!(OAuthBinding::for_server("fixture", &remote_http.servers["fixture"]).is_err());
    // Unknown persisted fields are forward-compatible. Public clients still
    // only retain issuer/client_id, never the supplied unrecognized secret.
    let with_unknown = saved(
        resource,
        Some(json!({"issuer":publisher,"client_id":"public-fixture","client_secret":"synthetic-ignored","future_field":true})),
    )
    .unwrap();
    with_unknown.validate().unwrap();
    assert_eq!(
        OAuthBinding::for_server("fixture", &with_unknown.servers["fixture"]).unwrap(),
        Some(explicit_binding)
    );
    assert!(
        !serde_json::to_string(&with_unknown)
            .unwrap()
            .contains("synthetic-ignored")
    );
}

// Restored configuration cannot permit plaintext OAuth outside loopback.
#[tokio::test]
async fn shipping_oauth_client_denies_restored_remote_http() {
    let client = OAuthClient::new().unwrap();
    let binding: OAuthBinding = serde_json::from_value(json!({
        "server_id":"fixture",
        "resource":"http://192.0.2.1/mcp",
        "config": {}
    }))
    .unwrap();
    let cancellation = TurnCancellation::new();
    let result = timeout(
        Duration::from_secs(3),
        client.begin_login(binding, &cancellation),
    )
    .await
    .unwrap();
    assert_eq!(result.err(), Some(OAuthError::PolicyDenied));
}

// The shipping client, not the relaxed cfg(test) client, must discover a
// loopback provider. Nothing opens a browser or exchanges real credentials.
#[tokio::test]
async fn shipping_oauth_client_discovers_loopback_http_provider() {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://localhost:{}", peer.local_addr().unwrap().port());
    let resource = format!("{origin}/mcp");
    let saved_config = saved(
        &resource,
        Some(json!({"issuer":origin,"client_id":"public-fixture"})),
    )
    .unwrap();
    saved_config.validate().unwrap();
    let binding = OAuthBinding::for_server("fixture", &saved_config.servers["fixture"])
        .unwrap()
        .unwrap();
    let client = OAuthClient::new().unwrap();
    let cancellation = TurnCancellation::new();
    let fixture = async {
        for (expected, status, extra, body) in [
            (
                "POST /mcp ",
                "401 Unauthorized",
                format!("WWW-Authenticate: Bearer resource_metadata=\"{origin}/prm\"\r\n"),
                String::new(),
            ),
            (
                "GET /prm ",
                "200 OK",
                String::new(),
                json!({"resource":resource,"authorization_servers":[origin]}).to_string(),
            ),
            (
                "GET /.well-known/oauth-authorization-server ",
                "200 OK",
                String::new(),
                json!({
                    "issuer":origin,
                    "authorization_endpoint":format!("{origin}/authorize"),
                    "token_endpoint":format!("{origin}/token"),
                    "code_challenge_methods_supported":["S256"]
                })
                .to_string(),
            ),
        ] {
            let (socket, _) = peer.accept().await.unwrap();
            let mut stream = BufReader::new(socket);
            let mut line = String::new();
            stream.read_line(&mut line).await.unwrap();
            assert!(line.starts_with(expected), "unexpected request: {line}");
            let mut length = 0;
            loop {
                line.clear();
                assert!(stream.read_line(&mut line).await.unwrap() > 0);
                if line == "\r\n" {
                    break;
                }
                if let Some((name, value)) = line.split_once(':') {
                    if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse::<usize>().unwrap();
                    }
                }
            }
            stream.read_exact(&mut vec![0; length]).await.unwrap();
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{extra}\r\n{body}",
                body.len()
            );
            stream
                .into_inner()
                .write_all(response.as_bytes())
                .await
                .unwrap();
        }
    };
    let (result, ()) = timeout(Duration::from_secs(5), async {
        tokio::join!(client.begin_login(binding, &cancellation), fixture)
    })
    .await
    .unwrap();
    let attempt = result.unwrap();
    let authorize = url::Url::parse(attempt.authorization_url()).unwrap();
    assert_eq!(authorize.scheme(), "http");
    assert_eq!(authorize.host_str(), Some("localhost"));
    assert_eq!(authorize.path(), "/authorize");
    assert!(
        authorize
            .query_pairs()
            .any(|(k, v)| k == "code_challenge_method" && v == "S256")
    );
}

// HTTPS loopback is now a legitimate owner-configured destination, but it
// must still complete real TLS before metadata or authorization can be trusted.
#[tokio::test]
async fn shipping_oauth_client_attempts_host_tls_without_accepting_plaintext() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = OAuthClient::new().unwrap();
    let binding: OAuthBinding = serde_json::from_value(json!({
        "server_id":"fixture",
        "resource":format!("https://{}/mcp", peer.local_addr().unwrap()),
        "config": {}
    }))
    .unwrap();
    let cancellation = TurnCancellation::new();
    let fixture = async {
        let (mut stream, _) = peer.accept().await.unwrap();
        let mut hello = [0; 3];
        stream.read_exact(&mut hello).await.unwrap();
        assert_eq!(hello[0], 0x16, "TLS ClientHello, never plaintext HTTP");
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}")
            .await
            .unwrap();
    };
    let (result, ()) = timeout(Duration::from_secs(4), async {
        tokio::join!(client.begin_login(binding, &cancellation), fixture)
    })
    .await
    .unwrap();
    assert_eq!(result.err(), Some(OAuthError::DiscoveryUnavailable));
}

#[test]
fn legacy_directory_network_diagnostics_remain_decodable() {
    for value in ["network_dns", "network_public_dns"] {
        let error: clew::mcp::McpError = serde_json::from_value(json!(value)).unwrap();
        assert_eq!(serde_json::to_value(error).unwrap(), json!(value));
    }
}
