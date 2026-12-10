use super::*;
use crate::history::HistoryEntry;
use crate::subagent_context::{ForkHistory, SubagentOrigin};
use serde_json::json;

struct TemporaryCase(PathBuf);
impl Drop for TemporaryCase {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn fixture() -> (TemporaryCase, RepositoryBinding, PathBuf) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = TemporaryCase(
        std::env::temp_dir().join(format!("subagent-store-{}-{unique}", std::process::id())),
    );
    fs::create_dir(&dir.0).unwrap();
    let repo = dir.0.join("repo");
    fs::create_dir(&repo).unwrap();
    let repository = RepositoryBinding::new(repo).unwrap();
    let path = dir.0.join("child.jsonl");
    (dir, repository, path)
}

#[test]
fn subagent_schema_restores_ancestor_background_without_local_turns() {
    let (_dir, repository, path) = fixture();
    let header = json!({
        "schema_version": 2, "sequence": 1, "thread_id": "child",
        "event": "thread_created", "repository_root": repository.root(),
        "subagent_origin": {
            "parent_thread_id": "parent", "name": "reader", "fork_history": "all",
            "background": [
                {"role":"summary", "content":"earlier context"},
                {"role":"user", "content":"parent question"},
                {"role":"assistant", "content":"parent conclusion"}
            ]
        }
    });
    fs::write(&path, format!("{header}\n")).unwrap();
    let inspection = JsonlThreadStore::inspect(&path).unwrap();
    assert!(inspection.user_messages().is_empty());
    let store = JsonlThreadStore::open(path).unwrap();
    assert!(store.display_history().is_empty());
    let entries = store.restored_history().entries();
    assert_eq!(entries.len(), 3);
    assert!(matches!(&entries[0], HistoryEntry::CompactionSummary(text)
        if text.contains("ancestor background") && text.contains("earlier context")));
    assert!(matches!(&entries[1], HistoryEntry::UserMessage(text)
        if text.contains("ancestor background") && text.contains("parent question")));
    assert_eq!(store.next_call_id(), 1);
}

#[test]
fn subagent_creation_persists_origin_and_interruption_keeps_schema() {
    let (_dir, repository, path) = fixture();
    let origin = SubagentOrigin::from_history(
        "parent",
        "reader",
        ForkHistory::All,
        &[HistoryEntry::UserMessage("parent input".into())],
    )
    .unwrap();
    let mut store =
        JsonlThreadStore::create_subagent(&path, "child", &repository, origin.clone()).unwrap();
    assert_eq!(store.subagent_origin(), Some(&origin));
    let initial = store.restored_history().entries().to_vec();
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
            None,
            ThreadEvent::UserMessage {
                content: "child assignment".into(),
            },
        )
        .unwrap();
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.subagent_origin(), Some(&origin));
    assert_eq!(&store.restored_history().entries()[..1], initial);
    assert!(
        matches!(store.restored_history().entries().last(), Some(HistoryEntry::UserMessage(text)) if text == "child assignment")
    );
    drop(store);
    JsonlThreadStore::open(&path).unwrap();
    for line in fs::read_to_string(&path).unwrap().lines() {
        let value: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(value["schema_version"], 2);
    }
    assert_eq!(
        JsonlThreadStore::inspect(&path).unwrap().user_messages(),
        &["child assignment"]
    );
}

#[test]
fn subagent_checkpoint_replaces_background_without_losing_origin() {
    let (_dir, repository, path) = fixture();
    let origin = SubagentOrigin::from_history(
        "parent",
        "reader",
        ForkHistory::All,
        &[HistoryEntry::UserMessage("old background".into())],
    )
    .unwrap();
    let mut store =
        JsonlThreadStore::create_subagent(&path, "child", &repository, origin.clone()).unwrap();
    store.compact("new summary").unwrap();
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.subagent_origin(), Some(&origin));
    assert_eq!(
        store.restored_history().entries(),
        &[HistoryEntry::CompactionSummary("new summary".into())]
    );
}

