use codebase_agent::TaskKind;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, SessionIdentity,
    ToolCallIntent, ToolExecutor, ToolJob, ToolResult, TurnCancellation, TurnInput,
};
use codebase_agent::{
    Model, ModelError, ModelRequest, ObservationDeliveryError, RunObservation, RunObserver,
    SteerError, TurnInputHandle,
};
use std::sync::{Arc, mpsc};
use std::time::Duration;
mod support;
use support::ScriptedModel;

struct GateTool {
    started: Arc<tokio::sync::Notify>,
    release: Option<mpsc::Receiver<()>>,
}

impl ToolExecutor for GateTool {
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        let started = self.started.clone();
        let release = self.release.take().unwrap();
        Box::new(move |_| {
            started.notify_one();
            release
                .recv_timeout(Duration::from_secs(10))
                .expect("gate release");
            ToolResult::success("file evidence")
        })
    }
}

fn input(id: &str, text: &str) -> TurnInput {
    TurnInput::new(id, text).unwrap()
}

#[tokio::test]
async fn tool_gate_steer_is_recorded_once_in_order_before_next_request() {
    let started = Arc::new(tokio::sync::Notify::new());
    let (release, receiver) = mpsc::channel();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_calls([ToolCallIntent::new(
                ProviderCallId::new("read"),
                "read",
                "{}",
            )])
            .unwrap(),
            ModelResponse::final_text("done"),
        ]),
        GateTool {
            started: started.clone(),
            release: Some(receiver),
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let handle = agent.turn_input_handle();
    let cancellation = TurnCancellation::new();
    let send = async {
        started.notified().await;
        let active = handle.active_turn_id();
        let results = active.map(|turn| {
            (
                handle.steer(turn, input("s1", "missing history")),
                handle.steer(turn, input("s2", "only static analysis")),
            )
        });
        release.send(()).unwrap();
        assert!(active.is_some(), "running Turn must accept steering");
        let (first, second) = results.unwrap();
        assert_eq!(first, Ok(active.unwrap()));
        assert_eq!(second, first);
    };
    let (result, ()) = tokio::join!(
        agent.run_turn_with_steering(input("initial", "analyze recovery"), &cancellation),
        send
    );
    assert_eq!(result.unwrap().content(), "done");
    assert!(handle.active_turn_id().is_none());
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    let users = |entries: &[HistoryEntry]| {
        entries
            .iter()
            .filter_map(|entry| {
                if let HistoryEntry::UserMessage(text) = entry {
                    Some(text.clone())
                } else {
                    None
                }
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        users(model.received_requests()[0].history()),
        ["analyze recovery"]
    );
    assert_eq!(
        users(model.received_requests()[1].history()),
        [
            "analyze recovery",
            "missing history",
            "only static analysis"
        ]
    );
    assert!(
        matches!(&history.entries()[2], HistoryEntry::FunctionCallOutput(output) if output.content() == "file evidence")
    );
}

struct SampleGate {
    request: ModelRequest,
    reply: tokio::sync::oneshot::Sender<Result<ModelResponse, ModelError>>,
}
struct GatedModel(tokio::sync::mpsc::UnboundedSender<SampleGate>);
impl Model for GatedModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let (reply, receive) = tokio::sync::oneshot::channel();
        self.0.send(SampleGate { request, reply }).unwrap();
        receive.await.unwrap()
    }
}

