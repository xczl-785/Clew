use super::*;

fn temporary() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "agent-logging-{}-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir(&path).unwrap();
    path
}

fn contents(path: &Path) -> String {
    fs::read_dir(path)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        .map(|entry| {
            fs::read_to_string(entry.path())
                .unwrap()
                .lines()
                .filter(|line| !line.contains("logging_health"))
                .map(|line| format!("{line}\n"))
                .collect::<String>()
        })
        .collect()
}

#[test]
fn filtering_safe_fields_span_inheritance_and_shutdown() {
    let directory = temporary();
    let (dispatch, mut guard) = prepare(&directory, &[], Some("trace")).unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        let span = tracing::info_span!(target: "codebase_agent::tests", "operation", operation_id = "safe-operation");
        let _entered = span.enter();
        tracing::debug!(target: "codebase_agent::tests", event = "debug_decision", count = 3u64, body = "SENSITIVE_MARKER", reason = ?"DEBUG_SECRET", "MESSAGE_SECRET");
        tracing::error!(target: "third_party", event = "third_party_secret", reason = "SENSITIVE_MARKER");
    });
    guard.shutdown();
    let output = contents(&directory);
    assert!(output.contains("debug_decision"));
    assert!(output.contains("safe-operation"));
    assert!(!output.contains("SECRET"));
    assert!(!output.contains("SENSITIVE"));
    assert!(!output.contains("third_party"));
    let line: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(line["fields"]["count"], 3);
    assert_eq!(guard.health().written, 1);
    drop(dispatch);
    drop(guard);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn default_info_filters_debug_and_invalid_filter_creates_nothing() {
    let directory = temporary();
    let (dispatch, mut guard) = prepare(&directory, &[], None).unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        tracing::debug!(target: "codebase_agent::tests", event = "hidden_debug");
        tracing::info!(target: "codebase_agent::tests", event = "visible_info");
    });
    guard.shutdown();
    let output = contents(&directory);
    assert!(output.contains("visible_info"));
    assert!(!output.contains("hidden_debug"));
    let invalid = directory.join("invalid");
    assert!(prepare(&invalid, &[], Some("[invalid=")).is_err());
    assert!(!invalid.exists());
    drop(dispatch);
    drop(guard);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn responses_numeric_details_survive_safe_projection_only_when_debug_enabled() {
    for filter in [None, Some("codebase_agent=debug")] {
        let directory = temporary();
        let (dispatch, mut guard) = prepare(&directory, &[], filter).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            let span = tracing::info_span!(target: "codebase_agent::tests", "attempt", thread_id="fixture-thread", attempt=2u64);
            let _entered = span.enter();
            tracing::warn!(target: "codebase_agent::tests", event="responses_protocol_failure", stage="stream_event", reason="model service returned response.incomplete");
            tracing::debug!(target: "codebase_agent::tests", event="responses_failure_details", max_output_tokens=8192u64, output_tokens=8192u64, reasoning_tokens=8000u64, body="PRIVATE", encrypted_content="PRIVATE");
        });
        guard.shutdown();
        let output = contents(&directory);
        assert!(output.contains("responses_protocol_failure"));
        assert!(!output.contains("PRIVATE"));
        let details = output
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|row| row["fields"]["event"] == "responses_failure_details");
        if filter.is_some() {
            let details = details.unwrap();
            assert_eq!(details["fields"]["max_output_tokens"], 8192);
            assert_eq!(details["fields"]["output_tokens"], 8192);
            assert_eq!(details["fields"]["reasoning_tokens"], 8000);
            assert_eq!(details["fields"]["attempt"], 2);
            assert_eq!(details["fields"]["thread_id"], "fixture-thread");
        } else {
            assert!(details.is_none());
        }
        drop(dispatch);
        drop(guard);
        fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn queue_is_bounded_and_reports_loss_without_blocking() {
    let (sender, _receiver) = mpsc::sync_channel(1);
    let counters = Arc::new(Counters::default());
    let subscriber = tracing_subscriber::registry().with(SafeLayer {
        sender,
        counters: counters.clone(),
        run_id: "test".into(),
    });
    tracing::subscriber::with_default(subscriber, || {
        for _ in 0..100 {
            tracing::info!(target: "codebase_agent::tests", event = "queue_probe");
        }
    });
    assert_eq!(counters.dropped.load(Ordering::Relaxed), 99);
}

