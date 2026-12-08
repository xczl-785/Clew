use std::fs;
use std::future::pending;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelErrorKind,
    ModelRequest, ModelResponse, ObservationDeliveryError, RepositoryBinding, RunObservation,
    RunObserver, SessionIdentity, SteerError, ThreadDisplayEntry, TurnCancellation, TurnError,
    TurnInput, TurnInputHandle,
};
use tokio::sync::Notify;

mod support;
use support::ScriptedModel;

fn input(id: &str, content: &str) -> TurnInput {
    TurnInput::new(id, content).unwrap()
}

fn identity() -> SessionIdentity {
    SessionIdentity::new("edge-thread", "edge-session").unwrap()
}

fn limits() -> AgentLimits {
    AgentLimits::new(1, 1_000_000).unwrap()
}

struct RecordAndSteer {
    handle: TurnInputHandle,
    observations: Arc<Mutex<Vec<RunObservation>>>,
    steer_after_first_answer: bool,
}

impl RunObserver for RecordAndSteer {
    fn observe(&mut self, observation: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if matches!(
            observation,
            RunObservation::UserMessageRecorded { .. }
                | RunObservation::AssistantMessageCommitted { .. }
        ) {
            self.observations.lock().unwrap().push(observation.clone());
        }
        if let RunObservation::AssistantMessageCommitted { turn_id, .. } = observation
            && self.steer_after_first_answer
        {
            self.steer_after_first_answer = false;
            assert_eq!(
                self.handle
                    .steer(*turn_id, input("follow-up", "narrow scope")),
                Ok(*turn_id)
            );
        }
        Ok(())
    }
}

fn message_texts(history: &[HistoryEntry]) -> Vec<&str> {
    history
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::UserMessage(text) | HistoryEntry::AssistantMessage(text) => {
                Some(text.as_str())
            }
            HistoryEntry::AssistantMessageWithState { content, .. } => Some(content.as_str()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn committed_answer_observer_can_steer_the_same_turn_without_overwriting_answers() {
    let agent = Agent::new(
        ScriptedModel::from_responses([
            ModelResponse::final_text("first answer"),
            ModelResponse::final_text("second answer"),
        ]),
        limits(),
        identity(),
    );
    let handle = agent.turn_input_handle();
    let observations = Arc::new(Mutex::new(Vec::new()));
    let mut agent = agent.with_run_observer(RecordAndSteer {
        handle: handle.clone(),
        observations: observations.clone(),
        steer_after_first_answer: true,
    });
    let answer = agent
        .run_turn_with_steering(input("initial", "question"), &TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(answer.content(), "second answer");
    assert!(handle.active_turn_id().is_none());
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(
        message_texts(model.received_requests()[1].history()),
        ["question", "first answer", "narrow scope"]
    );
    assert_eq!(
        message_texts(history.entries()),
        ["question", "first answer", "narrow scope", "second answer"]
    );
    let events = observations.lock().unwrap();
    assert_eq!(events.len(), 4);
    let RunObservation::UserMessageRecorded { turn_id, .. } = &events[0] else {
        panic!("initial input must be recorded first");
    };
    assert!(events.iter().all(|event| match event {
        RunObservation::UserMessageRecorded { turn_id: id, .. }
        | RunObservation::AssistantMessageCommitted { turn_id: id, .. } => id == turn_id,
        _ => false,
    }));
    assert!(
        matches!(&events[1], RunObservation::AssistantMessageCommitted { content, step_id, .. }
        if content == "first answer" && step_id.value() == 1)
    );
    assert!(
        matches!(&events[2], RunObservation::UserMessageRecorded { input_id, .. }
        if input_id == "follow-up")
    );
    assert!(
        matches!(&events[3], RunObservation::AssistantMessageCommitted { content, step_id, .. }
        if content == "second answer" && step_id.value() == 2)
    );
}

struct PendingSecondModel {
    requests: Vec<ModelRequest>,
    second_started: Arc<Notify>,
}

impl Model for PendingSecondModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.push(request);
        if self.requests.len() == 1 {
            return Ok(ModelResponse::final_text("first answer"));
        }
        self.second_started.notify_one();
        pending().await
    }
}

struct TemporaryThread {
    root: PathBuf,
    log: PathBuf,
}

impl TemporaryThread {
    fn new() -> Self {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("steer-edge-{}-{unique}", std::process::id()));
        let repository = root.join("repository");
        fs::create_dir_all(&repository).unwrap();
        let log = root.join("thread.jsonl");
        let binding = RepositoryBinding::new(repository).unwrap();
        drop(JsonlThreadStore::create(&log, "edge-thread", &binding).unwrap());
        Self { root, log }
    }
}

