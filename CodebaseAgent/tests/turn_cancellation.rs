use std::collections::VecDeque;
use std::fs;
use std::future::{Future, pending};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, Model,
    ModelError, ModelRequest, ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity,
    ToolCallIntent, ToolExecutor, ToolResult, TurnCancellation, TurnError,
};

mod support;
use support::ScriptedModel;

struct PendingModel;

struct StartedPendingModel(Arc<tokio::sync::Notify>);

impl Model for StartedPendingModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.notify_one();
        pending().await
    }
}

struct CancelAtCommit {
    cancellation: TurnCancellation,
    before_tools: bool,
}

impl codebase_agent::RunObserver for CancelAtCommit {
    fn observe(
        &mut self,
        observation: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if let codebase_agent::RunObservation::Trace(record) = observation {
            let trigger = if self.before_tools {
                matches!(
                    record.event(),
                    codebase_agent::TraceEvent::CallRecorded { .. }
                )
            } else {
                matches!(
                    record.event(),
                    codebase_agent::TraceEvent::OutputRecorded { .. }
                )
            };
            if trigger {
                self.cancellation.cancel();
                self.cancellation.cancel();
                return Err(codebase_agent::ObservationDeliveryError);
            }
        }
        Ok(())
    }
}

#[tokio::test]
async fn committed_success_or_failure_survives_repeated_cancellation_and_observer_failure() {
    for failed in [false, true] {
        let case = TemporaryCase::new();
        let cancellation = TurnCancellation::new();
        let result = if failed {
            ToolResult::failure("real failure")
        } else {
            ToolResult::success("real success")
        };
        let expected = result.content().to_owned();
        let mut agent = Agent::with_tool_executor(
            ScriptedModel::from_responses([ModelResponse::tool_calls([
                ToolCallIntent::new(ProviderCallId::new("first"), "first", "{}"),
                ToolCallIntent::new(ProviderCallId::new("second"), "second", "{}"),
            ])
            .unwrap()]),
            codebase_agent::ScriptedTool::respond_with(result),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("cancel-thread", "committed-session").unwrap(),
        )
        .with_thread_store(case.store())
        .unwrap()
        .with_run_observer(CancelAtCommit {
            cancellation: cancellation.clone(),
            before_tools: false,
        });
        assert_eq!(
            agent
                .run_turn_with_cancellation("question", &cancellation)
                .await,
            Err(TurnError::Cancelled)
        );
        let (model, tool, history) = agent.into_parts();
        assert_eq!(model.received_requests().len(), 1);
        assert_eq!(tool.received_invocations().len(), 1);
        let HistoryEntry::FunctionCallOutput(first) = &history.entries()[2] else {
            panic!("first output missing")
        };
        assert_eq!(first.content(), expected);
        assert_eq!(first.is_error(), failed);
        let HistoryEntry::FunctionCallOutput(second) = &history.entries()[3] else {
            panic!("second output missing")
        };
        assert_ne!(first.call_id(), second.call_id());
        assert!(second.content().contains("CallSkippedDueToCancellation"));
        let log = fs::read_to_string(case.thread_path()).unwrap();
        assert_eq!(log.matches(r#""event":"function_call_output""#).count(), 2);
        assert_eq!(log.matches(r#""event":"turn_cancelled""#).count(), 1);
        assert!(!log.contains(r#""event":"turn_completed""#));
        let recovered = JsonlThreadStore::open(case.thread_path()).unwrap();
        assert!(recovered.recovery_events().is_empty());
        assert_eq!(recovered.history_len(), 4);
    }
}

#[tokio::test]
async fn cancellation_after_batch_commit_skips_every_tool_before_start() {
    let cancellation = TurnCancellation::new();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([ModelResponse::tool_calls([
            ToolCallIntent::new(ProviderCallId::new("first"), "first", "{}"),
            ToolCallIntent::new(ProviderCallId::new("second"), "second", "{}"),
        ])
        .unwrap()]),
        codebase_agent::ScriptedTool::respond_with(ToolResult::success("must not run")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("cancel-thread", "before-tools-session").unwrap(),
    )
    .with_run_observer(CancelAtCommit {
        cancellation: cancellation.clone(),
        before_tools: true,
    });
    assert_eq!(
        agent
            .run_turn_with_cancellation("question", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    );
    let (model, tool, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    assert!(tool.received_invocations().is_empty());
    assert_eq!(history.entries().len(), 4);
    for entry in &history.entries()[2..] {
        let HistoryEntry::FunctionCallOutput(output) = entry else {
            panic!("output missing")
        };
        assert!(output.is_error());
        assert!(output.content().contains("CallSkippedDueToCancellation"));
    }
}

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
    let started = Arc::new(tokio::sync::Notify::new());
    let identity = SessionIdentity::new("cancel-thread", "cancel-session").unwrap();
    let mut agent = Agent::new(
        StartedPendingModel(started.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    );
    let signal = cancellation.clone();
    let turn = tokio::spawn(async move {
        let result = agent.run_turn_with_cancellation("question", &signal).await;
        (result, agent)
    });
    started.notified().await;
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
    fn prepare(&mut self, tool_name: &str, _arguments: &str) -> codebase_agent::ToolJob {
        self.invocations.push(tool_name.to_owned());
        let cancellation = self.cancellation.clone();
        Box::new(move |_| {
            cancellation.cancel();
            ToolResult::success("first tool completed")
        })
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

struct HeldTool {
    started: mpsc::Sender<()>,
    release: Option<mpsc::Receiver<()>>,
}

impl ToolExecutor for HeldTool {
    fn prepare(&mut self, _tool_name: &str, _arguments: &str) -> codebase_agent::ToolJob {
        let started = self.started.clone();
        let release = self.release.take().unwrap();
        Box::new(move |_| {
            started.send(()).unwrap();
            release.recv().unwrap();
            ToolResult::success("late result")
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancellation_does_not_wait_for_a_running_tool_or_accept_its_late_result() {
    let cancellation = TurnCancellation::new();
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let model = ScriptedModel::from_responses([ModelResponse::tool_calls([
        ToolCallIntent::new(ProviderCallId::new("first"), "held", "{}"),
        ToolCallIntent::new(ProviderCallId::new("second"), "second", "{}"),
    ])
    .unwrap()]);
    let mut agent = Agent::with_tool_executor(
        model,
        HeldTool {
            started: started_tx,
            release: Some(release_rx),
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("cancel-thread", "held-session").unwrap(),
    );
    let signal = cancellation.clone();
    let turn = tokio::spawn(async move {
        let result = agent.run_turn_with_cancellation("question", &signal).await;
        (result, agent)
    });
    started_rx
        .recv_timeout(std::time::Duration::from_secs(2))
        .unwrap();
    cancellation.cancel();
    let early = tokio::time::timeout(std::time::Duration::from_millis(200), turn).await;
    release_tx.send(()).unwrap();
    let (result, agent) = early
        .expect("cancelled Turn waited for a held tool")
        .unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    let history = agent.into_parts().2;
    let entries = history.entries();
    assert_eq!(entries.len(), 4);
    let HistoryEntry::FunctionCallOutput(first) = &entries[2] else {
        panic!("first Output missing")
    };
    assert!(first.is_error());
    assert!(first.content().contains("unconfirmed"));
    let HistoryEntry::FunctionCallOutput(second) = &entries[3] else {
        panic!("second Output missing")
    };
    assert!(second.content().contains("cancel"));
}

struct QueuedHeldTools {
    started: mpsc::Sender<()>,
    releases: VecDeque<mpsc::Receiver<()>>,
}

impl ToolExecutor for QueuedHeldTools {
    fn concurrency(&self, _tool_name: &str) -> codebase_agent::ToolConcurrency {
        codebase_agent::ToolConcurrency::Shared
    }

    fn prepare(&mut self, _tool_name: &str, _arguments: &str) -> codebase_agent::ToolJob {
        let started = self.started.clone();
        let release = self
            .releases
            .pop_front()
            .expect("capacity rejection must not prepare a job");
        Box::new(move |_| {
            started.send(()).unwrap();
            release.recv().unwrap();
            ToolResult::success("late result")
        })
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn orphaned_workers_retain_explicit_capacity_until_they_exit() {
    let (started_tx, started_rx) = mpsc::channel();
    let (release_one_tx, release_one_rx) = mpsc::channel();
    let (release_two_tx, release_two_rx) = mpsc::channel();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("one"),
            "held",
            "{}",
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("two"),
            "held",
            "{}",
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("three"),
            "held",
            "{}",
        )),
        ModelResponse::final_text("capacity reported"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        QueuedHeldTools {
            started: started_tx,
            releases: VecDeque::from([release_one_rx, release_two_rx]),
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("cancel-thread", "capacity-session").unwrap(),
    )
    .with_tool_execution_runtime(codebase_agent::ToolExecutionRuntime::new(2));
    for question in ["first", "second"] {
        let cancellation = TurnCancellation::new();
        let signal = cancellation.clone();
        let turn = tokio::spawn(async move {
            let result = agent.run_turn_with_cancellation(question, &signal).await;
            (result, agent)
        });
        started_rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        cancellation.cancel();
        let (result, returned_agent) =
            tokio::time::timeout(std::time::Duration::from_secs(1), turn)
                .await
                .unwrap()
                .unwrap();
        assert_eq!(result, Err(TurnError::Cancelled));
        agent = returned_agent;
    }
    let answer = tokio::time::timeout(std::time::Duration::from_secs(1), agent.run_turn("third"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(answer.content(), "capacity reported");
    let rejected = agent
        .trace_records()
        .iter()
        .find_map(|record| match record.event() {
            codebase_agent::TraceEvent::ToolRejected { call_id } => Some(*call_id),
            _ => None,
        })
        .expect("capacity rejection needs a distinct trace event");
    assert!(!agent.trace_records().iter().any(|record| matches!(
        record.event(),
        codebase_agent::TraceEvent::ToolStarted { call_id, .. } if *call_id == rejected
    )));
    assert!(
        !agent
            .trace_records()
            .iter()
            .any(|record| matches!(record.event(),
        codebase_agent::TraceEvent::ToolAdmitted { call_id, .. } if *call_id == rejected))
    );
    let (_, _, history) = agent.into_parts();
    let outputs: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), 3);
    assert!(outputs[0].content().contains("unconfirmed"));
    assert!(outputs[1].content().contains("unconfirmed"));
    assert!(
        outputs[2]
            .content()
            .contains("ToolExecutionCapacityExceeded")
    );
    release_one_tx.send(()).unwrap();
    release_two_tx.send(()).unwrap();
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
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while !started.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("compaction did not start");
    cancellation.cancel();
    let (result, agent) = turn.await.unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    drop(agent);
    let log = fs::read_to_string(case.thread_path()).unwrap();
    assert!(log.contains(r#""event":"function_call_output""#));
    assert!(log.contains(r#""event":"turn_cancelled""#));
    assert!(!log.contains(r#""event":"compaction_checkpoint""#));
}
