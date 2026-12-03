use super::*;

fn fixture() -> (PathBuf, RepositoryBinding, PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "usage-store-{}-{}",
        std::process::id(),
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

#[test]
fn new_thread_declares_usage_tracking_without_an_extra_record() {
    let (dir, binding, path) = fixture();
    let store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
    let content = fs::read_to_string(&path).unwrap();
    assert_eq!(content.lines().count(), 1);
    let header: serde_json::Value = serde_json::from_str(&content).unwrap();
    assert_eq!(header["usage_tracking"], true);
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}

fn sample(cached: Option<u64>, write: Option<u64>) -> UsageSample {
    UsageSample {
        model: Some(crate::usage::UsageModelIdentity {
            service: "sdk".into(),
            model: "test-model".into(),
        }),
        input_tokens: 100,
        cached_input_tokens: cached,
        cache_write_input_tokens: write,
        output_tokens: 10,
    }
}

fn record_turn(store: &mut JsonlThreadStore, session: &str, sample: UsageSample) {
    store
        .append(
            session,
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
            session,
            1,
            Some(1),
            ThreadEvent::ModelUsageRecorded { sample },
        )
        .unwrap();
    store
        .append(
            session,
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
}

#[test]
fn usage_survives_two_reopens_and_compaction_then_extends_in_a_new_session() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
    record_turn(&mut store, "first", sample(Some(80), None));
    let snapshot = store.usage_snapshot().clone();
    assert_eq!(snapshot.requests, 1);
    assert!(!snapshot.history_incomplete);
    drop(store);
    let mut store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.usage_snapshot(), &snapshot);
    assert!(store.restored_history().entries().is_empty());
    assert!(
        !store
            .display_history()
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::AssistantMessage { .. }))
    );
    store.compact("summary").unwrap();
    assert_eq!(store.usage_snapshot(), &snapshot);
    drop(store);
    let mut store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.usage_snapshot(), &snapshot);
    record_turn(&mut store, "second", sample(Some(0), Some(0)));
    assert_eq!(store.usage_snapshot().requests, 2);
    assert_eq!(store.usage_snapshot().input_tokens, 200);
    assert_eq!(store.usage_snapshot().cached_total(), Some(80));
    assert_eq!(
        store
            .usage_snapshot()
            .last
            .as_ref()
            .unwrap()
            .cache_write_input_tokens,
        Some(0)
    );
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.usage_snapshot().requests, 2);
    assert_eq!(
        store
            .usage_snapshot()
            .last
            .as_ref()
            .unwrap()
            .cache_write_input_tokens,
        Some(0)
    );
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn duplicate_usage_and_missing_scope_are_rejected_without_increasing_totals() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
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
    for step in [None, Some(0)] {
        assert_eq!(
            store.append(
                "session",
                1,
                step,
                ThreadEvent::ModelUsageRecorded {
                    sample: sample(None, None)
                }
            ),
            Err(ThreadStoreError::InvalidRecord)
        );
    }
    store
        .append(
            "session",
            1,
            Some(1),
            ThreadEvent::ModelUsageRecorded {
                sample: sample(None, None),
            },
        )
        .unwrap();
    assert_eq!(
        store.append(
            "session",
            1,
            Some(1),
            ThreadEvent::ModelUsageRecorded {
                sample: sample(Some(0), None)
            }
        ),
        Err(ThreadStoreError::InvalidRecord)
    );
    assert_eq!(store.usage_snapshot().requests, 1);
    assert_eq!(store.usage_snapshot().cached_total(), None);
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.usage_snapshot().requests, 1);
    assert_eq!(store.usage_snapshot().cached_total(), None);
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn duplicate_durable_identity_is_rejected_on_inspection_and_open() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
    record_turn(&mut store, "session", sample(Some(80), None));
    drop(store);
    let mut records = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    let duplicate = records[2].clone();
    records.insert(3, duplicate);
    for (index, record) in records.iter_mut().enumerate() {
        record["sequence"] = (index + 1).into();
    }
    fs::write(
        &path,
        records
            .into_iter()
            .map(|r| serde_json::to_string(&r).unwrap() + "\n")
            .collect::<String>(),
    )
    .unwrap();
    assert_eq!(
        JsonlThreadStore::inspect(&path).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
    assert_eq!(
        JsonlThreadStore::open(&path).unwrap_err(),
        ThreadStoreError::InvalidRecord
    );
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn old_header_is_incomplete_and_truncated_tail_does_not_invent_usage() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
    record_turn(&mut store, "session", sample(Some(80), Some(0)));
    drop(store);
    let text = fs::read_to_string(&path).unwrap();
    let mut rows = text
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    rows[0].as_object_mut().unwrap().remove("usage_tracking");
    let mut text = rows
        .into_iter()
        .map(|r| serde_json::to_string(&r).unwrap() + "\n")
        .collect::<String>();
    text.push_str("{\"event\":\"model_usage_recorded\"");
    fs::write(&path, text).unwrap();
    let store = JsonlThreadStore::open(&path).unwrap();
    assert!(store.usage_snapshot().history_incomplete);
    assert_eq!(store.usage_snapshot().requests, 1);
    assert_eq!(store.usage_snapshot().cached_total(), Some(80));
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_sync_does_not_publish_usage_but_recovery_reads_the_actual_record() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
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
    store.io_failure_after_appends = Some((0, fault_injection::IoFault::Sync));
    assert!(matches!(
        store.append(
            "session",
            1,
            Some(1),
            ThreadEvent::ModelUsageRecorded {
                sample: sample(Some(80), None)
            }
        ),
        Err(ThreadStoreError::Io(_))
    ));
    assert_eq!(store.usage_snapshot().requests, 0);
    assert!(store.writer.is_none());
    drop(store);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(store.usage_snapshot().requests, 1);
    assert!(store.restored_history().entries().is_empty());
    drop(store);
    fs::remove_dir_all(dir).unwrap();
}
