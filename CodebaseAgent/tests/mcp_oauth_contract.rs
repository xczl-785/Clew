//! Verify the shipping (non-cfg-test) OAuth route policy. No user config,
//! auth browser, credential vault or external service is opened here.
use codebase_agent::TurnCancellation;
use codebase_agent::mcp::{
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
fn oauth_settings_public_client_only_and_no_private_resource_fallback() {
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
        "http://127.0.0.1:1234/mcp",
        "https://127.0.0.1:1234/mcp",
        "https://[::1]:1234/mcp",
        "https://192.168.10.20/mcp",
        "https://fixture.local/mcp",
    ] {
        assert!(saved(location, Some(json!({}))).map_or(true, |cfg| cfg.validate().is_err()));
    }
    for bad in [
        json!({"client_id":"unbound-public-fixture"}),
        json!({"issuer":publisher,"client_id":"public-fixture","client_secret":"fake-must-be-refused"}),
        json!({"issuer":"https://127.0.0.1/tenant","client_id":"public-fixture"}),
    ] {
        assert!(saved(resource, Some(bad)).map_or(true, |cfg| cfg.validate().is_err()));
    }
}

// Defense in depth: a persisted private grant or stale state is deserialized
// as data, not a capability to dial a new authority. Even without re-entering
// the saved-config constructor, the real OAuth client must not use loopback.
#[tokio::test]
async fn shipping_oauth_client_denies_restored_loopback_authority_before_socket() {
    let peer = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = OAuthClient::new().unwrap();
    for scheme in ["http", "https"] {
        let binding: OAuthBinding = match serde_json::from_value(json!({
            "server_id":"fixture",
            "resource":format!("{scheme}://{}/mcp", peer.local_addr().unwrap()),
            "config": {}
        })) {
            Ok(binding) => binding,
            // A future deserializer that performs the same validation even
            // earlier is equally fail-closed.
            Err(_) => continue,
        };
        let cancellation = TurnCancellation::new();
        let result = timeout(
            Duration::from_secs(3),
            client.begin_login(binding, &cancellation),
        )
        .await
        .expect("private locations must be rejected before the connection deadline");
        assert_eq!(result.err(), Some(OAuthError::PolicyDenied));
    }
    assert!(
        timeout(Duration::from_millis(150), peer.accept())
            .await
            .is_err(),
        "the production OAuth client dialed a private resource"
    );
}
