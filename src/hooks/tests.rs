use super::*;
use std::fs;
fn fixture() -> (tempfile::TempDir, HookManager) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("home");
    let workspace = dir.path().join("repo");
    fs::create_dir_all(&root).unwrap();
    fs::create_dir_all(workspace.join(".clew")).unwrap();
    (dir, HookManager::new(LocalDataRoot::new(root), workspace))
}
fn write(manager: &HookManager, layer: &str, value: Value) {
    let path = manager
        .sources()
        .into_iter()
        .find(|s| s.layer == layer)
        .unwrap()
        .path;
    fs::write(path, serde_json::to_vec(&value).unwrap()).unwrap();
}
#[cfg(unix)]
#[tokio::test]
async fn empty_configuration_has_no_process_or_notice() {
    let (_dir, manager) = fixture();
    let result = manager
        .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
        .await;
    assert_eq!(result.decision, HookDecision::Continue);
    assert!(manager.drain_notices().is_empty());
}
#[cfg(unix)]
#[tokio::test]
async fn trust_is_content_bound_and_live_revoke_is_immediate() {
    let (_dir, manager) = fixture();
    let config = json!({"hooks":{"PreToolUse":[{"matcher":"^apply_patch$","hooks":[{"command":"echo blocked >&2; exit 2"}]}]}});
    write(&manager, "project", config.clone());
    let cancel = TurnCancellation::new();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Continue
    );
    let source = manager.sources().remove(1);
    manager
        .change(HookAction::Trust {
            layer: "project".into(),
            hash: source.hash.clone(),
        })
        .unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Deny
    );
    manager
        .change(HookAction::Revoke {
            layer: "project".into(),
        })
        .unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Continue
    );
    manager
        .change(HookAction::Trust {
            layer: "project".into(),
            hash: source.hash.clone(),
        })
        .unwrap();
    fs::write(
        &source.path,
        format!("{}\n", serde_json::to_string(&config).unwrap()),
    )
    .unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("apply_patch"),
                json!({}),
                &cancel
            )
            .await
            .decision,
        HookDecision::Continue
    );
    assert_eq!(
        manager
            .change(HookAction::Trust {
                layer: "project".into(),
                hash: source.hash
            })
            .unwrap_err(),
        "version_conflict"
    );
}
#[cfg(unix)]
#[tokio::test]
async fn global_is_trusted_and_nonblocking_errors_do_not_stop() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"Stop":[{"hooks":[{"command":"echo ordinary-error >&2; exit 7"}]}]}}),
    );
    let result = manager
        .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
        .await;
    assert_eq!(result.decision, HookDecision::Continue);
    assert!(!result.diagnostics.is_empty());
    assert!(manager.sources()[0].trusted);
    manager
        .change(HookAction::Enable {
            layer: "global".into(),
            enabled: false,
        })
        .unwrap();
    assert!(
        manager
            .run(HookEvent::Stop, None, json!({}), &TurnCancellation::new())
            .await
            .diagnostics
            .is_empty()
    );
}
#[test]
fn decisions_only_tighten_and_credentials_are_scrubbed() {
    assert_eq!(
        HookOutcome::from_json(&json!({"decision":"allow","bypassSandbox":true})).decision,
        HookDecision::Continue
    );
    assert_eq!(
        HookOutcome::from_json(&json!({"hookSpecificOutput":{"permissionDecision":"ask"}}))
            .decision,
        HookDecision::Ask
    );
    let value = sanitize(
        json!({"api_key":"not-real","other":"Authorization=abc123 password=secret321","nested":{"token":"another-fake"}}),
    );
    assert!(!value.to_string().contains("not-real"));
    assert!(!value.to_string().contains("secret321"));
    assert!(!value.to_string().contains("another-fake"));
}
#[cfg(unix)]
#[tokio::test]
async fn invalid_source_and_matcher_do_not_disable_good_global_hook() {
    let (_dir, manager) = fixture();
    write(
        &manager,
        "global",
        json!({"hooks":{"PreToolUse":[{"matcher":"[","hooks":[{"command":"exit 2"}]},{"matcher":"read_file|apply_patch","hooks":[{"command":"exit 2"}]}]}}),
    );
    fs::write(manager.sources()[1].path.clone(), "{").unwrap();
    assert_eq!(
        manager
            .run(
                HookEvent::PreToolUse,
                Some("read_file"),
                json!({}),
                &TurnCancellation::new()
            )
            .await
            .decision,
        HookDecision::Deny
    );
}
#[test]
fn default_timeout_and_stop_budget_are_real_development_sized() {
    let hook: config::HookCommand =
        serde_json::from_value(json!({"command":"cargo check"})).unwrap();
    assert_eq!(hook.timeout, 600);
    let (_dir, manager) = fixture();
    assert_eq!(manager.stop_limit(), 5);
}