#[test]
fn repository_log_path_is_rejected_before_creation() {
    let directory = temporary();
    let logs = directory.join("new/logs");
    assert_eq!(
        safe_directory(&logs, std::slice::from_ref(&directory)),
        Err("log_path_inside_repository")
    );
    assert!(!logs.exists());
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn storage_initialization_failure_does_not_install_a_subscriber() {
    let directory = temporary();
    let file = directory.join("file");
    fs::write(&file, b"existing").unwrap();
    assert!(prepare(&file.join("logs"), &[], None).is_err());
    assert_eq!(fs::read(file).unwrap(), b"existing");
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn finite_default_and_debug_volume_probe() {
    for filter in ["codebase_agent=info", "codebase_agent=debug"] {
        let directory = temporary();
        let start = Instant::now();
        let (dispatch, mut guard) = prepare(&directory, &[], Some(filter)).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            for index in 0..100 {
                tracing::info!(target: "codebase_agent::tests", event = "operation_finished", count = index);
                tracing::debug!(target: "codebase_agent::tests", event = "operation_decision", count = index);
            }
        });
        guard.shutdown();
        let output = contents(&directory);
        let expected = if filter.ends_with("debug") { 200 } else { 100 };
        assert_eq!(output.lines().count(), expected);
        println!(
            "filter={filter}, events={expected}, bytes={}, elapsed_ms={}, queue_max_bytes={}",
            output.len(),
            start.elapsed().as_millis(),
            QUEUE_RECORDS * RECORD_BYTES
        );
        drop(dispatch);
        drop(guard);
        fs::remove_dir_all(directory).unwrap();
    }
}

