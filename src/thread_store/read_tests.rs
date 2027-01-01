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
fn offline_read_reports_complete_corrupt_records() {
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
    let snapshot = JsonlThreadStore::read_display_snapshot(&path).unwrap();
    assert!(snapshot.partial_tail && snapshot.compatibility_warning);
    assert!(fs::read_to_string(&path).unwrap().contains("{broken}"));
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
    let snapshot = JsonlThreadStore::read_display_snapshot(&path).unwrap();
    assert!(snapshot.partial_tail && snapshot.compatibility_warning);
    assert!(fs::read_to_string(&path).unwrap().contains("{broken}"));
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

fn selection(name: &str) -> SavedModelIdentity {
    SavedModelIdentity {
        profile_name: format!("profile-{name}"),
        service_id: "fixture-service".into(),
        model: name.into(),
        protocol: crate::model::ModelProtocol::Responses,
        reasoning: crate::model::ReasoningPolicy::Enabled {
            effort: Some("low".into()),
        },
    }
}

#[test]
fn working_model_is_durable_without_another_turn_or_display_entry() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    let handle = store.read_handle();
    let path = store.path().to_path_buf();
    let old = selection("sampled");
    let new = selection("explicit");
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: Some(SampledModelContext {
                    model: old.clone(),
                    input_capacity: 2000,
                }),
            },
        )
        .unwrap();
    assert!(store.set_working_model_selection(new.clone()).is_err());
    store
        .append(
            "session",
            1,
            Some(1),
            ThreadEvent::AssistantMessageCommitted {
                content: "answer".into(),
                assistant_state: Default::default(),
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
    let before = handle.snapshot().unwrap();
    assert_eq!(before.last_sampled_model_identity, Some(old.clone()));

    store.set_working_model_selection(new.clone()).unwrap();
    let after = handle.snapshot().unwrap();
    assert_eq!(after.sequence, before.sequence);
    assert_eq!(after.working_model_selection, Some(new.clone()));
    assert_eq!(after.last_sampled_model_identity, Some(old.clone()));
    assert_eq!(after.entries, before.entries);
    assert_eq!(after.entry_sequences, before.entry_sequences);
    store.set_working_model_selection(new.clone()).unwrap();
    assert_eq!(handle.snapshot().unwrap().sequence, after.sequence);

    let inspected = JsonlThreadStore::inspect(&path).unwrap();
    assert_eq!(inspected.working_model_selection(), Some(&new));
    drop(store);
    let reopened = JsonlThreadStore::open(path).unwrap();
    assert_eq!(reopened.working_model_selection(), Some(&new));
    assert_eq!(reopened.last_sampled_model_identity(), Some(&old));
}

#[test]
fn working_model_invalid_sidecar_leaves_history_readable_and_needs_reselection() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    let path = store.path().to_path_buf();
    let model = selection("accepted");
    let mut malformed = model.clone();
    malformed.profile_name = "x".repeat(513);
    assert_eq!(
        store.set_working_model_selection(malformed),
        Err(ThreadStoreError::InvalidRecord)
    );
    store.set_working_model_selection(model.clone()).unwrap();
    let sidecar = working_model::path(&path);
    let journal = fs::read(&path).unwrap();
    fs::write(&sidecar, b"{broken").unwrap();

    let view = store.read_handle().snapshot().unwrap();
    assert!(view.working_model_selection_invalid);
    assert_eq!(view.working_model_selection, None);
    assert!(
        JsonlThreadStore::inspect(&path)
            .unwrap()
            .working_model_selection_invalid()
    );
    drop(store);

    let mut reopened = JsonlThreadStore::open(&path).unwrap();
    assert!(reopened.working_model_selection_invalid());
    assert!(reopened.working_model_selection().is_none());
    reopened.set_working_model_selection(model.clone()).unwrap();
    assert_eq!(reopened.working_model_selection(), Some(&model));
    assert!(!reopened.working_model_selection_invalid());
    assert!(
        !reopened
            .read_handle()
            .snapshot()
            .unwrap()
            .working_model_selection_invalid
    );
    assert_eq!(fs::read(path).unwrap(), journal);
}

#[test]
fn working_model_survives_edit_that_revises_the_previous_turn() {
    let fixture = Fixture::new();
    let mut store = fixture.store();
    let path = store.path().to_path_buf();
    start(&mut store);
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::UserMessageSubmitted {
                input_id: "old-input".into(),
                content: "before".into(),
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
    let chosen = selection("remain-after-edit");
    store.set_working_model_selection(chosen.clone()).unwrap();
    let prepared = store
        .prepare_edit(EditRequest {
            operation_id: "edit-operation".into(),
            input_id: "new-input".into(),
            anchor: EditInputAnchor {
                sequence: 3,
                input_id: "old-input".into(),
                session_id: "session".into(),
                turn_id: 1,
            },
            text: "after".into(),
            retained_indexes: Vec::new(),
            images: Vec::new(),
            skills: None,
        })
        .unwrap();
    store
        .commit_edit(&prepared, "new-session", 1, None)
        .unwrap();
    store
        .append(
            "new-session",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    assert_eq!(
        store
            .read_handle()
            .snapshot()
            .unwrap()
            .working_model_selection,
        Some(chosen.clone())
    );
    drop(store);
    let reopened = JsonlThreadStore::open(path).unwrap();
    assert_eq!(reopened.working_model_selection(), Some(&chosen));
}
