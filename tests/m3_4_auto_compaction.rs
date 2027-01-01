use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use clew::{
    Agent, AgentLimits, CompactionError, CompactionFailureReason, Compactor, HistoryEntry,
    JsonlThreadStore, ModelCompactor, ModelRequest, ModelResponse, ProviderCallId,
    RepositoryBinding, ScriptedTool, SessionIdentity, ToolCallIntent, ToolResult, TraceEvent,
    TurnError,
};

#[path = "fixtures/mcp/http.rs"]
mod http;
mod support;
use clew::{
    Model, ModelError, ModelErrorKind, ModelRequestTiming, ModelRetryPolicy, TurnCancellation,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
use support::ScriptedModel;

fn retrying_agent<C: Compactor>(
    case: &TemporaryCase,
    compactor: C,
    deadline: Duration,
) -> Agent<ScriptedModel, ScriptedTool, C> {
    Agent::with_tool_executor(
        ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("done")]),
        ScriptedTool::respond_with(ToolResult::success("tool output")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("retry-session"),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(create_thread(case))
    .unwrap()
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_millis(100), deadline).unwrap(),
    )
    .with_model_retry_policy(ModelRetryPolicy::new(3, Duration::from_secs(1)).unwrap())
    .unwrap()
}

#[tokio::test(start_paused = true)]
async fn compaction_error_classification_and_attempt_limit_are_preserved() {
    let cases = [
        (ModelError::new(ModelErrorKind::Authentication, "auth"), 1),
        (
            ModelError::new(ModelErrorKind::RequestRejected, "rejected"),
            1,
        ),
        (
            ModelError::transient(ModelErrorKind::InvalidResponse, "invalid"),
            1,
        ),
        (
            ModelError::new(ModelErrorKind::Unavailable, "unclassified"),
            1,
        ),
        (
            ModelError::new(ModelErrorKind::DeadlineExceeded, "permanent timeout"),
            1,
        ),
        (ModelError::new(ModelErrorKind::RateLimited, "limited"), 3),
        (
            ModelError::transient(ModelErrorKind::Unavailable, "temporary"),
            3,
        ),
        (
            ModelError::transient(ModelErrorKind::DeadlineExceeded, "transport timeout"),
            3,
        ),
    ];
    for (error, expected_attempts) in cases {
        let case = TemporaryCase::new("classification");
        let model = ScriptedModel::from_results((0..4).map(|_| Err(error.clone())));
        let mut agent = retrying_agent(&case, ModelCompactor::new(model), Duration::from_secs(20));
        assert_eq!(
            agent.run_turn("question").await,
            Err(TurnError::CompactionFailed {
                error: CompactionError::Model(error)
            })
        );
        let (model, tool, _, compactor) = agent.into_components();
        assert_eq!(
            compactor.into_model().received_requests().len(),
            expected_attempts
        );
        assert_eq!(model.received_requests().len(), 1);
        assert_eq!(tool.received_invocations().len(), 1);
        let log = fs::read_to_string(case.thread_log()).unwrap();
        assert!(!log.contains("compaction_checkpoint"));
        assert!(log.contains(r#""event":"turn_failed""#));
    }
}

#[tokio::test]
async fn responses_output_limit_compaction_records_receipt_without_checkpoint() {
    use clew::{
        ConfiguredModel, ConfiguredModelConfig, ModelAuth, ModelErrorReason, ModelProtocol,
        TokenUsage, usage::UsageModelIdentity,
    };
    use serde_json::json;

    let peer = http::Server::listen(|request| {
        assert_eq!(request.method, "POST");
        assert!(request.path.ends_with("/responses"));
        assert!(request.body.get("tools").is_none());
        let item = json!({"type":"message","id":"m","role":"assistant","status":"incomplete",
            "content":[{"type":"output_text","text":"unaccepted partial summary"}]});
        let done = json!({"type":"response.output_item.done","output_index":0,"item":item});
        let terminal = json!({"type":"response.incomplete","response":{"id":"r","status":"incomplete",
            "output":[item],"incomplete_details":{"reason":"max_output_tokens"},
            "usage":{"input_tokens":42,"output_tokens":128}}});
        http::Reply::sse(format!("data: {done}\n\ndata: {terminal}\n\n"))
    })
    .await;
    let compactor = ModelCompactor::new(ConfiguredModel::new(
        ConfiguredModelConfig::new(
            "fixture-summary",
            peer.url("/v1"),
            ModelAuth::None,
            Duration::from_secs(2),
            Duration::from_secs(3),
            128,
            json!({}),
        )
        .unwrap()
        .with_protocol(ModelProtocol::Responses),
    ))
    .with_usage_model_identity(UsageModelIdentity {
        service: "fixture".into(),
        model: "fixture-summary".into(),
    });
    let case = TemporaryCase::new("metered-output-limit");
    let mut agent = retrying_agent(&case, compactor, Duration::from_secs(10));
    let Err(TurnError::CompactionFailed {
        error: CompactionError::Model(error),
    }) = agent.run_turn("question").await
    else {
        panic!("truncated summary must fail compaction");
    };
    assert_eq!(error.reason(), Some(ModelErrorReason::OutputLimitReached));
    assert_eq!(error.usage(), Some(&TokenUsage::new(42, 128)));

    let (model, tool, history, _) = agent.into_components();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(tool.received_invocations().len(), 1);
    assert_eq!(peer.requests().len(), 1);
    let log = fs::read_to_string(case.thread_log()).unwrap();
    let receipts: Vec<_> = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|record| record["event"] == "compaction_usage_recorded")
        .collect();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0]["sample"]["input_tokens"], 42);
    assert_eq!(receipts[0]["sample"]["output_tokens"], 128);
    assert_eq!(receipts[0]["sample"]["model"]["model"], "fixture-summary");
    assert_eq!(receipts[0]["context"]["attempt"], 1);
    assert!(!log.contains("compaction_checkpoint"));
    assert!(!log.contains("unaccepted partial summary"));
    let cold = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(cold.restored_history().entries(), history.entries());
}

