use std::fs;
use std::io::Write;
use std::path::PathBuf;

use clew::{JsonlThreadStore, RepositoryBinding, ThreadDisplayEntry, ThreadStoreError};
use serde_json::{Value, json};

struct Case {
    _root: tempfile::TempDir,
    log: PathBuf,
}

impl Case {
    fn new(events: Vec<Value>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let repository = root.path().join("repository");
        fs::create_dir_all(&repository).unwrap();
        let log = root.path().join("thread.jsonl");
        let binding = RepositoryBinding::new(repository).unwrap();
        drop(JsonlThreadStore::create(&log, "steer-thread", &binding).unwrap());
        let mut file = fs::OpenOptions::new().append(true).open(&log).unwrap();
        for (index, event) in events.into_iter().enumerate() {
            let mut record = json!({
                "schema_version": 1, "sequence": index + 2, "thread_id": "steer-thread",
                "session_id": "old-session", "turn_id": 1
            });
            record
                .as_object_mut()
                .unwrap()
                .extend(event.as_object().unwrap().clone());
            serde_json::to_writer(&mut file, &record).unwrap();
            file.write_all(b"\n").unwrap();
        }
        Self { _root: root, log }
    }
}

#[test]
fn interrupted_turn_retains_committed_messages_but_not_legacy_candidates() {
    let case = Case::new(vec![
        json!({"event":"turn_started"}),
        json!({"event":"user_message","content":"initial"}),
        json!({"event":"assistant_message_committed","content":"first answer"}),
        json!({"event":"user_message_submitted","input_id":"input-2","content":"follow up"}),
        json!({"event":"assistant_message","content":"uncommitted legacy candidate"}),
    ]);
    let inspected = JsonlThreadStore::inspect(&case.log).unwrap();
    assert_eq!(inspected.user_messages(), &["initial", "follow up"]);
    assert_eq!(inspected.history_len(), 3);
    let restored = JsonlThreadStore::open(&case.log).unwrap();
    assert_eq!(restored.history_len(), 3);
    assert!(
        restored
            .display_history()
            .contains(&ThreadDisplayEntry::AssistantMessage {
                content: "first answer".into(),
                delivered: true,
            })
    );
    assert!(
        restored
            .display_history()
            .contains(&ThreadDisplayEntry::AssistantMessage {
                content: "uncommitted legacy candidate".into(),
                delivered: false,
            })
    );
    drop(restored);
    let restored = JsonlThreadStore::open(&case.log).unwrap();
    assert!(restored.recovery_events().is_empty());
    assert!(
        fs::read_to_string(&case.log)
            .unwrap()
            .contains("\"input_id\":\"input-2\"")
    );
}

#[test]
fn committed_answer_survives_failed_and_cancelled_turns() {
    for terminal in [
        json!({"event":"turn_failed","kind":"model"}),
        json!({"event":"turn_cancelled"}),
    ] {
        let case = Case::new(vec![
            json!({"event":"turn_started"}),
            json!({"event":"user_message","content":"initial"}),
            json!({"event":"assistant_message_committed","content":"first answer"}),
            terminal,
        ]);
        let restored = JsonlThreadStore::open(&case.log).unwrap();
        assert_eq!(restored.history_len(), 2);
        assert!(
            restored
                .display_history()
                .contains(&ThreadDisplayEntry::AssistantMessage {
                    content: "first answer".into(),
                    delivered: true,
                })
        );
    }
}

#[test]
fn empty_submission_identity_is_readable_but_cannot_resume_or_edit() {
    let case = Case::new(vec![
        json!({"event":"turn_started"}),
        json!({"event":"user_message_submitted","input_id":"  ","content":"follow up"}),
        json!({"event":"turn_completed"}),
    ]);
    let before = fs::read(&case.log).unwrap();
    let inspected = JsonlThreadStore::inspect(&case.log).unwrap();
    assert_eq!(inspected.user_messages(), &["follow up"]);
    assert!(inspected.recovery_required());
    let snapshot = JsonlThreadStore::read_display_snapshot(&case.log).unwrap();
    assert!(
        snapshot
            .entries
            .contains(&ThreadDisplayEntry::UserMessage("follow up".into()))
    );
    assert!(
        snapshot
            .actions
            .iter()
            .all(|action| action.edit_input.is_none())
    );
    // A malformed known input identity without evidence of journal damage is
    // still an invalid executable history; only the read-only view degrades.
    assert_eq!(
        JsonlThreadStore::open(&case.log).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
    assert_eq!(fs::read(&case.log).unwrap(), before);
}
