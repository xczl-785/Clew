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