#[test]
fn startup_lock_contention_recovers_within_bounded_initialization() {
    let directory = temporary();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".cba-log-cleanup.lock"))
        .unwrap();
    lock.lock().unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(40));
        drop(lock);
    });
    let (dispatch, mut guard) = prepare(&directory, &[], None).unwrap();
    release.join().unwrap();
    assert!(guard.health().contention_retries > 0);
    tracing::dispatcher::with_default(
        &dispatch,
        || tracing::info!(target: "codebase_agent::tests", event = "after_startup_contention"),
    );
    guard.shutdown();
    assert_eq!(guard.health().write_failures, 0);
    assert!(contents(&directory).contains("after_startup_contention"));
    drop(dispatch);
    drop(guard);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn worker_retains_current_record_and_queue_during_lock_contention() {
    let directory = temporary();
    let (dispatch, mut guard) = prepare(&directory, &[], None).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(directory.join(".cba-log-cleanup.lock"))
        .unwrap();
    lock.lock().unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        tracing::info!(target: "codebase_agent::tests", event = "held_record");
        tracing::info!(target: "codebase_agent::tests", event = "queued_record");
    });
    let deadline = Instant::now() + Duration::from_secs(1);
    while guard.health().contention_retries == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(guard.health().contention_retries > 0);
    drop(lock);
    guard.shutdown();
    let output = contents(&directory);
    assert!(output.contains("held_record"));
    assert!(output.contains("queued_record"));
    let health = guard.health();
    assert_eq!(
        health.write_failures + health.dropped + health.contention_dropped,
        0
    );
    let completed = completed_runs(&directory).unwrap();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0]["run_id"], health.run_id);
    assert_eq!(completed[0]["written"], 2);
    drop(dispatch);
    drop(guard);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn persistent_startup_contention_is_bounded_and_classified() {
    let directory = temporary();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(directory.join(".cba-log-cleanup.lock"))
        .unwrap();
    lock.lock().unwrap();
    let start = Instant::now();
    assert!(prepare(&directory, &[], None).is_err());
    assert!(start.elapsed() < Duration::from_secs(2));
    drop(lock);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn nested_operations_keep_parent_link_across_async_yields() {
    use tracing::Instrument;
    let directory = temporary();
    let (dispatch, mut guard) = prepare(&directory, &[], None).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        runtime.block_on(async {
        let outer = tracing::info_span!(target: "codebase_agent::tests", "command", operation_id = "command-1");
        async {
            let inner = tracing::info_span!(target: "codebase_agent::tests", "save", operation_id = "save-2");
            async {
                tokio::task::yield_now().await;
                tracing::info!(target: "codebase_agent::tests", event = "saved");
            }.instrument(inner).await;
        }.instrument(outer).await;
    })
    });
    guard.shutdown();
    let event: Value = serde_json::from_str(contents(&directory).trim()).unwrap();
    assert_eq!(event["fields"]["operation_id"], "save-2");
    assert_eq!(event["fields"]["parent_operation_id"], "command-1");
    drop(dispatch);
    drop(guard);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn health_reader_skips_active_runs_without_hiding_completed_runs() {
    let directory = temporary();
    let (dispatch, mut guard) = prepare(&directory, &[], Some("off")).unwrap();
    guard.shutdown();
    let expected = guard.health().run_id;
    let (active_dispatch, active_guard) = prepare(&directory, &[], Some("off")).unwrap();
    let completed = completed_runs(&directory).unwrap();
    assert_eq!(completed.len(), 1);
    assert_eq!(completed[0]["run_id"], expected);
    drop(active_guard);
    drop(active_dispatch);
    drop(guard);
    drop(dispatch);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn persistent_worker_contention_has_bounded_shutdown_and_counts_tail_loss() {
    let directory = temporary();
    let (dispatch, mut guard) = prepare(&directory, &[], None).unwrap();
    let lock = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(directory.join(".cba-log-cleanup.lock"))
        .unwrap();
    lock.lock().unwrap();
    tracing::dispatcher::with_default(&dispatch, || {
        for _ in 0..30 {
            tracing::info!(target: "codebase_agent::tests", event = "contended_exit");
        }
    });
    let start = Instant::now();
    guard.shutdown();
    assert!(start.elapsed() < Duration::from_secs(4));
    let health = guard.health();
    assert_eq!(
        health.dropped + health.contention_dropped + health.written,
        30
    );
    assert!(health.dropped > 0);
    assert!(health.contention_dropped > 0);
    assert!(!health.shutdown_timeout);
    drop(lock);
    drop(dispatch);
    drop(guard);
    fs::remove_dir_all(directory).unwrap();
}

#[test]
fn warn_and_error_filters_keep_info_span_identity_and_suppress_lower_events() {
    for filter in [
        "codebase_agent=warn",
        "codebase_agent=error",
        "codebase_agent=off,codebase_agent::tests=error",
    ] {
        let directory = temporary();
        let (dispatch, mut guard) = prepare(&directory, &[], Some(filter)).unwrap();
        tracing::dispatcher::with_default(&dispatch, || {
            let operation = tracing::info_span!(target: "codebase_agent::application", "operation", operation_id = "original-operation");
            let _operation = operation.enter();
            let turn = tracing::info_span!(target: "codebase_agent::agent", "turn", thread_id = "thread-1", session_id = "session-1", turn_id = 7u64, attempt = 2u64);
            let _turn = turn.enter();
            tracing::info!(target: "codebase_agent::tests", event = "not_visible");
            tracing::error!(target: "codebase_agent::tests", event = "visible_failure", reason = "safe_reason");
            tracing::error!(target: "third_party", event = "SECRET", reason = "SECRET");
        });
        guard.shutdown();
        let text = contents(&directory);
        assert!(!text.contains("not_visible"));
        assert!(!text.contains("SECRET"));
        let event: Value = serde_json::from_str(text.trim()).unwrap();
        assert_eq!(event["fields"]["operation_id"], "original-operation");
        assert_eq!(event["fields"]["thread_id"], "thread-1");
        assert_eq!(event["fields"]["session_id"], "session-1");
        assert_eq!(event["fields"]["turn_id"], 7);
        assert_eq!(event["fields"]["attempt"], 2);
        drop(dispatch);
        drop(guard);
        fs::remove_dir_all(directory).unwrap();
    }
}
