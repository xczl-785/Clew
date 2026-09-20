use std::collections::VecDeque;
use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, CompactionError, CompactionFailureReason, Compactor, HistoryEntry,
    JsonlThreadStore, ModelCompactor, ModelRequest, ModelResponse, ProviderCallId,
    RepositoryBinding, ScriptedTool, SessionIdentity, ToolCallIntent, ToolResult, TraceEvent,
    TurnError,
};

mod support;
use support::ScriptedModel;

struct TemporaryCase {
    root: PathBuf,
}

impl TemporaryCase {
    fn new(name: &str) -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-m3-4-{name}-{}-{unique}",
            std::process::id()
        ));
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
            if content.starts_with("You are performing a CONTEXT CHECKPOINT COMPACTION.")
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
            .contains(r#""event":"compaction_checkpoint""#)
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
        &[HistoryEntry::CompactionSummary(
            "replacement history".to_owned()
        )]
    );

    let log = fs::read_to_string(case.thread_log()).unwrap();
    assert!(log.contains(r#""event":"function_call_output""#));
    assert!(log.contains(r#""event":"compaction_checkpoint""#));
    assert!(log.contains(r#""event":"turn_completed""#));

    let recovered = JsonlThreadStore::open(case.thread_log()).unwrap();
    assert_eq!(recovered.history_len(), 2);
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
    assert!(!log.contains(r#""event":"compaction_checkpoint""#));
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
    let large_output = "o".repeat(20_000);
    let model = ScriptedModel::from_responses([tool_call(), ModelResponse::final_text("unused")]);
    let tool = ScriptedTool::respond_with(ToolResult::success(large_output));
    let compactor = ScriptedCompactor::from_results([Ok("s".repeat(2_000))]);
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1_024).unwrap(),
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
