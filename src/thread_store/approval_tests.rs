use super::*;
use crate::approvals::{ApprovalError, ApprovalMode, ApprovalSource, Decision, Receipt};
use crate::history::HistoryEntry;

fn fixture() -> (PathBuf, RepositoryBinding, PathBuf) {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let dir = std::env::temp_dir().join(format!(
        "approval-store-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(dir.join("repo")).unwrap();
    let binding = RepositoryBinding::new(dir.join("repo")).unwrap();
    let path = dir.join("thread.jsonl");
    (dir, binding, path)
}

fn begin(store: &mut JsonlThreadStore) {
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    store
        .append(
            "session",
            1,
            Some(1),
            ThreadEvent::FunctionCallBatch {
                calls: vec![PersistedCall {
                    call_id: 9,
                    provider_call_id: "wire".into(),
                    tool_name: "read_file".into(),
                    arguments: "{}".into(),
                }],
                assistant_state: Default::default(),
            },
        )
        .unwrap();
}

#[test]
fn approval_receipt_survives_history_and_display_recovery_without_granting_authority() {
    let (dir, binding, path) = fixture();
    let receipt = Receipt::from_error(ApprovalMode::Ask, 12, ApprovalError::Stale);
    let mut store = JsonlThreadStore::create(&path, "approval", &binding).unwrap();
    begin(&mut store);
    store
        .append(
            "session",
            1,
            Some(1),
            ThreadEvent::FunctionCallOutput {
                call_id: 9,
                content: r#"{"error":{"code":"ApprovalStale"}}"#.into(),
                is_error: true,
                failed_execution: None,
                approval: Some(receipt.clone()),
            },
        )
        .unwrap();
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    let output = store
        .restored_history()
        .entries()
        .iter()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .unwrap();
    assert_eq!(output.approval(), Some(&receipt));
    assert!(output.is_error());
    assert_eq!(output.content(), r#"{"error":{"code":"ApprovalStale"}}"#);
    assert!(store.display_history().iter().any(|entry| matches!(entry, ThreadDisplayEntry::ToolCall(call) if call.approval.as_ref() == Some(&receipt))));
    assert!(receipt.decision.is_none());
    assert!(!receipt.start_admitted);
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn successful_skill_output_preserves_both_independent_receipts() {
    let (dir, binding, path) = fixture();
    let mut receipt = Receipt::new(ApprovalMode::Auto, 3, Decision::Approved);
    receipt.start_admitted = true;
    receipt.source = ApprovalSource::Automatic;
    let usage = crate::skills::SkillUse {
        id: "/skills/check/SKILL.md".into(),
        name: "check".into(),
        source: "user".into(),
    };
    let mut store = JsonlThreadStore::create(&path, "approval-skill", &binding).unwrap();
    begin(&mut store);
    store
        .append(
            "session",
            1,
            Some(1),
            ThreadEvent::SkillFunctionCallOutput {
                call_id: 9,
                content: "skill body".into(),
                usage: usage.clone(),
                approval: Some(receipt.clone()),
            },
        )
        .unwrap();
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert!(store.restored_history().entries().iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.approval() == Some(&receipt) && output.skill_use() == Some(&usage))));
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn legacy_outputs_decode_without_approval_and_emit_unchanged_json() {
    let old = serde_json::json!({"event":"function_call_output","call_id":1,"content":"old","is_error":false});
    let event: ThreadEvent = serde_json::from_value(old.clone()).unwrap();
    assert!(matches!(
        event,
        ThreadEvent::FunctionCallOutput { approval: None, .. }
    ));
    assert_eq!(serde_json::to_value(event).unwrap(), old);
    let skill = serde_json::json!({"event":"skill_function_call_output","call_id":1,"content":"old","usage":{"id":"/skills/check/SKILL.md","name":"check","source":"user"}});
    let event: ThreadEvent = serde_json::from_value(skill.clone()).unwrap();
    assert!(matches!(
        event,
        ThreadEvent::SkillFunctionCallOutput { approval: None, .. }
    ));
    assert_eq!(serde_json::to_value(event).unwrap(), skill);
}

#[test]
fn invalid_receipt_is_rejected_before_persistence() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "invalid-approval", &binding).unwrap();
    begin(&mut store);
    let mut receipt = Receipt::new(ApprovalMode::Ask, 0, Decision::Denied);
    receipt.start_admitted = true;
    let before = fs::read(&path).unwrap();
    assert_eq!(
        store.append(
            "session",
            1,
            Some(1),
            ThreadEvent::FunctionCallOutput {
                call_id: 9,
                content: "denied".into(),
                is_error: true,
                failed_execution: None,
                approval: Some(receipt)
            }
        ),
        Err(ThreadStoreError::InvalidRecord)
    );
    assert_eq!(fs::read(&path).unwrap(), before);
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}
