use super::*;

fn fixture() -> (tempfile::TempDir, JsonlThreadStore) {
    let root = tempfile::tempdir().unwrap();
    fs::create_dir(root.path().join("repo")).unwrap();
    let repository = RepositoryBinding::new(root.path().join("repo")).unwrap();
    let store =
        JsonlThreadStore::create(root.path().join("thread.jsonl"), "compat", &repository).unwrap();
    (root, store)
}
fn start(store: &mut JsonlThreadStore) {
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
            ThreadEvent::UserMessage {
                content: "original question".into(),
            },
        )
        .unwrap();
}
#[test]
fn corrupt_complete_tail_recovers_once_and_keeps_existing_handle() {
    let (_root, mut store) = fixture();
    start(&mut store);
    let handle = store.read_handle();
    store.inject_io_failure(0, fault_injection::IoFault::WriteAfterBytes(10));
    assert!(
        store
            .append("s", 1, None, ThreadEvent::TurnCancelled)
            .is_err()
    );
    assert!(store.requires_recovery());
    assert_eq!(
        JsonlThreadStore::open(store.path()).unwrap_err(),
        ThreadStoreError::ThreadAlreadyActive
    );
    store.recover_after_write_failure().unwrap();
    assert!(!store.requires_recovery());
    assert!(
        handle
            .snapshot()
            .unwrap()
            .entries
            .iter()
            .any(|e| matches!(e, ThreadDisplayEntry::Interrupted))
    );
    let length = fs::metadata(store.path()).unwrap().len();
    store.recover_after_write_failure().unwrap();
    assert_eq!(fs::metadata(store.path()).unwrap().len(), length);
}
#[test]
fn damaged_middle_remains_on_disk_and_later_text_is_readable() {
    let (_root, mut store) = fixture();
    start(&mut store);
    store
        .append(
            "s",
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
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let path = store.path().to_owned();
    drop(store);
    let before = fs::read_to_string(&path).unwrap();
    let damaged = before.replacen("\n", "\n{broken}\n", 1);
    fs::write(&path, &damaged).unwrap();
    let snapshot = JsonlThreadStore::read_display_snapshot(&path).unwrap();
    assert!(snapshot.compatibility_warning);
    assert!(snapshot.entries.iter().any(
        |e| matches!(e,ThreadDisplayEntry::AssistantMessage{content,..} if content=="answer")
    ));
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), damaged);
    assert!(!store.recovery_events().is_empty());
}
#[test]
fn unknown_events_and_sequence_gaps_do_not_break_writer_monotonicity() {
    let (_root, store) = fixture();
    let path = store.path().to_owned();
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    writeln!(file,r#"{{"schema_version":8,"sequence":8,"thread_id":"compat","event":"future_event","payload":{{}}}}"#).unwrap();
    drop(file);
    let mut store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.next_sequence, 9);
    store
        .append(
            "new",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    assert_eq!(store.next_sequence, 10);
}
#[test]
fn cold_read_without_lock_does_not_create_a_sidecar() {
    let (_root, store) = fixture();
    let path = store.path().to_owned();
    drop(store);
    fs::remove_file(thread_lock_path(&path)).unwrap();
    assert!(JsonlThreadStore::read_committed_display_snapshot(&path, None).is_ok());
    assert!(!thread_lock_path(&path).exists());
}
#[test]
fn streaming_history_over_former_limit_is_readable() {
    let (_root, store) = fixture();
    let path = store.path().to_owned();
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    let blank = vec![b' '; 1024 * 1024];
    for _ in 0..65 {
        file.write_all(&blank).unwrap();
        file.write_all(b"\n").unwrap();
    }
    drop(file);
    assert!(JsonlThreadStore::read_committed_display_snapshot(&path, None).is_ok());
}
#[test]
fn display_append_failure_rolls_back_without_poisoning_active_turn() {
    let (_root, mut store) = fixture();
    start(&mut store);
    let before = fs::read(store.path()).unwrap();
    store.inject_io_failure(0, fault_injection::IoFault::WriteAfterBytes(10));
    let activity = crate::command_activity::CommandActivity {
        thread_id: "compat".into(),
        session_id: "s".into(),
        origin_turn: 1,
        origin_step: 1,
        origin_call: 1,
        process_id: "p".into(),
        state: crate::command_activity::CommandActivityState::Running,
        exit_code: None,
        stop_reason: None,
        resources_reclaimed: false,
        continuation: crate::command_activity::CommandContinuation::Notify,
    };
    assert!(store.append_command_activity(activity).is_err());
    assert!(!store.requires_recovery());
    assert_eq!(fs::read(store.path()).unwrap(), before);
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
}
#[test]
fn retry_is_bounded_and_only_repeats_transient_operations() {
    let mut attempts = 0;
    let result = file_io::retry_io(|| {
        attempts += 1;
        if attempts < 3 {
            Err(std::io::Error::from(ErrorKind::Interrupted))
        } else {
            Ok(7)
        }
    });
    assert_eq!(result.unwrap(), 7);
    assert_eq!(attempts, 3);
    attempts = 0;
    assert!(
        file_io::retry_io(|| {
            attempts += 1;
            Err::<(), _>(std::io::Error::from(ErrorKind::Interrupted))
        })
        .is_err()
    );
    assert_eq!(attempts, 4);
    attempts = 0;
    assert!(
        file_io::retry_io(|| {
            attempts += 1;
            Err::<(), _>(std::io::Error::from(ErrorKind::InvalidData))
        })
        .is_err()
    );
    assert_eq!(attempts, 1);
}
#[cfg(unix)]
#[test]
fn symlink_alias_shares_the_existing_writer_lock() {
    let (root, store) = fixture();
    let alias = root.path().join("alias.jsonl");
    std::os::unix::fs::symlink(store.path(), &alias).unwrap();
    assert_eq!(
        JsonlThreadStore::open(&alias).unwrap_err(),
        ThreadStoreError::ThreadAlreadyActive
    );
    drop(store);
    assert!(JsonlThreadStore::open(&alias).is_ok());
}

#[test]
fn permission_sidecar_accepts_future_fields_but_preserves_identity() {
    let (_root, store) = fixture();
    let permissions =
        ThreadPermissionStore::create(&store, crate::approvals::ApprovalMode::Ask).unwrap();
    let mut data: serde_json::Value =
        serde_json::from_slice(&fs::read(permissions.path()).unwrap()).unwrap();
    data["schema_version"] = 99.into();
    data["future"] = true.into();
    fs::write(permissions.path(), serde_json::to_vec(&data).unwrap()).unwrap();
    assert_eq!(
        ThreadPermissionStore::open(&store).unwrap().mode(),
        crate::approvals::ApprovalMode::Ask
    );
    data["thread_id"] = "foreign".into();
    fs::write(permissions.path(), serde_json::to_vec(&data).unwrap()).unwrap();
    assert!(matches!(
        ThreadPermissionStore::open(&store),
        Err(ThreadStoreError::ThreadMismatch)
    ));
}
#[test]
fn orphan_image_cleanup_visits_more_than_256_owned_files() {
    let (_root, store) = fixture();
    let directory = images::directory(store.path());
    fs::create_dir(&directory).unwrap();
    for i in 0..300 {
        fs::write(directory.join(format!("{i:064x}")), b"orphan").unwrap();
    }
    fs::write(directory.join("not-owned"), b"keep").unwrap();
    images::cleanup_orphans(store.path(), &[]);
    assert_eq!(fs::read_dir(&directory).unwrap().count(), 1);
    assert!(directory.join("not-owned").exists());
}
#[test]
fn utf8_bom_blank_prefix_and_unknown_context_are_readable() {
    let (_root, mut store) = fixture();
    start(&mut store);
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let path = store.path().to_owned();
    drop(store);
    let before = fs::read_to_string(&path).unwrap();
    let future = r#"{"schema_version":1,"sequence":5,"thread_id":"compat","event":"compaction_checkpoint","compacted_through_sequence":4,"summary":"future summary","model_context":"future_transition"}"#;
    fs::write(&path, format!("\u{feff}\n{before}{future}\n")).unwrap();
    assert_eq!(
        JsonlThreadStore::inspect_header(&path).unwrap().thread_id,
        "compat"
    );
    let recovered = JsonlThreadStore::open(&path).unwrap();
    assert!(
        recovered
            .restored_history()
            .entries()
            .iter()
            .any(|e| matches!(e,crate::HistoryEntry::CompactionSummary(s) if s=="future summary"))
    );
    assert!(
        !recovered
            .restored_history()
            .entries()
            .iter()
            .any(|e| matches!(e,crate::HistoryEntry::UserMessage(s) if s=="original question"))
    );
    assert!(!recovered.recovery_events().is_empty());
}

#[test]
fn damaged_suffix_does_not_resurrect_compacted_history() {
    let (_root, mut store) = fixture();
    start(&mut store);
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    store.compact("verified checkpoint summary").unwrap();
    let path = store.path().to_owned();
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    let mut sequence = 6;
    file.write_all(b"{broken}\n").unwrap();
    for (step, event) in [
        (
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        ),
        (
            None,
            ThreadEvent::UserMessage {
                content: "post-checkpoint input".into(),
            },
        ),
        (
            Some(1),
            ThreadEvent::FunctionCallOutput {
                call_id: 99,
                content: "orphan output, not a fact to replay".into(),
                is_error: false,
                failed_execution: None,
                approval: None,
            },
        ),
        (None, ThreadEvent::TurnCompleted { elapsed_ms: None }),
    ] {
        serde_json::to_writer(
            &mut file,
            &ThreadRecord {
                schema_version: 1,
                sequence,
                thread_id: "compat".into(),
                session_id: Some("s2".into()),
                turn_id: Some(1),
                step_id: step,
                event,
            },
        )
        .unwrap();
        file.write_all(b"\n").unwrap();
        sequence += 1;
    }
    drop(file);
    let mut recovered = JsonlThreadStore::open(&path).unwrap();
    let entries = recovered.restored_history().entries();
    assert!(
        matches!(entries,[crate::HistoryEntry::CompactionSummary(summary),crate::HistoryEntry::UserMessage(input)] if summary=="verified checkpoint summary"&&input=="post-checkpoint input")
    );
    assert!(!recovered.recovery_events().is_empty());
    recovered
        .append(
            "s3",
            1,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
        .unwrap();
    recovered
        .append(
            "s3",
            1,
            None,
            ThreadEvent::UserMessage {
                content: "current input".into(),
            },
        )
        .unwrap();
    let (inputs, window) = recovered.compaction_inputs_and_source().unwrap();
    assert!(window.is_none());
    assert!(
        inputs
            .entries
            .iter()
            .any(|entry| matches!(entry,crate::HistoryEntry::UserMessage(s) if s=="current input"))
    );
    recovered
        .compact_with_user_inputs(
            "new verified summary".into(),
            true,
            vec![],
            Default::default(),
            None,
            inputs,
            None,
        )
        .unwrap();
    recovered
        .append(
            "s3",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    drop(recovered);
    let recovered = JsonlThreadStore::open(&path).unwrap();
    assert!(
        matches!(recovered.restored_history().entries().first(),Some(crate::HistoryEntry::CompactionSummary(s)) if s=="new verified summary")
    );
    assert!(
        recovered
            .restored_history()
            .entries()
            .iter()
            .any(|entry| matches!(entry,crate::HistoryEntry::UserMessage(s) if s=="current input"))
    );
}

#[test]
fn damaged_checkpoint_metadata_keeps_valid_cut_and_independently_verified_inputs() {
    let (_root, mut store) = fixture();
    start(&mut store);
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let path = store.path().to_owned();
    drop(store);
    let mut file = OpenOptions::new().append(true).open(&path).unwrap();
    // The first original input reference is valid, the second was never recorded.
    let skill_usage: crate::skills::SkillUsageManifest = Default::default();
    let cp = serde_json::json!({"schema_version":1,"sequence":6,"thread_id":"compat","event":"input_compaction_checkpoint","compacted_through_sequence":5,"summary":"checkpoint kept","model_context":"future_format","pending_collaboration":[],"skill_usage":skill_usage,"world_state":null,"preserved_inputs":[{"sequence":3},{"sequence":5}]});
    writeln!(file, "{cp}").unwrap();
    drop(file);
    let recovered = JsonlThreadStore::open(&path).unwrap();
    assert!(
        matches!(recovered.restored_history().entries(),[crate::HistoryEntry::CompactionSummary(summary),crate::HistoryEntry::UserMessage(input)] if summary=="checkpoint kept"&&input=="original question")
    );
}
