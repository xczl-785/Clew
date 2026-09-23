use std::fs;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, Model,
    ModelError, ModelRequest, ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity,
    ToolCallIntent, ToolExecutor, ToolResult, TurnCancellation, TurnError,
};

mod support;
use support::ScriptedModel;

struct PendingModel;

impl Model for PendingModel {
    fn sample(
        &mut self,
        _request: ModelRequest,
    ) -> impl Future<Output = Result<ModelResponse, ModelError>> + Send {
        pending()
    }
}

#[tokio::test]
async fn cancellation_stops_a_pending_model_request_without_a_model_failure() {
    let cancellation = TurnCancellation::new();
    let identity = SessionIdentity::new("cancel-thread", "cancel-session").unwrap();
    let mut agent = Agent::new(
        PendingModel,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    );
    let signal = cancellation.clone();
    let turn = tokio::spawn(async move {
        let result = agent.run_turn_with_cancellation("question", &signal).await;
        (result, agent)
    });
    tokio::task::yield_now().await;
    cancellation.cancel();

    let (result, agent) = turn.await.unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    assert_eq!(agent.restored_session_view().history_entries, 1);
}

struct CancelDuringFirstTool {
    cancellation: TurnCancellation,
    invocations: Vec<String>,
}

impl ToolExecutor for CancelDuringFirstTool {
    fn execute(&mut self, tool_name: &str, _arguments: &str) -> ToolResult {
        self.invocations.push(tool_name.to_owned());
        self.cancellation.cancel();
        ToolResult::success("first tool completed")
    }
}

#[tokio::test]
async fn cancellation_finishes_the_active_tool_and_skips_remaining_calls() {
    let cancellation = TurnCancellation::new();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_calls([
            ToolCallIntent::new(ProviderCallId::new("first"), "first", "{}"),
            ToolCallIntent::new(ProviderCallId::new("second"), "second", "{}"),
        ])
        .unwrap(),
        ModelResponse::final_text("must not be sampled"),
    ]);
    let tool = CancelDuringFirstTool {
        cancellation: cancellation.clone(),
        invocations: Vec::new(),
    };
    let identity = SessionIdentity::new("cancel-thread", "batch-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    );

    let result = agent
        .run_turn_with_cancellation("question", &cancellation)
        .await;
    assert_eq!(result, Err(TurnError::Cancelled));
    let (model, tool, history) = agent.into_parts();
    assert_eq!(tool.invocations, ["first"]);
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(history.entries().len(), 4);
    assert!(matches!(
        history.entries()[2],
        HistoryEntry::FunctionCallOutput(_)
    ));
    let HistoryEntry::FunctionCallOutput(skipped) = &history.entries()[3] else {
        panic!("second Call needs an explicit skipped Output");
    };
    assert!(skipped.is_error());
    assert!(skipped.content().contains("cancel"));
}

#[tokio::test]
async fn a_cancelled_turn_does_not_prevent_the_same_session_from_accepting_a_new_turn() {
    let cancellation = TurnCancellation::new();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_calls([
            ToolCallIntent::new(ProviderCallId::new("first"), "first", "{}"),
            ToolCallIntent::new(ProviderCallId::new("second"), "second", "{}"),
        ])
        .unwrap(),
        ModelResponse::final_text("new turn completed"),
    ]);
    let tool = CancelDuringFirstTool {
        cancellation: cancellation.clone(),
        invocations: Vec::new(),
    };
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("cancel-thread", "continuing-session").unwrap(),
    );
    assert_eq!(
        agent
            .run_turn_with_cancellation("first question", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    );

    let answer = agent.run_turn("new question").await.unwrap();
    assert_eq!(answer.content(), "new turn completed");
}

struct TemporaryCase {
    root: PathBuf,
}

impl TemporaryCase {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "codebase-agent-cancellation-{}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("repository")).unwrap();
        Self { root }
    }

    fn thread_path(&self) -> PathBuf {
        self.root.join("thread.jsonl")
    }

    fn store(&self) -> JsonlThreadStore {
        let repository = RepositoryBinding::new(self.root.join("repository")).unwrap();
        JsonlThreadStore::create(self.thread_path(), "cancel-thread", &repository).unwrap()
    }
}

impl Drop for TemporaryCase {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn cancelled_batch_recovers_without_replaying_or_marking_calls_unknown() {
    let case = TemporaryCase::new();
    let cancellation = TurnCancellation::new();
    let model = ScriptedModel::from_responses([ModelResponse::tool_calls([
        ToolCallIntent::new(ProviderCallId::new("first"), "first", "{}"),
        ToolCallIntent::new(ProviderCallId::new("second"), "second", "{}"),
    ])
    .unwrap()]);
    let tool = CancelDuringFirstTool {
        cancellation: cancellation.clone(),
        invocations: Vec::new(),
    };
    let identity = SessionIdentity::new("cancel-thread", "durable-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_thread_store(case.store())
    .unwrap();
    assert_eq!(
        agent
            .run_turn_with_cancellation("question", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    );
    drop(agent);

    let store = JsonlThreadStore::open(case.thread_path()).unwrap();
    assert!(store.recovery_events().is_empty());
    let recovered = Agent::new(
        PendingModel,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("cancel-thread", "recovered-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    assert_eq!(recovered.restored_session_view().history_entries, 4);
    let log = fs::read_to_string(case.thread_path()).unwrap();
    assert!(log.contains(r#""event":"turn_cancelled""#));
    assert!(!log.contains(r#""event":"call_outcome_unknown""#));
}

struct PendingCompactor {
    started: Arc<AtomicBool>,
}

impl Compactor for PendingCompactor {
    async fn compact(&mut self, _request: &ModelRequest) -> Result<String, CompactionError> {
        self.started.store(true, Ordering::SeqCst);
        pending().await
    }
}

#[tokio::test]
async fn cancellation_during_compaction_keeps_the_completed_tool_output_without_checkpoint() {
    let case = TemporaryCase::new();
    let cancellation = TurnCancellation::new();
    let started = Arc::new(AtomicBool::new(false));
    let identity = SessionIdentity::new("cancel-thread", "compaction-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("first"),
                "first",
                "{}",
            )),
            ModelResponse::final_text("must not be sampled"),
        ]),
        codebase_agent::ScriptedTool::respond_with(ToolResult::success("tool result")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_auto_compactor(
        PendingCompactor {
            started: started.clone(),
        },
        1,
    )
    .unwrap()
    .with_thread_store(case.store())
    .unwrap();
    let signal = cancellation.clone();
    let turn = tokio::spawn(async move {
        let result = agent.run_turn_with_cancellation("question", &signal).await;
        (result, agent)
    });
    for _ in 0..100 {
        if started.load(Ordering::SeqCst) {
            break;
        }
        tokio::task::yield_now().await;
    }
    assert!(started.load(Ordering::SeqCst));
    cancellation.cancel();
    let (result, agent) = turn.await.unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    drop(agent);
    let log = fs::read_to_string(case.thread_path()).unwrap();
    assert!(log.contains(r#""event":"function_call_output""#));
    assert!(log.contains(r#""event":"turn_cancelled""#));
    assert!(!log.contains(r#""event":"compaction_checkpoint""#));
}