impl Drop for TemporaryThread {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[tokio::test]
async fn cancelling_second_sampling_preserves_committed_answer_without_acknowledging_pending_input()
{
    let case = TemporaryThread::new();
    let started = Arc::new(Notify::new());
    let agent = Agent::new(
        PendingSecondModel {
            requests: Vec::new(),
            second_started: started.clone(),
        },
        limits(),
        identity(),
    )
    .with_thread_store(JsonlThreadStore::open(&case.log).unwrap())
    .unwrap();
    let handle = agent.turn_input_handle();
    let observations = Arc::new(Mutex::new(Vec::new()));
    let mut agent = agent.with_run_observer(RecordAndSteer {
        handle: handle.clone(),
        observations: observations.clone(),
        steer_after_first_answer: true,
    });
    let cancellation = TurnCancellation::new();
    let interrupt = async {
        started.notified().await;
        let turn = handle.active_turn_id().unwrap();
        assert_eq!(
            handle.steer(turn, input("pending", "not yet recorded")),
            Ok(turn)
        );
        cancellation.cancel();
        turn
    };
    let (result, turn) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            agent.run_turn_with_steering(input("initial", "question"), &cancellation),
            interrupt
        )
    })
    .await
    .expect("second model gate must be cancellable");
    assert_eq!(result, Err(TurnError::Cancelled));
    assert_eq!(
        handle.steer(turn, input("late", "closed")),
        Err(SteerError::NoActiveTurn)
    );
    assert!(!observations.lock().unwrap().iter().any(|event| matches!(
        event, RunObservation::UserMessageRecorded { input_id, .. } if input_id == "pending"
    )));
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.requests.len(), 2);
    assert_eq!(
        message_texts(history.entries()),
        ["question", "first answer", "narrow scope"]
    );
    let restored = JsonlThreadStore::open(&case.log).unwrap();
    assert_eq!(
        message_texts(restored.restored_history().entries()),
        ["question", "first answer", "narrow scope"]
    );
    assert!(
        restored
            .display_history()
            .contains(&ThreadDisplayEntry::AssistantMessage {
                content: "first answer".into(),
                delivered: true,
            })
    );
    assert!(
        restored
            .display_history()
            .contains(&ThreadDisplayEntry::TurnCancelled)
    );
    assert!(
        !fs::read_to_string(&case.log)
            .unwrap()
            .contains("not yet recorded")
    );
}

struct ErrorGateModel {
    started: Arc<Notify>,
    release: Arc<Notify>,
    requests: Vec<ModelRequest>,
}

impl Model for ErrorGateModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.push(request);
        self.started.notify_one();
        self.release.notified().await;
        Err(ModelError::new(
            ModelErrorKind::InvalidResponse,
            "gate failure",
        ))
    }
}

#[tokio::test]
async fn model_error_records_admitted_input_without_resampling_and_closes_admission() {
    let case = TemporaryThread::new();
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let agent = Agent::new(
        ErrorGateModel {
            started: started.clone(),
            release: release.clone(),
            requests: Vec::new(),
        },
        limits(),
        identity(),
    )
    .with_thread_store(JsonlThreadStore::open(&case.log).unwrap())
    .unwrap();
    let handle = agent.turn_input_handle();
    let observations = Arc::new(Mutex::new(Vec::new()));
    let mut agent = agent.with_run_observer(RecordAndSteer {
        handle: handle.clone(),
        observations: observations.clone(),
        steer_after_first_answer: false,
    });
    let cancellation = TurnCancellation::new();
    let send = async {
        started.notified().await;
        let turn = handle.active_turn_id().unwrap();
        assert_eq!(
            handle.steer(turn, input("pending", "preserve after failure")),
            Ok(turn)
        );
        release.notify_one();
        turn
    };
    let (result, turn) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            agent.run_turn_with_steering(input("initial", "question"), &cancellation),
            send
        )
    })
    .await
    .expect("model error gate must finish");
    assert!(matches!(
        result,
        Err(TurnError::Model {
            kind: ModelErrorKind::InvalidResponse,
            ..
        })
    ));
    assert_eq!(
        handle.steer(turn, input("late", "closed")),
        Err(SteerError::NoActiveTurn)
    );
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.requests.len(), 1);
    assert_eq!(message_texts(model.requests[0].history()), ["question"]);
    assert_eq!(
        message_texts(history.entries()),
        ["question", "preserve after failure"]
    );
    assert!(observations.lock().unwrap().iter().any(|event| matches!(
        event, RunObservation::UserMessageRecorded { input_id, .. } if input_id == "pending"
    )));
    let restored = JsonlThreadStore::open(&case.log).unwrap();
    assert_eq!(
        message_texts(restored.restored_history().entries()),
        ["question", "preserve after failure"]
    );
    assert!(
        restored
            .display_history()
            .iter()
            .any(|entry| matches!(entry, ThreadDisplayEntry::TurnFailed { .. }))
    );
}
