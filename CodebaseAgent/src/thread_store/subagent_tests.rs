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
        .append("session", 1, None, ThreadEvent::TurnStarted)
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
