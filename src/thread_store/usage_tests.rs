use super::*;

fn fixture() -> (tempfile::TempDir, RepositoryBinding, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("repo")).unwrap();
    let binding = RepositoryBinding::new(dir.path().join("repo")).unwrap();
    let path = dir.path().join("thread.jsonl");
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
    drop(dir);
}

fn sample(cached: Option<u64>, write: Option<u64>) -> UsageSample {
    UsageSample {
        context: None,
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
            ThreadEvent::ModelUsageRecorded {
                attempt: None,
                sample,
                after_compaction: None,
            },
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
    drop(dir);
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
                    attempt: None,
                    after_compaction: None,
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
                attempt: None,
                after_compaction: None,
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
                attempt: None,
                after_compaction: None,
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
    drop(dir);
}

#[test]
fn ordinary_usage_attempt_identity_is_backward_readable_and_dedupes_live_and_cold() {
    let (_dir, binding, path) = fixture();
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
    let metered = |attempt| ThreadEvent::ModelUsageRecorded {
        attempt,
        sample: sample(None, None),
        after_compaction: None,
    };
    store.append("session", 1, Some(1), metered(None)).unwrap();
    // Omission in an old log is the same identity as explicit attempt 1.
    for attempt in [None, Some(0), Some(1)] {
        assert_eq!(
            store.append("session", 1, Some(1), metered(attempt)),
            Err(ThreadStoreError::InvalidRecord)
        );
    }
    store
        .append("session", 1, Some(1), metered(Some(2)))
        .unwrap();
    assert_eq!(
        store.append("session", 1, Some(1), metered(Some(2))),
        Err(ThreadStoreError::InvalidRecord)
    );
    // The first attempt need not have reported usage. Do not require dense
    // attempt numbering to represent actual metered provider calls.
    store
        .append("session", 1, Some(2), metered(Some(3)))
        .unwrap();
    store
        .append(
            "session",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let expected = store.usage_snapshot().clone();
    assert_eq!(expected.requests, 3);
    assert_eq!(expected.input_tokens, 300);
    assert_eq!(expected.output_tokens, 30);
    drop(store);
    let persisted = fs::read_to_string(&path).unwrap();
    let records: Vec<serde_json::Value> = persisted
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(records[2].get("attempt").is_none());
    assert_eq!(records[3]["attempt"], 2);
    assert_eq!(records[4]["attempt"], 3);
    for _ in 0..2 {
        let store = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.usage_snapshot(), &expected);
    }
    // Test each malformed cold history independently against the same valid
    // original. In particular, implicit and explicit 1 must collide.
    for (index, attempt) in [(2, 0), (2, 1), (3, 2)] {
        let mut corrupted = records.clone();
        let mut duplicate = records[index].clone();
        duplicate["attempt"] = attempt.into();
        corrupted.insert(index + 1, duplicate);
        for (i, record) in corrupted.iter_mut().enumerate() {
            record["sequence"] = (i + 1).into();
        }
        fs::write(
            &path,
            corrupted
                .iter()
                .map(|record| serde_json::to_string(record).unwrap() + "\n")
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
    }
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
    drop(dir);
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
    drop(dir);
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
                attempt: None,
                after_compaction: None,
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
    drop(dir);
}

#[test]
fn compaction_receipts_dedupe_by_trigger_without_replacing_ordinary_usage() {
    let (dir, binding, path) = fixture();
    let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
    let receipt = |step| ThreadEvent::CompactionUsageRecorded {
        sample: sample(Some(0), None),
        context: CompactionUsageContext {
            purpose: CompactionPurpose::Automatic,
            attempt: 1,
            after_step: Some(step),
            request_bytes: 300,
            capacity_bytes: 1000,
            auto_threshold_bytes: Some(250),
            capacity_input_tokens: Some(200),
            auto_threshold_input_tokens: Some(180),
            compactor_capacity_input_tokens: None,
            admission_input_token_estimate: Some(190),
            local_input_token_estimate: Some(130),
        },
    };
    assert!(matches!(
        store.append("s", 1, None, receipt(1)),
        Err(ThreadStoreError::InvalidRecord)
    ));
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
            Some(1),
            ThreadEvent::ModelUsageRecorded {
                attempt: None,
                sample: sample(Some(80), None),
                after_compaction: None,
            },
        )
        .unwrap();
    store.append("s", 1, None, receipt(1)).unwrap();
    assert!(matches!(
        store.append("s", 1, None, receipt(1)),
        Err(ThreadStoreError::InvalidRecord)
    ));
    // Later automatic compaction in the same turn is not the same operation.
    store
        .append(
            "s",
            1,
            Some(2),
            ThreadEvent::ModelUsageRecorded {
                attempt: None,
                sample: sample(Some(90), None),
                after_compaction: None,
            },
        )
        .unwrap();
    store.append("s", 1, None, receipt(2)).unwrap();
    store
        .append(
            "s",
            1,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        )
        .unwrap();
    let snapshot = store.usage_snapshot().clone();
    assert_eq!(snapshot.requests, 2);
    assert_eq!(snapshot.cached_total(), Some(170));
    drop(store);
    let cold = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(cold.usage_snapshot(), &snapshot);
    assert!(
        cold.usage_snapshot()
            .recent
            .iter()
            .all(|s| s.context.is_none())
    );
    drop(cold);
    drop(dir);
}

#[test]
fn cold_read_rejects_stale_or_duplicate_post_compaction_links() {
    for duplicate in [false, true] {
        let (dir, binding, path) = fixture();
        let mut store = JsonlThreadStore::create(&path, "usage", &binding).unwrap();
        let first = store
            .compact("old checkpoint")
            .unwrap()
            .checkpoint_sequence();
        let latest = store
            .compact("new checkpoint")
            .unwrap()
            .checkpoint_sequence();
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
        let event = |checkpoint_sequence| ThreadEvent::PostCompactionUsageUnreported {
            after_compaction: PostCompactionRequest {
                checkpoint_sequence,
                local_input_token_estimate: None,
            },
        };
        if duplicate {
            store.append("s", 1, Some(1), event(latest)).unwrap();
        }
        let next_sequence = store.next_sequence;
        let invalid = event(if duplicate { latest } else { first });
        assert!(matches!(
            store.append("s", 1, Some(2), invalid.clone()),
            Err(ThreadStoreError::InvalidRecord)
        ));
        drop(store);
        let mut lines = fs::read(&path).unwrap();
        serde_json::to_writer(
            &mut lines,
            &ThreadRecord {
                schema_version: THREAD_SCHEMA_VERSION,
                thread_id: "usage".to_owned(),
                sequence: next_sequence,
                session_id: Some("s".to_owned()),
                turn_id: Some(1),
                step_id: Some(2),
                event: invalid,
            },
        )
        .unwrap();
        lines.push(b'\n');
        fs::write(&path, lines).unwrap();
        assert!(matches!(
            JsonlThreadStore::open(&path),
            Err(ThreadStoreError::InvalidRecord)
        ));
        assert!(matches!(
            JsonlThreadStore::inspect(&path),
            Err(ThreadStoreError::InvalidRecord)
        ));
        assert!(matches!(
            JsonlThreadStore::read_display_snapshot(&path),
            Err(ThreadStoreError::InvalidRecord)
        ));
        drop(dir);
    }
}