#[tokio::test]
async fn real_wire_context_limit_recovers_once_without_admitting_partial_output() {
    use clew::{
        AnthropicModelConfig, ConfiguredModelConfig, ModelAuth, ModelProtocol, ProductionModel,
        ProductionModelConfig,
    };
    use serde_json::{Value, json};

    for protocol in ["chat", "responses", "responses-incomplete", "anthropic"] {
        let n = Arc::new(AtomicUsize::new(0));
        let seen = Arc::clone(&n);
        let peer = http::Server::listen(move |request| {
            let step = seen.fetch_add(1, Ordering::SeqCst);
            let text = match step {
                0 => "historic context ".repeat(400),
                1 => "discarded intermediate generation".to_owned(),
                2 => "recovered answer".to_owned(),
                _ => panic!("unexpected repeated model request"),
            };
            let events: Vec<Value> = match protocol {
                "chat" => {
                    assert!(request.path.ends_with("/chat/completions"));
                    let reason = if step == 1 { "context_length_exceeded" } else { "stop" };
                    vec![json!({"choices":[{"index":0,"delta":{"role":"assistant","content":text},"finish_reason":reason}],
                        "usage":{"prompt_tokens":42,"completion_tokens":24}})]
                }
                "responses" | "responses-incomplete" => {
                    assert!(request.path.ends_with("/responses"));
                    if step == 1 && protocol == "responses-incomplete" {
                        let item = json!({"type":"message","id":"partial","role":"assistant","status":"incomplete","content":[{"type":"output_text","text":text}]});
                        let tool = json!({"type":"function_call","id":"tool","call_id":"discarded-incomplete-call","name":"read_file","status":"incomplete","arguments":"{\"path\":"});
                        vec![
                            json!({"type":"response.output_item.done","output_index":0,"item":item}),
                            json!({"type":"response.output_item.done","output_index":1,"item":tool}),
                            json!({"type":"response.incomplete","response":{"id":"fixture-response","status":"incomplete","output":[item,tool],"incomplete_details":{"reason":"model_context_window_exceeded"},"usage":{"input_tokens":42,"output_tokens":24}}}),
                        ]
                    } else if step == 1 {
                        // The service explicitly refused the input before output.
                        vec![json!({"type":"error","code":"context_length_exceeded"})]
                    } else {
                        vec![json!({"type":"response.completed","response":{"id":"fixture-response","status":"completed",
                            "output":[{"type":"message","id":"fixture-message","role":"assistant","content":[{"type":"output_text","text":text}]}],
                            "usage":{"input_tokens":42,"output_tokens":24}}})]
                    }
                }
                "anthropic" => {
                    assert!(request.path.ends_with("/messages"));
                    let reason = if step == 1 { "model_context_window_exceeded" } else { "end_turn" };
                    vec![
                        json!({"type":"message_start","message":{"id":"fixture-message","type":"message","role":"assistant","content":[],
                            "stop_reason":null,"usage":{"input_tokens":42,"output_tokens":0}}}),
                        json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":text}}),
                        json!({"type":"content_block_stop","index":0}),
                        json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":24}}),
                        json!({"type":"message_stop"}),
                    ]
                }
                _ => unreachable!(),
            };
            http::Reply::sse(events.iter().map(|event| format!("data: {event}\n\n")).collect())
        })
        .await;
        let config = if protocol == "anthropic" {
            ProductionModelConfig::Anthropic(
                AnthropicModelConfig::custom(
                    "fixture-model".into(),
                    ModelAuth::None,
                    1024,
                    Duration::from_secs(2),
                    Duration::from_secs(3),
                    &peer.url("/v1"),
                )
                .unwrap(),
            )
        } else {
            let protocol = if protocol == "chat" {
                ModelProtocol::ChatCompletions
            } else {
                ModelProtocol::Responses
            };
            ProductionModelConfig::Custom(
                ConfiguredModelConfig::new(
                    "fixture-model",
                    peer.url("/v1"),
                    ModelAuth::None,
                    Duration::from_secs(2),
                    Duration::from_secs(3),
                    1024,
                    json!({}),
                )
                .unwrap()
                .with_protocol(protocol),
            )
        };
        let case = TemporaryCase::new(protocol);
        let mut agent = Agent::with_tool_executor(
            ProductionModel::new(config),
            ScriptedTool::respond_with(ToolResult::success("must not execute")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            identity("wire-overflow"),
        )
        .with_auto_compactor(
            ModelCompactor::new(ScriptedModel::respond_with("compact history")),
            900_000,
        )
        .unwrap()
        .with_thread_store(create_thread(&case))
        .unwrap();
        agent.run_turn("seed history").await.unwrap();
        let result = agent.run_turn("recover context").await.unwrap();
        assert_eq!(result.content(), "recovered answer", "{protocol}");
        let (_, tools, history, compactor) = agent.into_components();
        assert!(tools.received_invocations().is_empty(), "{protocol}");
        assert_eq!(
            compactor.into_model().received_requests().len(),
            1,
            "{protocol}"
        );
        assert_eq!(peer.requests().len(), 3, "{protocol}");
        let log = fs::read_to_string(case.thread_log()).unwrap();
        assert!(
            !log.contains("discarded intermediate generation"),
            "{protocol}"
        );
        assert!(!log.contains("discarded-incomplete-call"), "{protocol}");
        assert_eq!(
            log.matches(r#""event":"input_compaction_checkpoint""#)
                .count(),
            1,
            "{protocol}"
        );
        assert_eq!(
            log.matches(r#""event":"model_usage_recorded""#).count(),
            if protocol == "responses" { 2 } else { 3 },
            "{protocol}"
        );
        let restored = JsonlThreadStore::open(case.thread_log()).unwrap();
        assert_eq!(restored.restored_history().entries(), history.entries());
    }
}

#[tokio::test(start_paused = true)]
async fn invalid_compaction_candidates_are_not_retried() {
    for response in [
        tool_call(),
        ModelResponse::final_text("  "),
        ModelResponse::final_text("x".repeat(20_000)),
    ] {
        let case = TemporaryCase::new("invalid-candidate");
        let compactor = ModelCompactor::new(ScriptedModel::from_responses([
            response,
            ModelResponse::final_text("must not be requested"),
        ]));
        let mut agent = retrying_agent(&case, compactor, Duration::from_secs(20));
        assert!(agent.run_turn("question").await.is_err());
        assert_eq!(
            agent
                .into_components()
                .3
                .into_model()
                .received_requests()
                .len(),
            1
        );
        assert!(
            !fs::read_to_string(case.thread_log())
                .unwrap()
                .contains(r#""event":"input_compaction_checkpoint""#)
        );
    }
}

struct FailingThenPendingModel(Arc<AtomicUsize>, Arc<tokio::sync::Notify>);

impl Model for FailingThenPendingModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
            self.1.notify_one();
            Err(ModelError::new(ModelErrorKind::RateLimited, "temporary"))
        } else {
            std::future::pending().await
        }
    }
}

#[tokio::test(start_paused = true)]
async fn compaction_each_attempt_has_its_own_deadline() {
    for (millis, expected_attempts) in [(750, 2), (1500, 2)] {
        let case = TemporaryCase::new("deadline");
        let attempts = Arc::new(AtomicUsize::new(0));
        let compactor = ModelCompactor::new(FailingThenPendingModel(
            attempts.clone(),
            Arc::new(tokio::sync::Notify::new()),
        ));
        let mut agent = retrying_agent(&case, compactor, Duration::from_millis(millis));
        let started = tokio::time::Instant::now();
        assert_eq!(
            agent.run_turn("question").await,
            Err(TurnError::CompactionFailed {
                error: CompactionError::DeadlineExceeded,
            })
        );
        assert!(started.elapsed() >= Duration::from_millis(millis + 750));
        assert_eq!(attempts.load(Ordering::SeqCst), expected_attempts);
        assert_eq!(
            agent
                .trace_records()
                .iter()
                .filter(|record| matches!(
                    record.event(),
                    TraceEvent::CompactionWaitThresholdReached { .. }
                ))
                .count(),
            1
        );
        assert!(
            !fs::read_to_string(case.thread_log())
                .unwrap()
                .contains(r#""event":"input_compaction_checkpoint""#)
        );
    }
}

#[tokio::test(start_paused = true)]
async fn cancellation_during_compaction_backoff_or_second_attempt_stops_retry() {
    for (cancel_after, expected_attempts) in [(500, 1), (1500, 2)] {
        let case = TemporaryCase::new("cancel-retry");
        let attempts = Arc::new(AtomicUsize::new(0));
        let started = Arc::new(tokio::sync::Notify::new());
        let compactor =
            ModelCompactor::new(FailingThenPendingModel(attempts.clone(), started.clone()));
        let mut agent = retrying_agent(&case, compactor, Duration::from_secs(20));
        let cancellation = TurnCancellation::new();
        let signal = cancellation.clone();
        let task = tokio::spawn(async move {
            let result = agent.run_turn_with_cancellation("question", &signal).await;
            (result, agent)
        });
        // Start the request before advancing its virtual clock.
        started.notified().await;
        assert_eq!(attempts.load(Ordering::SeqCst), 1);
        tokio::time::advance(Duration::from_millis(cancel_after)).await;
        tokio::task::yield_now().await;
        cancellation.cancel();
        let (result, agent) = task.await.unwrap();
        assert_eq!(result, Err(TurnError::Cancelled));
        assert_eq!(attempts.load(Ordering::SeqCst), expected_attempts);
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::CompactionFailed { .. }))
        );
        drop(agent);
        let log = fs::read_to_string(case.thread_log()).unwrap();
        assert!(log.contains(r#""event":"function_call_output""#));
        assert!(log.contains(r#""event":"turn_cancelled""#));
        assert!(!log.contains("compaction_checkpoint"));
    }
}

#[tokio::test(start_paused = true)]
async fn transient_compaction_requests_retry_without_replaying_tools_or_checkpoint() {
    use clew::{ModelError, ModelErrorKind, ModelRequestTiming, ModelRetryPolicy};
    use std::time::Duration;

    let case = TemporaryCase::new("retry-success");
    let compactor = ModelCompactor::new(ScriptedModel::from_results([
        Err(ModelError::new(
            ModelErrorKind::RateLimited,
            "private diagnostic",
        )),
        Err(ModelError::transient(
            ModelErrorKind::Unavailable,
            "private transport",
        )),
        Ok(ModelResponse::final_text("replacement")),
    ]));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("done")]),
        ScriptedTool::respond_with(ToolResult::success("tool output")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("retry-session"),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(create_thread(&case))
    .unwrap()
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_millis(500), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(ModelRetryPolicy::new(3, Duration::from_secs(1)).unwrap())
    .unwrap();

    assert_eq!(agent.run_turn("question").await.unwrap().content(), "done");
    let trace = format!("{:?}", agent.trace_records());
    assert!(!trace.contains("private diagnostic"));
    assert!(!trace.contains("private transport"));
    let (model, tool, _, compactor) = agent.into_components();
    let compaction_model = compactor.into_model();
    let requests = compaction_model.received_requests();
    assert_eq!(requests.len(), 3);
    assert!(requests.windows(2).all(|pair| pair[0] == pair[1]));
    assert_eq!(tool.received_invocations().len(), 1);
    assert_eq!(model.received_requests().len(), 2);
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(
        log.matches(r#""event":"input_compaction_checkpoint""#)
            .count(),
        1
    );
    assert_eq!(
        JsonlThreadStore::open(case.thread_log())
            .unwrap()
            .history_len(),
        3
    );
}

struct TemporaryCase {
    root: PathBuf,
}

struct CancelOnSummaryValidation {
    model: ScriptedModel,
    cancellation: TurnCancellation,
}

impl Model for CancelOnSummaryValidation {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.model.sample(request).await
    }

    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        if matches!(
            request.history().first(),
            Some(HistoryEntry::CompactionSummary(_))
        ) {
            self.cancellation.cancel();
            Some(1)
        } else {
            Some(100)
        }
    }
}

#[tokio::test]
async fn cancellation_during_candidate_validation_prevents_checkpoint_commit() {
    let case = TemporaryCase::new("cancel-validation");
    let cancellation = TurnCancellation::new();
    let mut agent = Agent::with_tool_executor(
        CancelOnSummaryValidation {
            model: ScriptedModel::from_responses([tool_call()]),
            cancellation: cancellation.clone(),
        },
        ScriptedTool::respond_with(ToolResult::success("tool output")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("cancel-validation"),
    )
    .with_auto_compactor(
        ModelCompactor::new(ScriptedModel::respond_with("replacement")),
        1,
    )
    .unwrap()
    .with_thread_store(create_thread(&case))
    .unwrap();
    assert_eq!(
        agent
            .run_turn_with_cancellation("question", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    );
    assert_eq!(
        agent
            .into_components()
            .3
            .into_model()
            .received_requests()
            .len(),
        1
    );
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains(r#""event":"turn_cancelled""#));
    assert!(!log.contains("compaction_checkpoint"));
}

struct CancelAfterCheckpoint(TurnCancellation);

impl clew::RunObserver for CancelAfterCheckpoint {
    fn observe(
        &mut self,
        observation: &clew::RunObservation,
    ) -> Result<(), clew::ObservationDeliveryError> {
        if matches!(observation, clew::RunObservation::Trace(record) if matches!(record.event(), TraceEvent::CompactionSucceeded { .. }))
        {
            self.0.cancel();
        }
        Ok(())
    }
}

#[tokio::test]
async fn cancellation_after_checkpoint_keeps_the_summary_and_does_not_sample_next_step() {
    let case = TemporaryCase::new("cancel-after-checkpoint");
    let cancellation = TurnCancellation::new();
    let mut agent = retrying_agent(
        &case,
        ModelCompactor::new(ScriptedModel::respond_with("replacement")),
        Duration::from_secs(20),
    )
    .with_run_observer(CancelAfterCheckpoint(cancellation.clone()));
    assert_eq!(
        agent
            .run_turn_with_cancellation("question", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    );
    let (model, _, history, compactor) = agent.into_components();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(compactor.into_model().received_requests().len(), 1);
    assert_eq!(
        history.entries(),
        &[
            HistoryEntry::CompactionSummary("replacement".to_owned()),
            HistoryEntry::UserMessage("question".to_owned()),
        ]
    );
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert_eq!(
        log.matches(r#""event":"input_compaction_checkpoint""#)
            .count(),
        1
    );
    assert!(log.contains(r#""event":"turn_cancelled""#));
    assert_eq!(
        JsonlThreadStore::open(case.thread_log())
            .unwrap()
            .history_len(),
        2
    );
}

impl TemporaryCase {
    fn new(name: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("clew-m3-4-{name}-{}-{unique}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    fn repository(&self) -> PathBuf {
        self.root.join("repository")
    }

    fn thread_log(&self) -> PathBuf {
        self.root.join("thread.jsonl")
    }
}

impl Drop for TemporaryCase {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn create_thread(case: &TemporaryCase) -> JsonlThreadStore {
    fs::create_dir_all(case.repository()).unwrap();
    fs::write(case.repository().join("main.rs"), "fn main() {}\n").unwrap();
    let repository = RepositoryBinding::new(case.repository()).unwrap();
    JsonlThreadStore::create(case.thread_log(), "thread-alpha", &repository).unwrap()
}

fn identity(value: &str) -> SessionIdentity {
    SessionIdentity::new("thread-alpha", value).unwrap()
}

fn tool_call() -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new("provider-call-1"),
        "read_file",
        r#"{"path":"main.rs"}"#,
    ))
}

struct ScriptedCompactor {
    results: VecDeque<Result<String, CompactionError>>,
    request_sizes: Vec<usize>,
}

impl ScriptedCompactor {
    fn from_results(results: impl IntoIterator<Item = Result<String, CompactionError>>) -> Self {
        Self {
            results: results.into_iter().collect(),
            request_sizes: Vec::new(),
        }
    }
}

impl Compactor for ScriptedCompactor {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        self.request_sizes.push(request.encoded_size_bytes());
        self.results
            .pop_front()
            .unwrap_or_else(|| Err(CompactionError::Failed("no scripted result".to_owned())))
    }
}

#[tokio::test]
async fn model_compactor_uses_current_context_without_exposing_tools() {
    let model = ScriptedModel::from_responses([ModelResponse::final_text("real summary")]);
    let compactor = ModelCompactor::new(model);
    let case = TemporaryCase::new("model-compactor");
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("done")]),
        ScriptedTool::respond_with(ToolResult::success("tool output")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("session-one"),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(create_thread(&case))
    .unwrap();

    agent.run_turn("question").await.unwrap();

    let (_, _, _, compactor) = agent.into_components();
    let model = compactor.into_model();
    let requests = model.received_requests();
    assert_eq!(requests.len(), 1);
    assert!(requests[0].tools().is_empty());
    assert!(matches!(
        requests[0].history().last(),
        Some(HistoryEntry::UserMessage(content))
            if content.starts_with("This is host context maintenance, not a user message")
    ));
}

#[tokio::test]
async fn model_compactor_rejects_tool_calls_as_a_failed_compaction_request() {
    let model = ScriptedModel::from_responses([tool_call()]);
    let compactor = ModelCompactor::new(model);
    let case = TemporaryCase::new("model-compactor-tool-call");
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("unused")]),
        ScriptedTool::respond_with(ToolResult::success("tool output")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("session-one"),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(create_thread(&case))
    .unwrap();

    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::CompactionFailed { .. })
    ));
    assert!(
        !fs::read_to_string(case.thread_log())
            .unwrap()
            .contains(r#""event":"input_compaction_checkpoint""#)
    );
}

fn agent_with_compactor(
    case: &TemporaryCase,
    compactor: ScriptedCompactor,
    max_request_bytes: usize,
) -> Agent<ScriptedModel, ScriptedTool, ScriptedCompactor> {
    Agent::with_tool_executor(
        ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("done")]),
        ScriptedTool::respond_with(ToolResult::success("tool output")),
        AgentLimits::new(1, max_request_bytes).unwrap(),
        identity("session-one"),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(create_thread(case))
    .unwrap()
}

#[tokio::test]
async fn tool_follow_up_is_compacted_persisted_and_sampled_in_the_same_turn() {
    let case = TemporaryCase::new("success");
    let compactor = ScriptedCompactor::from_results([Ok("replacement history".to_owned())]);
    let mut agent = agent_with_compactor(&case, compactor, 1024 * 1024);

    assert_eq!(agent.run_turn("question").await.unwrap().content(), "done");
    let events = agent
        .trace_records()
        .iter()
        .map(|record| record.event())
        .collect::<Vec<_>>();
    let started = events
        .iter()
        .position(|event| matches!(event, TraceEvent::CompactionStarted { .. }))
        .unwrap();
    let succeeded = events
        .iter()
        .position(|event| {
            matches!(
                event,
                TraceEvent::CompactionSucceeded {
                    checkpoint_sequence: 6,
                    ..
                }
            )
        })
        .unwrap();
    let continued = events
        .iter()
        .rposition(|event| matches!(event, TraceEvent::ModelRequested { .. }))
        .unwrap();
    assert!(started < succeeded && succeeded < continued);
    let (model, tool, _, compactor) = agent.into_components();
    assert_eq!(tool.received_invocations().len(), 1);
    assert_eq!(compactor.request_sizes.len(), 1);
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(
        model.received_requests()[1].history(),
        &[
            HistoryEntry::CompactionSummary("replacement history".to_owned()),
            HistoryEntry::UserMessage("question".to_owned()),
        ]
    );

    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains(r#""event":"function_call_output""#));
    assert!(log.contains(r#""event":"input_compaction_checkpoint""#));
    assert!(log.contains(r#""event":"turn_completed""#));

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(recovered.history_len(), 3);
}

#[tokio::test]
async fn compactor_failure_ends_the_turn_without_installing_a_checkpoint() {
    let case = TemporaryCase::new("failure");
    let compactor = ScriptedCompactor::from_results([Err(CompactionError::Failed(
        "scripted failure".to_owned(),
    ))]);
    let mut agent = agent_with_compactor(&case, compactor, 1024 * 1024);

    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::CompactionFailed { .. })
    ));
    assert!(agent.trace_records().iter().any(|record| matches!(
        record.event(),
        TraceEvent::CompactionFailed {
            reason: CompactionFailureReason::RequestFailed,
            after_tokens: None,
            after_bytes: None,
            ..
        }
    )));
    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains(r#""event":"function_call_output""#));
    assert!(!log.contains("compaction_checkpoint"));
    assert!(log.contains(r#""kind":"compaction""#));
}

#[tokio::test]
async fn ineffective_replacement_is_rejected_without_repeated_compaction() {
    let case = TemporaryCase::new("ineffective");
    let compactor = ScriptedCompactor::from_results([Ok("x".repeat(20_000))]);
    let mut agent = agent_with_compactor(&case, compactor, 1024 * 1024);

    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::IneffectiveCompaction { .. })
    ));
    let (_, _, _, compactor) = agent.into_components();
    assert_eq!(compactor.request_sizes.len(), 1);
}

#[tokio::test]
async fn smaller_replacement_that_still_exceeds_the_hard_limit_terminates_once() {
    let case = TemporaryCase::new("still-too-large");
    // Leave room for the initial prompt but not the 2,000-byte replacement summary.
    let limit_bytes = ModelRequest::new(
        include_str!("../src/prompts/coding.md").to_owned(),
        vec![HistoryEntry::UserMessage("question".to_owned())],
        Vec::new(),
    )
    .encoded_size_bytes()
        + 1024;
    let large_output = "o".repeat(20_000);
    let model = ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("unused")]);
    let tool = ScriptedTool::respond_with(ToolResult::success(large_output));
    let compactor = ScriptedCompactor::from_results([Ok("s".repeat(2_000))]);
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, limit_bytes).unwrap(),
        identity("session-one"),
    )
    .with_auto_compactor(compactor, 1)
    .unwrap()
    .with_thread_store(create_thread(&case))
    .unwrap();

    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::ContextLimitExceededAfterCompaction { .. })
    ));
    let (model, _, _, compactor) = agent.into_components();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(compactor.request_sizes.len(), 1);
}

