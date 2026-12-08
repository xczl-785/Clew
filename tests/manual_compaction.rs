use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use codebase_agent::{
    Agent, AgentLimits, CompactionError, CompactionOutcome, Compactor, HistoryEntry,
    JsonlThreadStore, ModelRequest, ModelResponse, NoTools, RepositoryBinding, SessionIdentity,
    SteerError, TaskKind, TraceEvent, TurnCancellation, TurnError, TurnInput,
};
use serde_json::Value;

mod support;
use support::ScriptedModel;

const QUESTION: &str = "retain the accepted goal, decision, and remaining work";
const SUMMARY: &str = "accepted goal; decision retained; next action pending";
const AUTO_THRESHOLD: usize = 900_000;

struct Case {
    root: PathBuf,
    log: PathBuf,
}

impl Case {
    fn new(name: &str) -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "manual-compaction-{name}-{}-{stamp}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("repository")).unwrap();
        let binding = RepositoryBinding::new(root.join("repository")).unwrap();
        let log = root.join("thread.jsonl");
        drop(JsonlThreadStore::create(&log, "manual-thread", &binding).unwrap());
        Self { root, log }
    }

    fn store(&self) -> JsonlThreadStore {
        JsonlThreadStore::open(&self.log).unwrap()
    }

    fn records(&self) -> Vec<Value> {
        fs::read_to_string(&self.log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

struct Summarizer {
    result: Result<String, CompactionError>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
}

impl Compactor for Summarizer {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        self.requests.lock().unwrap().push(request.clone());
        self.result.clone()
    }
}

fn seeded_agent<C: Compactor>(case: &Case, compactor: C) -> Agent<ScriptedModel, NoTools, C> {
    Agent::new(
        ScriptedModel::from_responses([
            ModelResponse::final_text("prior accepted evidence ".repeat(256)),
            ModelResponse::final_text("continued"),
        ]),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("manual-thread", "original").unwrap(),
    )
    .with_auto_compactor(compactor, AUTO_THRESHOLD)
    .unwrap()
    .with_thread_store(case.store())
    .unwrap()
}

fn assert_single_terminal(records: &[Value], turn: u64, expected: &str) {
    let terminal = records
        .iter()
        .filter(|record| {
            record["turn_id"] == turn
                && matches!(
                    record["event"].as_str(),
                    Some("turn_completed" | "turn_cancelled" | "turn_failed")
                )
        })
        .collect::<Vec<_>>();
    assert_eq!(terminal.len(), 1);
    assert_eq!(terminal[0]["event"], expected);
}

fn assert_compact_turn(records: &[Value], turn: u64) {
    let started = records
        .iter()
        .find(|record| record["turn_id"] == turn && record["event"] == "turn_started")
        .unwrap();
    assert_eq!(started["task_kind"], "compact");
    for record in records.iter().filter(|record| record["turn_id"] == turn) {
        assert!(!matches!(
            record["event"].as_str(),
            Some(
                "user_message"
                    | "user_message_submitted"
                    | "skill_user_message_submitted"
                    | "assistant_message"
                    | "assistant_message_committed"
                    | "function_call_batch"
            )
        ));
        assert!(
            record.get("step_id").is_none(),
            "no ordinary Step: {record}"
        );
    }
}

#[tokio::test]
async fn empty_manual_compaction_has_no_model_request() {
    let case = Case::new("empty");
    let mut agent = Agent::new(
        ScriptedModel::from_responses([]),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("manual-thread", "empty").unwrap(),
    )
    .with_thread_store(case.store())
    .unwrap();
    assert!(matches!(
        agent
            .run_compaction(&TurnCancellation::new())
            .await
            .unwrap(),
        CompactionOutcome::NothingToCompact
    ));
    assert_eq!(agent.turn_input_handle().active_task_kind(), None);
    assert!(agent.into_model().received_requests().is_empty());
    let records = case.records();
    assert_compact_turn(&records, 1);
    assert_single_terminal(&records, 1, "turn_completed");
    assert!(!records.iter().any(|record| {
        record["event"]
            .as_str()
            .is_some_and(|event| event.ends_with("compaction_checkpoint"))
    }));
}

#[tokio::test]
async fn manual_compaction_bypasses_auto_threshold_and_recovers_without_fake_messages() {
    let case = Case::new("success");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut agent = seeded_agent(
        &case,
        Summarizer {
            result: Ok(SUMMARY.to_owned()),
            requests: requests.clone(),
        },
    );
    agent.run_turn(QUESTION).await.unwrap();
    assert!(requests.lock().unwrap().is_empty());
    let receipt = match agent
        .run_compaction(&TurnCancellation::new())
        .await
        .unwrap()
    {
        CompactionOutcome::Compacted(receipt) => receipt,
        CompactionOutcome::NothingToCompact => panic!("saved history must be compacted"),
    };
    assert_eq!(receipt.summary_bytes(), SUMMARY.len());
    let compact_requests = requests.lock().unwrap();
    assert_eq!(compact_requests.len(), 1);
    assert!(compact_requests[0].encoded_size_bytes() < AUTO_THRESHOLD);
    drop(compact_requests);
    let traces = agent.trace_records();
    assert!(matches!(
        traces.first().unwrap().event(),
        TraceEvent::TurnStarted {
            task_kind: TaskKind::Compact
        }
    ));
    assert_eq!(
        traces
            .iter()
            .filter(|record| matches!(
                record.event(),
                TraceEvent::TurnCompleted
                    | TraceEvent::TurnFailed { .. }
                    | TraceEvent::TurnCancelled
            ))
            .count(),
        1
    );
    assert!(traces.iter().all(|record| record.step_id().is_none()));
    let (model, _, history, _) = agent.into_components();
    assert_eq!(
        model.received_requests().len(),
        1,
        "compaction does not resume the ordinary model loop"
    );
    assert_eq!(
        history.entries(),
        &[
            HistoryEntry::CompactionSummary(SUMMARY.to_owned()),
            HistoryEntry::UserMessage(QUESTION.to_owned()),
        ]
    );
    let records = case.records();
    assert_compact_turn(&records, 2);
    assert_single_terminal(&records, 1, "turn_completed");
    assert_single_terminal(&records, 2, "turn_completed");
    let checkpoint = records
        .iter()
        .find(|record| record["event"] == "input_compaction_checkpoint")
        .unwrap();
    assert_eq!(
        checkpoint["sequence"].as_u64(),
        Some(receipt.checkpoint_sequence())
    );
    let store = case.store();
    assert!(store.recovery_events().is_empty());
    assert_eq!(store.history_len(), 2);
    let mut recovered = Agent::new(
        ScriptedModel::respond_with("continued"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("manual-thread", "recovered").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    recovered.run_turn("next request").await.unwrap();
    let (model, _, _) = recovered.into_parts();
    assert_eq!(
        model.received_requests()[0].history(),
        &[
            HistoryEntry::CompactionSummary(SUMMARY.to_owned()),
            HistoryEntry::UserMessage(QUESTION.to_owned()),
            HistoryEntry::UserMessage("next request".to_owned()),
        ]
    );
}

struct PendingCompactor(Arc<tokio::sync::Notify>);
impl Compactor for PendingCompactor {
    async fn compact(&mut self, _: &ModelRequest) -> Result<String, CompactionError> {
        self.0.notify_one();
        std::future::pending().await
    }
}

#[tokio::test]
async fn compact_task_rejects_steer_and_cancellation_preserves_the_old_history() {
    let case = Case::new("cancel");
    let started = Arc::new(tokio::sync::Notify::new());
    let mut agent = seeded_agent(&case, PendingCompactor(started.clone()));
    agent.run_turn(QUESTION).await.unwrap();
    let cancellation = TurnCancellation::new();
    let handle = agent.turn_input_handle();
    let drive = async {
        started.notified().await;
        assert_eq!(handle.active_task_kind(), Some(TaskKind::Compact));
        let turn = handle.active_turn_id().unwrap();
        assert_eq!(
            handle.steer(
                turn,
                TurnInput::new("not-a-question", "do not inject").unwrap()
            ),
            Err(SteerError::ActiveTurnNotSteerable {
                task_kind: TaskKind::Compact
            })
        );
        cancellation.cancel();
    };
    let (result, ()) = tokio::join!(agent.run_compaction(&cancellation), drive);
    assert!(matches!(result, Err(TurnError::Cancelled)));
    assert_eq!(handle.active_task_kind(), None);
    let (model, _, history, _) = agent.into_components();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(
        history.entries(),
        &[
            HistoryEntry::UserMessage(QUESTION.to_owned()),
            HistoryEntry::AssistantMessage("prior accepted evidence ".repeat(256)),
        ]
    );
    let records = case.records();
    assert_compact_turn(&records, 2);
    assert_single_terminal(&records, 2, "turn_cancelled");
    assert!(
        !records
            .iter()
            .any(|record| record["event"] == "input_compaction_checkpoint")
    );
    let restored = case.store();
    assert!(restored.recovery_events().is_empty());
    assert_eq!(restored.history_len(), 2);
}

struct CancelAfterCheckpoint(TurnCancellation);

impl codebase_agent::RunObserver for CancelAfterCheckpoint {
    fn observe(
        &mut self,
        observation: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if matches!(observation, codebase_agent::RunObservation::Trace(record)
            if matches!(record.event(), TraceEvent::CompactionSucceeded { .. }))
        {
            self.0.cancel();
        }
        Ok(())
    }
}

#[tokio::test]
async fn cancellation_after_manual_checkpoint_keeps_the_installed_summary() {
    let case = Case::new("cancel-after-checkpoint");
    let cancellation = TurnCancellation::new();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut agent = seeded_agent(
        &case,
        Summarizer {
            result: Ok(SUMMARY.to_owned()),
            requests: requests.clone(),
        },
    )
    .with_run_observer(CancelAfterCheckpoint(cancellation.clone()));
    agent.run_turn(QUESTION).await.unwrap();
    assert!(matches!(
        agent.run_compaction(&cancellation).await,
        Err(TurnError::Cancelled)
    ));
    assert_eq!(agent.turn_input_handle().active_task_kind(), None);
    let terminal = agent
        .trace_records()
        .iter()
        .filter(|record| {
            matches!(
                record.event(),
                TraceEvent::TurnCompleted
                    | TraceEvent::TurnCancelled
                    | TraceEvent::TurnFailed { .. }
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(terminal.len(), 1);
    assert!(matches!(terminal[0].event(), TraceEvent::TurnCancelled));
    let (model, _, history, _) = agent.into_components();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(
        history.entries(),
        &[
            HistoryEntry::CompactionSummary(SUMMARY.to_owned()),
            HistoryEntry::UserMessage(QUESTION.to_owned()),
        ]
    );
    let records = case.records();
    assert_compact_turn(&records, 2);
    assert_single_terminal(&records, 2, "turn_cancelled");
    assert_eq!(
        records
            .iter()
            .filter(|record| record["event"] == "input_compaction_checkpoint")
            .count(),
        1
    );
    let store = case.store();
    assert!(store.recovery_events().is_empty());
    assert_eq!(store.history_len(), 2);
    let restored = Agent::new(
        ScriptedModel::from_responses([]),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("manual-thread", "recovered-after-cancel").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let (model, _, history) = restored.into_parts();
    assert!(model.received_requests().is_empty());
    assert_eq!(
        history.entries(),
        &[
            HistoryEntry::CompactionSummary(SUMMARY.to_owned()),
            HistoryEntry::UserMessage(QUESTION.to_owned()),
        ]
    );
}

#[tokio::test]
async fn failed_manual_compaction_keeps_history_and_allows_the_next_regular_turn() {
    let case = Case::new("failed");
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut agent = seeded_agent(
        &case,
        Summarizer {
            result: Err(CompactionError::Failed("summary unavailable".to_owned())),
            requests: requests.clone(),
        },
    );
    agent.run_turn(QUESTION).await.unwrap();
    assert!(matches!(
        agent.run_compaction(&TurnCancellation::new()).await,
        Err(TurnError::CompactionFailed { .. })
    ));
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_single_terminal(&case.records(), 2, "turn_failed");
    assert_compact_turn(&case.records(), 2);
    assert!(
        !case
            .records()
            .iter()
            .any(|record| record["event"] == "input_compaction_checkpoint")
    );
    assert_eq!(
        agent
            .run_turn("continue after failure")
            .await
            .unwrap()
            .content(),
        "continued"
    );
    let (model, _, history, _) = agent.into_components();
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(
        &model.received_requests()[1].history()[..2],
        &[
            HistoryEntry::UserMessage(QUESTION.to_owned()),
            HistoryEntry::AssistantMessage("prior accepted evidence ".repeat(256)),
        ]
    );
    assert_eq!(history.entries().len(), 4);
}