#[test]
fn subagent_schema_validation_and_old_root_compatibility() {
    let (_dir, repository, path) = fixture();
    let origin = SubagentOrigin::from_history("parent", "reader", ForkHistory::None, &[]).unwrap();
    drop(JsonlThreadStore::create_subagent(&path, "child", &repository, origin).unwrap());
    let valid = fs::read_to_string(&path).unwrap();
    let original: serde_json::Value = serde_json::from_str(valid.trim()).unwrap();
    let mut invalid_cases = Vec::new();
    let mut value = original.clone();
    value["schema_version"] = json!(1);
    invalid_cases.push(value);
    let mut value = original.clone();
    value.as_object_mut().unwrap().remove("subagent_origin");
    invalid_cases.push(value);
    let mut value = original.clone();
    value["subagent_origin"]["parent_thread_id"] = json!("child");
    invalid_cases.push(value);
    let mut value = original.clone();
    value["subagent_origin"]["name"] = json!(" ");
    invalid_cases.push(value);
    let mut value = original.clone();
    value["subagent_origin"]["background"] = json!([{"role":"user","content":"in none"}]);
    invalid_cases.push(value);
    let mut value = original.clone();
    value["subagent_origin"]["fork_history"] = json!("all");
    value["subagent_origin"]["background"] = json!([{"role":"user","content":" "}]);
    invalid_cases.push(value);
    let mut value = original.clone();
    value["subagent_origin"]["background"] = json!([{"role":"function_call","content":"fake"}]);
    invalid_cases.push(value);
    for invalid in invalid_cases {
        fs::write(&path, format!("{invalid}\n")).unwrap();
        assert_eq!(
            JsonlThreadStore::inspect(&path).unwrap_err(),
            ThreadStoreError::InvalidRecord
        );
    }
    let mixed = json!({"schema_version":1,"sequence":2,"thread_id":"child","session_id":"s","turn_id":1,"event":"turn_started"});
    fs::write(&path, format!("{original}\n{mixed}\n")).unwrap();
    assert_eq!(
        JsonlThreadStore::inspect(&path).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
    let root_path = path.with_file_name("root.jsonl");
    drop(JsonlThreadStore::create(&root_path, "root", &repository).unwrap());
    let root: serde_json::Value =
        serde_json::from_str(fs::read_to_string(&root_path).unwrap().trim()).unwrap();
    assert_eq!(root["schema_version"], 1);
    assert!(root.get("subagent_origin").is_none());
    assert!(
        JsonlThreadStore::open(root_path)
            .unwrap()
            .subagent_origin()
            .is_none()
    );
}

#[test]
fn invalid_subagent_origin_does_not_create_a_file() {
    let (_dir, repository, path) = fixture();
    let origin: SubagentOrigin = serde_json::from_value(
        json!({"parent_thread_id":" ","name":"reader","fork_history":"none","background":[]}),
    )
    .unwrap();
    assert_eq!(
        JsonlThreadStore::create_subagent(&path, "child", &repository, origin).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
    assert!(!path.exists());
}

#[test]
fn collaboration_records_restore_explicit_source_without_becoming_human_display_input() {
    let (_dir, repository, path) = fixture();
    let header = json!({"schema_version":1,"sequence":1,"thread_id":"parent","event":"thread_created","repository_root":repository.root()});
    let started = json!({"schema_version":1,"sequence":2,"thread_id":"parent","session_id":"ps","turn_id":1,"event":"turn_started"});
    let message = json!({"id":"result-1","source":{"thread_id":"child","session_id":"cs","turn_id":3},"kind":"result","content":"found evidence","trigger_ids":["input-1"]});
    let received = json!({"schema_version":1,"sequence":3,"thread_id":"parent","session_id":"ps","turn_id":1,"event":"collaboration_message","message":message});
    let done = json!({"schema_version":1,"sequence":4,"thread_id":"parent","session_id":"ps","turn_id":1,"event":"turn_completed"});
    fs::write(&path, format!("{header}\n{started}\n{received}\n{done}\n")).unwrap();
    let inspection = JsonlThreadStore::inspect(&path).unwrap();
    assert!(inspection.user_messages().is_empty());
    let store = JsonlThreadStore::open(&path).unwrap();
    assert!(store.display_history().iter().any(|e|matches!(e,ThreadDisplayEntry::CollaborationMessage(m) if m.id=="result-1" && m.source.thread_id=="child")));
    assert!(
        matches!(&store.restored_history().entries()[0],HistoryEntry::Collaboration(message) if message.model_content().contains("not a human user") && message.model_content().contains("input-1"))
    );
}

#[test]
fn collaboration_checkpoint_tail_validates_and_manual_compaction_keeps_legacy_format() {
    use crate::collaboration_input::{
        CollaborationKind, CollaborationMessage, CollaborationSource,
    };
    let (_dir, repository, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "child", &repository).unwrap();
    let message = CollaborationMessage {
        id: "pending".into(),
        source: CollaborationSource {
            thread_id: "parent".into(),
            session_id: "ps".into(),
            turn_id: Some(1),
        },
        kind: CollaborationKind::Trigger,
        content: "original".into(),
        trigger_ids: vec![],
    };
    store
        .compact_with_pending_collaboration("summary".into(), false, vec![message])
        .unwrap();
    drop(store);
    let saved = fs::read_to_string(&path).unwrap();
    for duplicate in [false, true] {
        let mut lines: Vec<serde_json::Value> = saved
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let tail = lines.last_mut().unwrap()["pending_collaboration"]
            .as_array_mut()
            .unwrap();
        if duplicate {
            tail.push(tail[0].clone());
        } else {
            tail[0]["id"] = json!("");
        }
        fs::write(
            &path,
            lines
                .iter()
                .map(|line| format!("{line}\n"))
                .collect::<String>(),
        )
        .unwrap();
        assert!(matches!(
            JsonlThreadStore::open(&path),
            Err(ThreadStoreError::InvalidRecord)
        ));
    }
    fs::write(&path, saved).unwrap();
    let mut reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(reopened.restored_history().entries().len(), 2);
    reopened.compact("manual replacement").unwrap();
    drop(reopened);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        reopened.restored_history().entries(),
        &[HistoryEntry::CompactionSummary("manual replacement".into())]
    );
    let final_record: serde_json::Value =
        serde_json::from_str(fs::read_to_string(&path).unwrap().lines().last().unwrap()).unwrap();
    assert_eq!(final_record["event"], "compaction_checkpoint");
}
