//! Exercise the shared session boundary with a synthetic grant. Discovery must
//! never ask for an access token, open a browser, or contact a Google service.
#![cfg(any(windows, target_os = "macos"))]
use clew::{
    TurnCancellation,
    mcp::{
        GoogleBinding, McpConfig, McpSession,
        oauth::{OAuthAccess, OAuthAuthContext, OAuthBinding, OAuthError},
    },
    permissions::PermissionSettings,
};
use futures::future::BoxFuture;
use serde_json::json;
use std::sync::Arc;

struct Vault;
impl OAuthAuthContext for Vault {
    fn google_current<'a>(&'a self, binding: &'a GoogleBinding) -> BoxFuture<'a, bool> {
        Box::pin(async move { binding.id == "fixture" })
    }
    fn access<'a>(
        &'a self,
        _: &'a OAuthBinding,
        _: &'a TurnCancellation,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        unreachable!()
    }
    fn current<'a>(
        &'a self,
        _: &'a OAuthBinding,
        _: u64,
    ) -> BoxFuture<'a, Result<bool, OAuthError>> {
        unreachable!()
    }
}

#[tokio::test]
async fn google_discovery_honors_tool_selection_and_scopes_large_arguments() {
    let repo = tempfile::tempdir().unwrap();
    let tools = [
        "search_files",
        "read_file_content",
        "create_file",
        "upload_file",
        "search_threads",
        "get_thread",
        "extract_attachment",
        "create_draft",
        "send_message",
        "reply",
    ];
    let config:McpConfig=serde_json::from_value(json!({"servers":{"clew_google_workspace":{
 "transport":"google_workspace","enabled":true,"owner":"plugin:google-workspace",
 "binding":{"id":"fixture","gmail":true,"drive":true,"can_drive_write":true,"can_gmail_write":true},
 "enabled_tools":tools
 }}})).unwrap();
    let permissions = PermissionSettings::default()
        .resolve(repo.path(), &[])
        .unwrap();
    let session =
        McpSession::new_with_auth(config.clone(), permissions.clone(), Arc::new(Vault)).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let specs = session.specifications();
    assert_eq!(specs.len(), tools.len());
    for spec in specs {
        let tool = session.resolve(spec.name()).unwrap();
        assert!(tools.contains(&tool.tool_name()));
        assert_eq!(tool.transport_name(), "google");
        let check = |args: serde_json::Value| tool.validate_arguments(&args.to_string());
        match tool.tool_name(){
 // Ordinary schema argument envelopes are now 2 MiB. Only the
 // designated Google composition tools may exceed that envelope.
 "create_draft"=>assert!(check(json!({"to":["fixture@example.invalid"],"threadId":"thread","body":"a".repeat(2 * 1024 * 1024)})).is_ok()),
 "search_files"=>assert!(check(json!({"query":"a".repeat(2 * 1024 * 1024)})).is_err()),
 "extract_attachment"=>assert!(check(json!({"messageId":"message","attachmentId":"inline_0_1","section":0,"limit":100})).is_ok()),
 _=>{}
 }
    }
    session.shutdown().await;
    let mut restricted = config;
    restricted
        .servers
        .get_mut("clew_google_workspace")
        .unwrap()
        .enabled_tools = vec!["get_thread".into()];
    let session = McpSession::new_with_auth(restricted, permissions, Arc::new(Vault)).unwrap();
    session.discover(&cancel).await.unwrap();
    assert_eq!(session.specifications().len(), 1);
    session.shutdown().await;
}
