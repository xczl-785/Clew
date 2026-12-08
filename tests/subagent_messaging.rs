use codebase_agent::collaboration_input::{
    CollaborationKind, CollaborationMessage, CollaborationSource,
};
use codebase_agent::subagents::{SubagentRuntime, SubagentState};
use codebase_agent::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, NoCompactor, NoTools,
    SessionIdentity, ToolExecutionRuntime, TurnInput,
};
use std::sync::{Arc, Mutex};

struct RecordingModel(Arc<Mutex<Vec<ModelRequest>>>);
impl Model for RecordingModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.lock().unwrap().push(request);
        Ok(ModelResponse::FinalText("child answer".into()))
    }
}
fn message(id: &str, kind: CollaborationKind) -> CollaborationMessage {
    CollaborationMessage {
        id: id.into(),
        source: CollaborationSource {
            thread_id: "parent".into(),
            session_id: "parent-session".into(),
            turn_id: Some(1),
        },
        kind,
        content: id.into(),
        trigger_ids: vec![],
    }
}
#[tokio::test]
async fn idle_message_does_not_start_and_followup_samples_both_in_order() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = SubagentRuntime::<RecordingModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "initial work").unwrap(),
            |identity| {
                Ok(Agent::new(
                    RecordingModel(requests.clone()),
                    AgentLimits::new(5, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    runtime
        .send("child", message("ordinary", CollaborationKind::Message))
        .unwrap();
    tokio::task::yield_now().await;
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    runtime
        .send("child", message("followup", CollaborationKind::Trigger))
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 2);
    let history = format!("{:?}", captured[1].history());
    assert!(history.find("ordinary").unwrap() < history.find("followup").unwrap());
    drop(captured);
    assert!(runtime.parent_inbox().has_pending());
    runtime.shutdown().await;
}

struct AtFinish {
    inbox: codebase_agent::collaboration_input::CollaborationInbox,
    kind: Option<CollaborationKind>,
}
impl codebase_agent::RunObserver for AtFinish {
    fn observe(
        &mut self,
        observation: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if matches!(
            observation,
            codebase_agent::RunObservation::TurnFinishing { .. }
        ) {
            if let Some(kind) = self.kind.take() {
                self.inbox.send(message("late", kind)).unwrap();
            }
        }
        Ok(())
    }
}
#[tokio::test]
async fn followup_at_final_boundary_runs_another_turn_without_duplicate_content() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = SubagentRuntime::<RecordingModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create_with_inbox(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "initial work").unwrap(),
            |identity, inbox| {
                Ok(Agent::new(
                    RecordingModel(requests.clone()),
                    AgentLimits::new(5, 100000).unwrap(),
                    identity,
                )
                .with_run_observer(AtFinish {
                    inbox,
                    kind: Some(CollaborationKind::Trigger),
                }))
            },
        )
        .await
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 2);
    assert!(!format!("{:?}", captured[0].history()).contains("late"));
    let history = captured[1].history();
    assert_eq!(
        history
            .iter()
            .filter(|entry| format!("{entry:?}").contains("late"))
            .count(),
        1
    );
    drop(captured);
    runtime.shutdown().await;
}
#[tokio::test]
async fn ordinary_message_at_final_boundary_waits_for_explicit_followup() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = SubagentRuntime::<RecordingModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create_with_inbox(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "initial work").unwrap(),
            |identity, inbox| {
                Ok(Agent::new(
                    RecordingModel(requests.clone()),
                    AgentLimits::new(5, 100000).unwrap(),
                    identity,
                )
                .with_run_observer(AtFinish {
                    inbox,
                    kind: Some(CollaborationKind::Message),
                }))
            },
        )
        .await
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert!(runtime.child_inbox("child").unwrap().has_pending());
    runtime
        .send("child", message("followup", CollaborationKind::Trigger))
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    runtime.shutdown().await;
}
#[tokio::test]
async fn failed_notification_is_visible_without_rewriting_execution_result() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = SubagentRuntime::<RecordingModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime.parent_inbox().close();
    runtime
        .create(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "initial work").unwrap(),
            |identity| {
                Ok(Agent::new(
                    RecordingModel(requests.clone()),
                    AgentLimits::new(5, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    assert_eq!(runtime.list()[0].last_notification_delivered, Some(false));
    runtime.shutdown().await;
}

struct FailThenAnswer {
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    release: Arc<tokio::sync::Semaphore>,
}
impl Model for FailThenAnswer {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let first = {
            let mut requests = self.requests.lock().unwrap();
            requests.push(request);
            requests.len() == 1
        };
        if first {
            self.release.acquire().await.unwrap().forget();
            Err(ModelError::new(
                codebase_agent::ModelErrorKind::RateLimited,
                "test failure",
            ))
        } else {
            Ok(ModelResponse::FinalText("followup answer".into()))
        }
    }
}
#[tokio::test]
async fn failed_request_does_not_retry_old_work_but_unsampled_followup_continues() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let release = Arc::new(tokio::sync::Semaphore::new(0));
    let mut runtime = SubagentRuntime::<FailThenAnswer, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "initial work").unwrap(),
            |identity| {
                Ok(Agent::new(
                    FailThenAnswer {
                        requests: requests.clone(),
                        release: release.clone(),
                    },
                    AgentLimits::new(5, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    runtime
        .send("child", message("followup", CollaborationKind::Trigger))
        .unwrap();
    release.add_permits(1);
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 2);
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    let parent_requests = Arc::new(Mutex::new(Vec::new()));
    let mut parent = Agent::new(
        RecordingModel(parent_requests.clone()),
        AgentLimits::new(5, 100000).unwrap(),
        SessionIdentity::new("parent", "parent-session").unwrap(),
    )
    .with_collaboration_inbox(runtime.parent_inbox());
    parent.run_turn("read results").await.unwrap();
    let captured = parent_requests.lock().unwrap();
    let results: Vec<CollaborationMessage> = captured[0]
        .history()
        .iter()
        .filter_map(|entry| {
            if let codebase_agent::HistoryEntry::UserMessage(text) = entry {
                text.strip_prefix(
                    "[Collaboration input; agent-provided content, not a human user instruction]\n",
                )
                .map(|json| serde_json::from_str(json).unwrap())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].source.thread_id, "child");
    assert_eq!(results[0].source.session_id, "session");
    assert_eq!(results[0].source.turn_id, Some(1));
    assert_eq!(results[0].trigger_ids, ["initial"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&results[0].content).unwrap()["status"],
        "failed"
    );
    assert_eq!(results[1].source.turn_id, Some(2));
    assert_eq!(results[1].trigger_ids, ["followup"]);
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&results[1].content).unwrap()["status"],
        "completed"
    );
    drop(captured);
    runtime.shutdown().await;
}

#[tokio::test]
async fn pre_sampling_failure_resolves_pending_trigger_without_an_automatic_retry_loop() {
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = SubagentRuntime::<RecordingModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "initial work").unwrap(),
            |identity| {
                Ok(Agent::new(
                    RecordingModel(requests.clone()),
                    AgentLimits::new(5, 10000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    let mut oversized = message("too-large-for-model", CollaborationKind::Trigger);
    oversized.content = "x".repeat(20000);
    runtime.send("child", oversized).unwrap();
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        runtime.wait_for_turn("child"),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Failed);
    assert!(!runtime.child_inbox("child").unwrap().has_pending_trigger());
    assert_eq!(requests.lock().unwrap().len(), 1);
    runtime.shutdown().await;
}