#[tokio::test]
async fn idle_stale_and_duplicate_inputs_cannot_retarget_a_later_turn() {
    let (samples, mut gates) = tokio::sync::mpsc::unbounded_channel();
    let mut agent = Agent::new(
        GatedModel(samples),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let handle = agent.turn_input_handle();
    let worker = tokio::spawn(async move {
        agent
            .run_turn_with_steering(input("initial", "first"), &TurnCancellation::new())
            .await
            .unwrap();
        agent
    });
    let first = gates.recv().await.unwrap();
    assert_eq!(first.request.history().len(), 1);
    let t1 = handle.active_turn_id().unwrap();
    first
        .reply
        .send(Ok(ModelResponse::final_text("first answer")))
        .unwrap();
    let mut agent = worker.await.unwrap();
    assert_eq!(
        handle.steer(t1, input("idle", "must not start")),
        Err(SteerError::NoActiveTurn)
    );
    let worker = tokio::spawn(async move {
        agent
            .run_turn_with_steering(input("second", "second"), &TurnCancellation::new())
            .await
            .unwrap();
        agent
    });
    let second = gates.recv().await.unwrap();
    let t2 = handle.active_turn_id().unwrap();
    assert_ne!(t1, t2);
    assert_eq!(
        handle.steer(t1, input("stale", "must not enter")),
        Err(SteerError::ExpectedTurnMismatch {
            expected: t1,
            actual: t2
        })
    );
    assert_eq!(
        handle.steer(t2, input("supplement", "new direction")),
        Ok(t2)
    );
    assert_eq!(
        handle.steer(t2, input("supplement", "duplicate")),
        Err(SteerError::DuplicateInput)
    );
    second
        .reply
        .send(Ok(ModelResponse::final_text("intermediate")))
        .unwrap();
    let third = gates.recv().await.unwrap();
    assert!(
        third
            .request
            .history()
            .iter()
            .any(|e| matches!(e, HistoryEntry::UserMessage(s) if s == "new direction"))
    );
    assert!(!third.request.history().iter().any(
        |e| matches!(e, HistoryEntry::UserMessage(s) if s == "must not enter" || s == "duplicate")
    ));
    third
        .reply
        .send(Ok(ModelResponse::final_text("done")))
        .unwrap();
    worker.await.unwrap();
}

#[tokio::test]
async fn dropping_the_running_future_closes_admission_and_legacy_turns_reject_steer() {
    let (samples, mut gates) = tokio::sync::mpsc::unbounded_channel();
    let mut agent = Agent::new(
        GatedModel(samples),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let handle = agent.turn_input_handle();
    let worker = tokio::spawn(async move { agent.run_turn("legacy").await });
    let gate = gates.recv().await.unwrap();
    let turn = handle.active_turn_id().unwrap();
    assert_eq!(handle.active_task_kind(), Some(TaskKind::Regular));
    assert_eq!(
        handle.steer(turn, input("s", "supplement")),
        Err(SteerError::ActiveTurnNotSteerable {
            task_kind: TaskKind::Regular
        })
    );
    worker.abort();
    assert!(worker.await.unwrap_err().is_cancelled());
    assert_eq!(handle.active_task_kind(), None);
    assert_eq!(
        handle.steer(turn, input("s", "supplement")),
        Err(SteerError::NoActiveTurn)
    );
    drop(gate);
}

struct LateInput {
    handle: TurnInputHandle,
    recorded: Arc<std::sync::Mutex<Vec<String>>>,
}
impl RunObserver for LateInput {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        match event {
            RunObservation::TurnFinishing { turn_id, .. } => {
                assert_eq!(
                    self.handle
                        .steer(*turn_id, input("late", "late supplement")),
                    Ok(*turn_id)
                );
            }
            RunObservation::UserMessageRecorded { input_id, .. } => {
                self.recorded.lock().unwrap().push(input_id.clone());
            }
            _ => {}
        }
        Ok(())
    }
}

#[tokio::test]
async fn accepted_extremely_late_input_is_recorded_without_claiming_model_consumption() {
    let mut agent = Agent::new(
        ScriptedModel::respond_with("done"),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let handle = agent.turn_input_handle();
    let recorded = Arc::new(std::sync::Mutex::new(Vec::new()));
    agent = agent.with_run_observer(LateInput {
        handle: handle.clone(),
        recorded: recorded.clone(),
    });
    agent
        .run_turn_with_steering(input("initial", "question"), &TurnCancellation::new())
        .await
        .unwrap();
    let terminal = agent
        .trace_records()
        .iter()
        .filter(|record| {
            matches!(
                record.event(),
                codebase_agent::TraceEvent::TurnCompleted
                    | codebase_agent::TraceEvent::TurnCancelled
                    | codebase_agent::TraceEvent::TurnFailed { .. }
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(terminal.len(), 1);
    assert!(matches!(
        terminal[0].event(),
        codebase_agent::TraceEvent::TurnCompleted
    ));
    assert_eq!(handle.active_task_kind(), None);
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(model.received_requests()[0].history().len(), 1);
    assert!(
        matches!(history.entries().last(), Some(HistoryEntry::UserMessage(text)) if text == "late supplement")
    );
    assert_eq!(*recorded.lock().unwrap(), ["initial", "late"]);
    assert!(handle.active_turn_id().is_none());
}

struct SteerDuringRetry(TurnInputHandle);
impl RunObserver for SteerDuringRetry {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if let RunObservation::Trace(record) = event
            && matches!(
                record.event(),
                codebase_agent::TraceEvent::ModelRetryScheduled { .. }
            )
        {
            self.0
                .steer(record.turn_id(), input("retry-s", "later input"))
                .unwrap();
        }
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn input_during_retry_does_not_change_the_in_flight_step_snapshot() {
    let mut agent = Agent::new(
        ScriptedModel::from_results([
            Err(ModelError::new(
                codebase_agent::ModelErrorKind::RateLimited,
                "retry",
            )),
            Ok(ModelResponse::final_text("first")),
            Ok(ModelResponse::final_text("second")),
        ]),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_model_request_timing(
        codebase_agent::ModelRequestTiming::new(Duration::from_secs(2), Duration::from_secs(10))
            .unwrap(),
    )
    .with_model_retry_policy(
        codebase_agent::ModelRetryPolicy::new(2, Duration::from_secs(1)).unwrap(),
    )
    .unwrap();
    let handle = agent.turn_input_handle();
    agent = agent.with_run_observer(SteerDuringRetry(handle));
    agent
        .run_turn_with_steering(input("initial", "question"), &TurnCancellation::new())
        .await
        .unwrap();
    let model = agent.into_model();
    assert_eq!(model.received_requests().len(), 3);
    assert_eq!(model.received_requests()[0], model.received_requests()[1]);
    assert!(
        model.received_requests()[2]
            .history()
            .iter()
            .any(|e| matches!(e, HistoryEntry::UserMessage(s) if s == "later input"))
    );
}

const PAUSE: &str = "Pause and write a handoff instead of continuing.";

struct SteerBeforeCompaction(TurnInputHandle);
impl RunObserver for SteerBeforeCompaction {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if let RunObservation::Trace(record) = event
            && matches!(
                record.event(),
                codebase_agent::TraceEvent::ModelReturnedToolCalls { .. }
            )
        {
            self.0
                .steer(record.turn_id(), input("before", PAUSE))
                .unwrap();
        }
        Ok(())
    }
}

struct SteerDuringCompaction(TurnInputHandle);
impl codebase_agent::Compactor for SteerDuringCompaction {
    async fn compact(
        &mut self,
        _: &ModelRequest,
    ) -> Result<String, codebase_agent::CompactionError> {
        let turn = self.0.active_turn_id().unwrap();
        self.0.steer(turn, input("during", PAUSE)).unwrap();
        Ok("summary".to_owned())
    }
}

#[tokio::test]
async fn input_during_compaction_survives_history_replacement() {
    for expect_window in [false, true] {
        assert_steer_survives_compaction(expect_window).await;
    }
}

async fn assert_steer_survives_compaction(expect_window: bool) {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("steer-compaction-{}-{unique}", std::process::id()));
    let repository = root.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    let binding = codebase_agent::RepositoryBinding::new(repository).unwrap();
    let log = root.join("thread.jsonl");
    let store = codebase_agent::JsonlThreadStore::create(&log, "thread", &binding).unwrap();
    let mut replies = Vec::new();
    if expect_window {
        replies.push(ModelResponse::final_text("older reference ".repeat(2200)));
    }
    replies.extend([
        ModelResponse::tool_calls([ToolCallIntent::new(
            ProviderCallId::new("read"),
            "read",
            "{}",
        )])
        .unwrap(),
        ModelResponse::final_text("Paused. Handoff follows."),
    ]);
    let agent = Agent::with_tool_executor(
        ScriptedModel::from_responses(replies),
        codebase_agent::ScriptedTool::respond_with(ToolResult::success("evidence ".repeat(100))),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    let handle = agent.turn_input_handle();
    let mut agent = agent
        .with_run_observer(SteerBeforeCompaction(handle.clone()))
        .with_auto_compactor(
            SteerDuringCompaction(handle),
            if expect_window { 8 * 1024 } else { 1 },
        )
        .unwrap()
        .with_thread_store(store)
        .unwrap();
    if expect_window {
        agent
            .run_turn("Old context with settled reference work.")
            .await
            .unwrap();
    }
    let answer = agent
        .run_turn_with_steering(input("initial", "question"), &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(answer.content(), "Paused. Handoff follows.");
    let (model, tools, hot, _) = agent.into_components();
    assert_eq!(tools.received_invocations().len(), 1);
    assert_eq!(
        model.received_requests().len(),
        2 + usize::from(expect_window)
    );
    let request = model.received_requests().last().unwrap();
    let users: Vec<_> = request
        .history()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::UserMessage(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(
        users,
        if expect_window {
            vec![
                "Old context with settled reference work.",
                "question",
                PAUSE,
                PAUSE,
            ]
        } else {
            vec!["question", PAUSE, PAUSE]
        },
        "same text with distinct submissions is not deduplicated"
    );
    let restored = codebase_agent::JsonlThreadStore::open(&log).unwrap();
    assert_eq!(restored.restored_history().entries(), hot.entries());
    let records: Vec<serde_json::Value> = std::fs::read_to_string(&log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let checkpoint = records
        .iter()
        .find(|record| record["event"] == "input_compaction_checkpoint")
        .unwrap();
    let pins = checkpoint["preserved_inputs"].as_array().unwrap();
    assert_eq!(pins.last().unwrap()["input_id"], "before");
    assert_eq!(pins.len(), 2 + usize::from(expect_window));
    assert_eq!(!checkpoint["tool_window"].is_null(), expect_window);
    let during = records
        .iter()
        .find(|record| record["input_id"] == "during")
        .unwrap();
    assert!(during["sequence"].as_u64() > checkpoint["sequence"].as_u64());
    assert_eq!(
        restored
            .display_history()
            .iter()
            .filter(|entry| matches!(entry,
            codebase_agent::ThreadDisplayEntry::UserMessage(text) if text == PAUSE))
            .count(),
        2
    );
    drop(restored);
    std::fs::remove_dir_all(root).unwrap();
}
