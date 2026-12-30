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
fn oauth_settings_public_clients_require_https_not_public_address_classification() {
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
    ] {
        saved(location, Some(json!({})))
            .unwrap()
            .validate()
            .unwrap();
    }
    for bad in [
        json!({"client_id":"unbound-public-fixture"}),
        json!({"issuer":publisher,"client_id":"public-fixture","client_secret":"fake-must-be-refused"}),
        json!({"issuer":"http://127.0.0.1/tenant","client_id":"public-fixture"}),
    ] {
        assert!(saved(resource, Some(bad)).map_or(true, |cfg| cfg.validate().is_err()));
    }
}

// Restored configuration still cannot turn OAuth into plaintext access.
#[tokio::test]
async fn shipping_oauth_client_denies_restored_http_before_socket() {
    let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = OAuthClient::new().unwrap();
    let binding: OAuthBinding = serde_json::from_value(json!({
        "server_id":"fixture",
        "resource":format!("http://{}/mcp", peer.local_addr().unwrap()),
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
    assert!(
        timeout(Duration::from_millis(150), peer.accept())
            .await
            .is_err()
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
