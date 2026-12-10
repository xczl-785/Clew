//! Exercise real JSONL output with deterministic models and gated workers.
mod support;
use clew::*;
use std::{
    collections::VecDeque,
    fs,
    sync::{Arc, mpsc},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use support::ScriptedModel;

struct GatedTools {
    started: tokio::sync::mpsc::UnboundedSender<()>,
    gates: VecDeque<mpsc::Receiver<()>>,
}
impl ToolExecutor for GatedTools {
    fn concurrency(&self, _: &str) -> ToolConcurrency {
        ToolConcurrency::Shared
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        let gate = self.gates.pop_front().unwrap();
        let started = self.started.clone();
        Box::new(move |_| {
            started.send(()).unwrap();
            gate.recv().unwrap();
            ToolResult::success("PRIVATE_TOOL_OUTPUT")
        })
    }
}
struct PendingModel(Arc<tokio::sync::Notify>);
impl Model for PendingModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.notify_one();
        std::future::pending().await
    }
}
struct Summary;
impl Compactor for Summary {
    async fn compact(&mut self, _: &ModelRequest) -> Result<String, CompactionError> {
        Ok("PRIVATE_SUMMARY".to_owned())
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn core_events_preserve_scope_across_retry_compaction_and_late_workers() {
    let root = std::env::temp_dir().join(format!(
        "core-logging-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::create_dir_all(root.join("repo")).unwrap();
    let repository = RepositoryBinding::new(root.join("repo")).unwrap();
    let mut guard =
        logging::initialize(&root.join("logs"), &[root.join("repo")], Some("clew=debug")).unwrap();
    let limits = AgentLimits::new(2, 1024 * 1024).unwrap();
    let store =
        JsonlThreadStore::create(root.join("retry.jsonl"), "retry-thread", &repository).unwrap();
    let model = ScriptedModel::from_results([
        Err(
            ModelError::new(ModelErrorKind::RateLimited, "PRIVATE_DIAGNOSTIC")
                .with_facts(ModelFailureFacts::HttpStatus(429)),
        ),
        Ok(ModelResponse::final_text("PRIVATE_ANSWER")),
    ]);
    let mut retry = Agent::new(
        model,
        limits,
        SessionIdentity::new("retry-thread", "retry-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(5)).unwrap(),
    )
    .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
    .unwrap();
    retry.run_turn("PRIVATE_QUESTION").await.unwrap();

    let notify = Arc::new(tokio::sync::Notify::new());
    let cancel = TurnCancellation::new();
    let mut pending = Agent::new(
        PendingModel(notify.clone()),
        limits,
        SessionIdentity::new("pending-thread", "pending-session").unwrap(),
    );
    let cancellation = async {
        notify.notified().await;
        cancel.cancel();
    };
    let (result, _) = tokio::join!(
        pending.run_turn_with_cancellation("PRIVATE_PENDING", &cancel),
        cancellation
    );
    assert!(matches!(result, Err(TurnError::Cancelled)));

    let (started, mut started_rx) = tokio::sync::mpsc::unbounded_channel();
    let (release_a, gate_a) = mpsc::channel();
    let (release_b, gate_b) = mpsc::channel();
    let tools = GatedTools {
        started,
        gates: VecDeque::from([gate_a, gate_b]),
    };
    let model = ScriptedModel::from_responses([ModelResponse::tool_calls([
        ToolCallIntent::new(
            ProviderCallId::new("PRIVATE_PROVIDER_A"),
            "PRIVATE_TOOL_NAME",
            "PRIVATE_ARGUMENT_A",
        ),
        ToolCallIntent::new(
            ProviderCallId::new("PRIVATE_PROVIDER_B"),
            "PRIVATE_TOOL_NAME",
            "PRIVATE_ARGUMENT_B",
        ),
    ])
    .unwrap()]);
    let runtime = ToolExecutionRuntime::new(2);
    let mut old = Agent::with_tool_executor(
        model,
        tools,
        limits,
        SessionIdentity::new("old-thread", "old-session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let cancel = TurnCancellation::new();
    let cancellation = async {
        started_rx.recv().await.unwrap();
        started_rx.recv().await.unwrap();
        cancel.cancel();
    };
    let (result, _) = tokio::join!(
        old.run_turn_with_cancellation("PRIVATE_CANCEL", &cancel),
        cancellation
    );
    assert!(matches!(result, Err(TurnError::Cancelled)));
    let mut new = Agent::new(
        ScriptedModel::respond_with("PRIVATE_NEW"),
        limits,
        SessionIdentity::new("new-thread", "new-session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    new.run_turn("PRIVATE_NEW_QUESTION").await.unwrap();
    release_a.send(()).unwrap();
    release_b.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while runtime.snapshot().completed < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let store = JsonlThreadStore::create(root.join("compact.jsonl"), "compact-thread", &repository)
        .unwrap();
    let mut compact = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("PRIVATE_COMPACT_CALL"),
                "PRIVATE_TOOL",
                "{}",
            )),
            ModelResponse::final_text("PRIVATE_COMPACT_ANSWER"),
        ]),
        ScriptedTool::respond_with(ToolResult::success("PRIVATE_LARGE".repeat(400))),
        AgentLimits::new(1, 10000).unwrap(),
        SessionIdentity::new("compact-thread", "compact-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_auto_compactor(Summary, 1000)
    .unwrap();
    compact.run_turn("PRIVATE_COMPACT_QUESTION").await.unwrap();
    let mut failed = Agent::new(
        ScriptedModel::fail_with(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "PRIVATE_STREAM_FAILURE",
        )),
        limits,
        SessionIdentity::new("failed-thread", "failed-session").unwrap(),
    );
    assert!(failed.run_turn("PRIVATE_FAILURE_QUESTION").await.is_err());
    let catalog = ConversationCatalog::with_data_root(
        &local_data_root::LocalDataRoot::new(root.join("app")),
        repository.clone(),
    )
    .unwrap();
    let saved = catalog.create("catalog-thread").unwrap();
    let saved_path = saved.path().to_owned();
    drop(saved);
    catalog.rename(&saved_path, "PRIVATE_TITLE").unwrap();
    {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .append(true)
            .open(&saved_path)
            .unwrap();
        file.write_all(b"{\"PRIVATE_PARTIAL\":").unwrap();
    }
    drop(JsonlThreadStore::open(&saved_path).unwrap());
    catalog.delete(&saved_path, None).unwrap();
    assert!(catalog.delete(&saved_path, None).is_err());
    assert!(JsonlThreadStore::open(root.join("PRIVATE_MISSING_FILE")).is_err());
    drop((retry, compact));
    guard.shutdown();
    let text = log_text(&root.join("logs"));
    assert!(!text.contains("PRIVATE_"), "private payload entered logs");
    let records: Vec<serde_json::Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let diagnostic_only = [
        "call_allocated",
        "tool_queued",
        "context_tokens_measured",
        "request_baseline_rebuilt",
    ];
    for record in &records {
        if diagnostic_only.contains(&record["fields"]["event"].as_str().unwrap_or("")) {
            assert_eq!(record["level"], "DEBUG");
        } else {
            assert!(["INFO", "WARN", "ERROR"].contains(&record["level"].as_str().unwrap()));
        }
    }
    assert!(
        records
            .iter()
            .any(|record| record["fields"]["event"] == "tool_queued"
                && record["fields"]["capacity"] == 2
                && record["fields"]["count"] == 2)
    );
    let fields: Vec<_> = records.iter().map(|r| &r["fields"]).collect();
    let event = |name: &str| {
        fields
            .iter()
            .copied()
            .filter(|f| f["event"] == name)
            .collect::<Vec<_>>()
    };
    let retries = event("model_retry_scheduled");
    assert_eq!(retries.len(), 1);
    assert_eq!(retries[0]["session_id"], "retry-session");
    assert_eq!(retries[0]["step_id"], 1);
    assert!(
        event("request_attempt_started")
            .iter()
            .any(|f| f["attempt"] == 2 && f["session_id"] == "retry-session")
    );
    assert!(
        event("request_attempt_finished")
            .iter()
            .any(|f| f["result"] == "wait_aborted" && f["session_id"] == "pending-session")
    );
    assert!(
        event("model_transport_failure")
            .iter()
            .any(|f| f["status_code"] == 429)
    );
    let late = event("tool_late_completion");
    assert_eq!(late.len(), 2);
    for field in &late {
        assert_eq!(field["thread_id"], "old-thread");
        assert_eq!(field["session_id"], "old-session");
        assert_eq!(field["turn_id"], 1);
        assert_eq!(field["step_id"], 1);
        assert!(field["call_id"].as_u64().is_some());
    }
    assert_ne!(late[0]["call_id"], late[1]["call_id"]);
    assert!(!event("history_committed").is_empty());
    let completed = event("compaction_succeeded");
    assert_eq!(completed.len(), 1);
    let rebuilt = event("request_baseline_rebuilt");
    assert_eq!(rebuilt.len(), 1);
    let checkpoint = completed[0]["checkpoint_sequence"].as_u64().unwrap();
    assert_eq!(rebuilt[0]["checkpoint_sequence"].as_u64(), Some(checkpoint));
    assert_eq!(rebuilt[0]["session_id"], completed[0]["session_id"]);
    assert_eq!(event("turn_cancelled").len(), 2);
    assert_eq!(event("turn_failed").len(), 1);
    assert!(
        event("model_attempt_failure")
            .iter()
            .any(|f| f["reason"] == "missing_terminal_event")
    );
    assert_eq!(event("thread_tail_repaired").len(), 1);
    assert!(
        event("thread_open_finished")
            .iter()
            .any(|f| f["reason"] == "not_found")
    );
    let operations = event("conversation_operation_finished");
    assert_eq!(operations.len(), 4);
    assert!(operations.iter().all(|f| f["operation_id"].is_string()));
    assert!(
        operations
            .iter()
            .any(|f| f["stage"] == "delete" && f["result"] == "failure")
    );
    drop(guard);
    fs::remove_dir_all(root).unwrap();
}
fn log_text(directory: &std::path::Path) -> String {
    fs::read_dir(directory)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "jsonl"))
        .filter_map(|entry| fs::read_to_string(entry.path()).ok())
        .collect::<Vec<_>>()
        .join("")
}