#[tokio::test]
async fn stop_with_a_selected_tool_window_never_installs_a_checkpoint_or_restores_execution() {
    struct WaitingSummary {
        began: Option<Arc<tokio::sync::Notify>>,
    }
    impl Compactor for WaitingSummary {
        async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
            assert!(request.history().iter().any(
                |entry| matches!(entry, HistoryEntry::AssistantMessage(text) if text.starts_with("old exchange"))
            ));
            // A selected optional tail now also enters the summary source, so
            // fallback to summary-only cannot silently discard an unseen result.
            assert!(request.history().iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.content() == "closed protected result")));
            if let Some(began) = &self.began {
                began.notify_one();
                std::future::pending::<Result<String, CompactionError>>().await
            } else {
                Ok("compact summary".to_owned())
            }
        }
    }
    // Identical control run proves the window actually fits and is selected.
    // The second run cancels while that same window is still only a candidate.
    for cancel in [false, true] {
        let case = TemporaryCase::new("stop-selected-window");
        let began = Arc::new(tokio::sync::Notify::new());
        let mut agent = Agent::with_tool_executor(
            ScriptedModel::from_responses([
                ModelResponse::final_text(format!(
                    "old exchange {}",
                    "sufficient old context ".repeat(800)
                )),
                tool_call(),
                ModelResponse::final_text("continued"),
            ]),
            ScriptedTool::respond_with(ToolResult::success("closed protected result")),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            identity("stop-selected-window-writer"),
        )
        .with_auto_compactor(
            WaitingSummary {
                began: cancel.then(|| began.clone()),
            },
            4096,
        )
        .unwrap()
        .with_thread_store(create_thread(&case))
        .unwrap();
        agent.run_turn("earlier user input").await.unwrap();
        if cancel {
            let token = TurnCancellation::new();
            let stop = async {
                began.notified().await;
                token.cancel();
            };
            let (outcome, ()) =
                tokio::join!(agent.run_turn_with_cancellation("continue", &token), stop);
            assert_eq!(outcome, Err(TurnError::Cancelled));
        } else {
            assert_eq!(
                agent.run_turn("continue").await.unwrap().content(),
                "continued"
            );
        }
        let (model, tools, _, _) = agent.into_components();
        assert_eq!(tools.received_invocations().len(), 1);
        assert_eq!(model.received_requests().len(), if cancel { 2 } else { 3 });
        let contents = fs::read_to_string(case.thread_log()).unwrap();
        if cancel {
            assert!(!contents.contains("compaction_checkpoint"));
            assert!(contents.contains("turn_cancelled"));
        } else {
            assert!(contents.contains("compaction_checkpoint"));
            let replacement = model.received_requests()[2].history();
            assert!(
                replacement
                    .iter()
                    .any(|entry| matches!(entry, HistoryEntry::CompactionSummary(_)))
            );
            assert!(replacement.iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.content() == "closed protected result")), "the control must retain the selected tool window in the installed replacement");
        }
        let cold = JsonlThreadStore::open(case.thread_log()).unwrap();
        assert_eq!(cold.restored_history().entries().iter().filter(|entry| {
            matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.content() == "closed protected result")
        }).count(), 1);
    }
}
