use super::*;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "thread-read-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("repo")).unwrap();
        Self(root)
    }
    fn store(&self) -> JsonlThreadStore {
        let repository = RepositoryBinding::new(self.0.join("repo")).unwrap();
        JsonlThreadStore::create(self.0.join("thread.jsonl"), "thread", &repository).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn start(store: &mut JsonlThreadStore) {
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
}

#[test]
fn live_read_does_not_take_writer_lock_or_invent_recovery() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    let handle = store.read_handle();
    assert!(handle.same_writer(&handle.clone()));
    assert!(handle.same_writer(&store.read_handle()));
    assert_eq!(handle.snapshot().unwrap().sequence, 1);
    start(&mut store);
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::UserMessage {
                content: "own task".into(),
            },
        )
        .unwrap();
    let before = fs::read(store.path()).unwrap();
    let modified = fs::metadata(store.path()).unwrap().modified().unwrap();
    let snapshot = handle.snapshot().unwrap();
    assert_eq!(snapshot.sequence, 3);
    assert!(snapshot.active_turn);
    assert!(!snapshot.partial_tail);
    assert_eq!(snapshot.initial_task.as_deref(), Some("own task"));
    assert!(!snapshot.entries.iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::Interrupted | ThreadDisplayEntry::CallOutcomeUnknown
    )));
    assert_eq!(fs::read(store.path()).unwrap(), before);
    assert_eq!(
        fs::metadata(store.path()).unwrap().modified().unwrap(),
        modified
    );
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    assert!(!handle.snapshot().unwrap().active_turn);
}

#[test]
fn offline_read_ignores_partial_tail_without_repairing_it() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    start(&mut store);
    let path = store.path().to_path_buf();
    drop(store);
    OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{\"event\":")
        .unwrap();
    let before = fs::read(&path).unwrap();
    let snapshot = JsonlThreadStore::read_display_snapshot(&path).unwrap();
    assert_eq!(snapshot.sequence, 2);
    assert!(snapshot.active_turn && snapshot.partial_tail);
    assert!(
        !snapshot
            .entries
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::Interrupted))
    );
    assert_eq!(fs::read(&path).unwrap(), before);
}

#[test]
fn failed_write_never_publishes_uncommitted_bytes_to_live_reader() {
    for fault in [
        fault_injection::IoFault::WriteAfterBytes(10),
        fault_injection::IoFault::Flush,
        fault_injection::IoFault::Sync,
    ] {
        let fixture = Fixture::new();
        let mut store = fixture.store();
        start(&mut store);
        let handle = store.read_handle();
        store.inject_io_failure(0, fault);
        assert!(
            store
                .append(
                    "session",
                    1,
                    None,
                    ThreadEvent::UserMessage {
                        content: "not committed".into()
                    }
                )
                .is_err()
        );
        let snapshot = handle.snapshot().unwrap();
        assert_eq!(snapshot.sequence, 2);
        assert!(snapshot.initial_task.is_none());
        assert!(!snapshot.partial_tail);
    }
}

#[test]
fn offline_read_rejects_complete_corrupt_records() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let path = store.path().to_path_buf();
    drop(store);
    OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{broken}\n")
        .unwrap();
    assert_eq!(
        JsonlThreadStore::read_display_snapshot(&path).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
}

#[test]
fn header_read_validates_identity_without_reading_corrupt_body() {
    let fixture = Fixture::new();
    let store = fixture.store();
    let path = store.path().to_path_buf();
    let repository = store.repository().clone();
    OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"{broken}\n")
        .unwrap();
    let header = JsonlThreadStore::inspect_header(&path).unwrap();
    assert_eq!(header.thread_id, "thread");
    assert_eq!(header.repository, repository);
    assert!(header.subagent_origin.is_none());
    assert_eq!(
        JsonlThreadStore::read_display_snapshot(&path).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
}

#[test]
fn child_initial_task_comes_from_own_input_not_ancestor_history() {
    use crate::subagent_context::ForkHistory;
    let fixture = Fixture::new();
    let repository = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let origin = SubagentOrigin::from_history(
        "parent",
        "reader",
        ForkHistory::All,
        &[crate::HistoryEntry::UserMessage("parent task".into())],
    )
    .unwrap();
    let mut store = JsonlThreadStore::create_subagent(
        fixture.0.join("child.jsonl"),
        "child",
        &repository,
        origin.clone(),
    )
    .unwrap();
    let handle = store.read_handle();
    let before = handle.snapshot().unwrap();
    assert!(before.initial_task.is_none() && before.entries.is_empty());
    assert_eq!(before.subagent_origin, Some(origin));
    start(&mut store);
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::UserMessageSubmitted {
                input_id: "dispatch".into(),
                content: "child task".into(),
            },
        )
        .unwrap();
    let snapshot = handle.snapshot().unwrap();
    assert_eq!(snapshot.initial_task.as_deref(), Some("child task"));
    assert!(!format!("{:?}", snapshot.entries).contains("parent task"));
}

#[test]
fn pending_call_stays_a_call_without_virtual_unknown_or_interrupted_entries() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    start(&mut store);
    store
        .append(
            "session",
            1,
            Some(1),
            ThreadEvent::FunctionCallBatch {
                calls: vec![PersistedCall {
                    call_id: 1,
                    provider_call_id: "provider".into(),
                    tool_name: "read_file".into(),
                    arguments: "{}".into(),
                }],
                assistant_state: Default::default(),
            },
        )
        .unwrap();
    let snapshot = store.read_handle().snapshot().unwrap();
    assert!(snapshot.active_turn);
    assert!(snapshot.entries.iter().any(|entry| matches!(entry, ThreadDisplayEntry::ToolCall(call) if call.output.is_none() && !call.outcome_unknown)));
    assert!(!snapshot.entries.iter().any(|entry| matches!(
        entry,
        ThreadDisplayEntry::Interrupted | ThreadDisplayEntry::CallOutcomeUnknown
    )));
}

#[test]
fn live_read_tracks_checkpoint_and_reopened_store_commits() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    start(&mut store);
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::UserMessage {
                content: "own task".into(),
            },
        )
        .unwrap();
    let handle = store.read_handle();
    let checkpoint = store.compact("summary").unwrap();
    assert_eq!(
        handle.snapshot().unwrap().sequence,
        checkpoint.checkpoint_sequence()
    );
    assert!(
        handle
            .snapshot()
            .unwrap()
            .entries
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::CompactionCheckpoint { .. }))
    );
    let path = store.path().to_path_buf();
    drop(store);
    let reopened = JsonlThreadStore::open(&path).unwrap();
    assert!(!handle.same_writer(&reopened.read_handle()));
    let snapshot = reopened.read_handle().snapshot().unwrap();
    assert!(snapshot.sequence > checkpoint.checkpoint_sequence());
    assert!(!snapshot.active_turn);
    assert!(
        snapshot
            .entries
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::Interrupted))
    );
    assert_eq!(
        handle.snapshot().unwrap().sequence,
        checkpoint.checkpoint_sequence()
    );
}
