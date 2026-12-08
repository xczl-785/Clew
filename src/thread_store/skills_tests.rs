use super::*;
use crate::history::{CallId, FunctionCallOutput, HistoryEntry};
use crate::skills::{SkillContext, SkillUsageManifest, SkillUse};
use crate::subagent_context::{ForkHistory, SubagentOrigin};

fn usage() -> SkillUse {
    SkillUse {
        id: "/skills/method/SKILL.md".into(),
        name: "method".into(),
        source: "user".into(),
    }
}
fn fixture() -> (PathBuf, RepositoryBinding, PathBuf) {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "skills-store-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    fs::create_dir_all(dir.join("repo")).unwrap();
    let binding = RepositoryBinding::new(dir.join("repo")).unwrap();
    let path = dir.join("thread.jsonl");
    (dir, binding, path)
}
#[test]
fn explicit_context_and_tool_receipt_survive_recovery_and_checkpoint() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "skills", &binding).unwrap();
    store
        .ensure_skills_discovery_directory(binding.root())
        .unwrap();
    store
        .append(
            "s",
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
            "s",
            1,
            None,
            ThreadEvent::SkillContexts {
                contexts: vec![SkillContext {
                    usage: usage(),
                    content: "old body v1".into(),
                }],
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::FunctionCallBatch {
                calls: vec![PersistedCall {
                    call_id: 9,
                    provider_call_id: "wire".into(),
                    tool_name: "read_skill".into(),
                    arguments: "{}".into(),
                }],
                assistant_state: Default::default(),
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::SkillFunctionCallOutput {
                call_id: 9,
                content: "new body v2".into(),
                usage: usage(),
                approval: None,
            },
        )
        .unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    drop(store);
    let mut store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        store.restored_history().skill_usage_manifest().items.len(),
        1
    );
    assert!(
        store.restored_history().entries().iter().any(
            |e| matches!(e,HistoryEntry::FunctionCallOutput(o) if o.skill_use()==Some(&usage()))
        )
    );
    assert_eq!(store.skills_discovery_directory(), Some(binding.root()));
    store.compact("summary without body").unwrap();
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        store.restored_history().skill_usage_manifest().items.len(),
        1
    );
    assert_eq!(store.restored_history().entries().len(), 2);
    assert!(!format!("{:?}", store.restored_history().entries()).contains("body v"));
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn failed_checkpoint_does_not_replace_memory_and_legacy_logs_have_no_usage() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "skills", &binding).unwrap();
    assert!(store.restored_history().skill_usage_manifest().is_empty());
    let before = store.restored_history().entries().to_vec();
    let mut manifest = SkillUsageManifest::default();
    manifest.record(usage());
    store.fail_after_successful_appends(0);
    assert!(
        store
            .compact_with_skills("summary".into(), false, Vec::new(), manifest)
            .is_err()
    );
    assert_eq!(store.restored_history().entries(), before);
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn fork_inherits_successful_skill_output_and_compacted_clues_without_child_reads() {
    let output = FunctionCallOutput::success(CallId::new(1), "method body").with_skill_use(usage());
    let failed = FunctionCallOutput::failure(CallId::new(2), "failure").with_skill_use(usage());
    assert!(failed.skill_use().is_none());
    let parent = vec![
        HistoryEntry::FunctionCallOutput(output),
        HistoryEntry::FunctionCallOutput(failed),
    ];
    let all = SubagentOrigin::from_history("ancestor", "child", ForkHistory::All, &parent)
        .unwrap()
        .initial_history();
    assert!(
        all.entries()
            .iter()
            .all(|e| !matches!(e, HistoryEntry::FunctionCallOutput(_)))
    );
    assert!(format!("{:?}", all.entries()).contains("method body"));
    let manifest = all.skill_usage_manifest();
    assert_eq!(manifest.items.len(), 1);
    assert_eq!(
        manifest.items[0].inherited_from.as_deref(),
        Some("ancestor")
    );
    let compacted = vec![
        HistoryEntry::CompactionSummary("summary".into()),
        HistoryEntry::SkillUsageManifest(manifest),
    ];
    let inherited =
        SubagentOrigin::from_history("child", "grandchild", ForkHistory::All, &compacted)
            .unwrap()
            .initial_history();
    assert_eq!(
        inherited.skill_usage_manifest().items[0]
            .inherited_from
            .as_deref(),
        Some("ancestor")
    );
    assert!(!format!("{:?}", inherited.entries()).contains("method body"));
    assert!(
        SubagentOrigin::from_history("ancestor", "none", ForkHistory::None, &parent)
            .unwrap()
            .initial_history()
            .entries()
            .is_empty()
    );
}

#[test]
fn skill_checkpoint_commits_pending_collaboration_in_same_record() {
    use crate::collaboration_input::{
        CollaborationKind, CollaborationMessage, CollaborationSource,
    };
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "skills", &binding).unwrap();
    let mut manifest = SkillUsageManifest::default();
    manifest.record(usage());
    let pending = CollaborationMessage {
        id: "pending".into(),
        source: CollaborationSource {
            thread_id: "other".into(),
            session_id: "s".into(),
            turn_id: Some(1),
        },
        kind: CollaborationKind::Message,
        content: "pending delivery".into(),
        trigger_ids: Vec::new(),
    };
    store
        .compact_with_skills(
            "summary".into(),
            false,
            vec![pending.clone()],
            manifest.clone(),
        )
        .unwrap();
    let before = store.restored_history().entries().to_vec();
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(reopened.restored_history().entries(), before);
    let bytes = fs::read(&path).unwrap();
    let (records, _) = parse_records(&bytes).unwrap();
    assert_eq!(records.len(), 2);
    assert!(
        matches!(&records[1].event,ThreadEvent::SkillsCompactionCheckpoint {pending_collaboration,skill_usage,..} if pending_collaboration==&vec![pending] && skill_usage==&manifest)
    );
    drop(reopened);
    fs::remove_dir_all(dir).unwrap();
}
#[test]
fn new_events_reject_in_legacy_event_decoder_instead_of_losing_metadata() {
    #[derive(serde::Deserialize)]
    #[serde(tag = "event", rename_all = "snake_case")]
    enum Legacy {
        FunctionCallOutput {
            #[serde(rename = "call_id")]
            _id: u64,
            #[serde(rename = "content")]
            _content: String,
            #[serde(rename = "is_error")]
            _error: bool,
        },
    }
    let old = serde_json::json!({"event":"function_call_output","call_id":1,"content":"old","is_error":false});
    assert!(serde_json::from_value::<Legacy>(old).is_ok());
    let new = serde_json::to_value(ThreadEvent::SkillFunctionCallOutput {
        call_id: 1,
        content: "body".into(),
        usage: usage(),
        approval: None,
    })
    .unwrap();
    assert!(serde_json::from_value::<Legacy>(new).is_err());
}
