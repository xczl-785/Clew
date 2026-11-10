use codebase_agent::collaboration_input::*;
use codebase_agent::{Agent, AgentLimits, SessionIdentity, TurnCancellation};
mod support;
use support::ScriptedModel;
#[tokio::test]
async fn collaboration_turn_consumes_trigger_without_fabricating_a_user_prompt() {
    let inbox = CollaborationInbox::new(4);
    inbox
        .send(CollaborationMessage {
            id: "m1".into(),
            source: CollaborationSource {
                thread_id: "parent".into(),
                session_id: "ps".into(),
                turn_id: Some(1),
            },
            kind: CollaborationKind::Trigger,
            content: "inspect evidence".into(),
            trigger_ids: vec![],
        })
        .unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("done"),
        AgentLimits::new(1, 100000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    agent
        .run_collaboration_turn(&TurnCancellation::new())
        .await
        .unwrap();
    assert!(!inbox.has_pending_trigger());
    assert_eq!(inbox.take_sampled_trigger_ids(), ["m1"]);
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests()[0].history().len(), 1);
    assert!(format!("{:?}", history.entries()).contains("parent"));
}

fn message(id: &str, kind: CollaborationKind) -> CollaborationMessage {
    CollaborationMessage {
        id: id.into(),
        source: CollaborationSource {
            thread_id: "parent".into(),
            session_id: "ps".into(),
            turn_id: Some(9),
        },
        kind,
        content: format!("content-{id}"),
        trigger_ids: vec![],
    }
}
struct LateMessage {
    inbox: CollaborationInbox,
    kind: CollaborationKind,
    sent: bool,
}
impl codebase_agent::RunObserver for LateMessage {
    fn observe(
        &mut self,
        event: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if matches!(event, codebase_agent::RunObservation::TurnFinishing { .. }) && !self.sent {
            self.sent = true;
            self.inbox.send(message("late", self.kind)).unwrap();
        }
        Ok(())
    }
}
#[tokio::test]
async fn extremely_late_ordinary_message_waits_for_next_explicit_turn() {
    let inbox = CollaborationInbox::default();
    let mut agent = Agent::new(
        ScriptedModel::from_responses([
            codebase_agent::ModelResponse::final_text("first"),
            codebase_agent::ModelResponse::final_text("second"),
        ]),
        AgentLimits::new(1, 100000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_run_observer(LateMessage {
        inbox: inbox.clone(),
        kind: CollaborationKind::Message,
        sent: false,
    });
    agent.run_turn("initial").await.unwrap();
    assert!(inbox.has_pending());
    assert!(!inbox.has_pending_trigger());
    agent.run_turn("next").await.unwrap();
    let (model, _, _) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert!(!format!("{:?}", model.received_requests()[0].history()).contains("content-late"));
    assert!(format!("{:?}", model.received_requests()[1].history()).contains("content-late"));
}
#[tokio::test]
async fn extremely_late_trigger_remains_a_continuation_obligation() {
    let inbox = CollaborationInbox::default();
    let mut agent = Agent::new(
        ScriptedModel::from_responses([
            codebase_agent::ModelResponse::final_text("first"),
            codebase_agent::ModelResponse::final_text("second"),
        ]),
        AgentLimits::new(1, 100000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_run_observer(LateMessage {
        inbox: inbox.clone(),
        kind: CollaborationKind::Trigger,
        sent: false,
    });
    agent.run_turn("initial").await.unwrap();
    assert!(inbox.has_pending_trigger());
    assert!(inbox.take_sampled_trigger_ids().is_empty());
    agent
        .run_collaboration_turn(&TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(inbox.take_sampled_trigger_ids(), ["late"]);
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(
        format!("{:?}", history.entries())
            .matches("content-late")
            .count(),
        1
    );
}
#[tokio::test]
async fn capacity_failure_does_not_claim_trigger_sampling_or_duplicate_its_history() {
    let inbox = CollaborationInbox::default();
    inbox
        .send(message("large", CollaborationKind::Trigger))
        .unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("unused"),
        AgentLimits::new(1, 1).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    assert!(
        agent
            .run_collaboration_turn(&TurnCancellation::new())
            .await
            .is_err()
    );
    assert!(inbox.has_pending_trigger());
    assert!(inbox.take_sampled_trigger_ids().is_empty());
    assert!(
        agent
            .run_collaboration_turn(&TurnCancellation::new())
            .await
            .is_err()
    );
    let (model, _, history) = agent.into_parts();
    assert!(model.received_requests().is_empty());
    assert_eq!(
        format!("{:?}", history.entries())
            .matches("content-large")
            .count(),
        1
    );
}
#[tokio::test]
async fn mailbox_wait_observes_admission_before_registration_and_rejects_overflow() {
    let inbox = CollaborationInbox::new(1);
    let baseline = inbox.activity();
    inbox
        .send(message("one", CollaborationKind::Message))
        .unwrap();
    inbox.changed(baseline).await;
    assert_eq!(
        inbox.send(message("one", CollaborationKind::Message)),
        Err(CollaborationError::Duplicate)
    );
    assert_eq!(
        inbox.send(message("two", CollaborationKind::Message)),
        Err(CollaborationError::Full)
    );
    inbox.close();
    assert_eq!(
        inbox.send(message("two", CollaborationKind::Message)),
        Err(CollaborationError::Closed)
    );
}

struct CancelBeforeSampling(codebase_agent::TurnCancellation);
impl codebase_agent::RunObserver for CancelBeforeSampling {
    fn observe(
        &mut self,
        event: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if matches!(event,codebase_agent::RunObservation::Trace(record) if matches!(record.event(),codebase_agent::TraceEvent::ModelRequested{..}))
        {
            self.0.cancel();
        }
        Ok(())
    }
}
#[tokio::test]
async fn cancellation_before_sampling_preserves_the_recorded_trigger_obligation() {
    let inbox = CollaborationInbox::default();
    inbox
        .send(message("cancel", CollaborationKind::Trigger))
        .unwrap();
    let cancellation = TurnCancellation::new();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("unused"),
        AgentLimits::new(1, 100000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_run_observer(CancelBeforeSampling(cancellation.clone()));
    assert!(agent.run_collaboration_turn(&cancellation).await.is_err());
    assert!(inbox.has_pending_trigger());
    assert!(inbox.take_sampled_trigger_ids().is_empty());
    let (model, _, history) = agent.into_parts();
    assert!(model.received_requests().is_empty());
    assert_eq!(history.entries().len(), 1);
}

struct RetainingCompactor {
    inbox: CollaborationInbox,
}
impl codebase_agent::Compactor for RetainingCompactor {
    async fn compact(
        &mut self,
        request: &codebase_agent::ModelRequest,
    ) -> Result<String, codebase_agent::CompactionError> {
        assert!(!format!("{:?}", request.history()).contains("content-retain-original"));
        self.inbox
            .send(message("during-compact", CollaborationKind::Message))
            .unwrap();
        Ok("short summary deliberately omitting the new requirement".into())
    }
}
struct SendAfterTool {
    inbox: CollaborationInbox,
}
impl codebase_agent::RunObserver for SendAfterTool {
    fn observe(
        &mut self,
        event: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if matches!(event,codebase_agent::RunObservation::Trace(record) if matches!(record.event(),codebase_agent::TraceEvent::ModelReturnedToolCalls{..}))
        {
            self.inbox
                .send(message("retain-original", CollaborationKind::Trigger))
                .unwrap();
        }
        Ok(())
    }
}
#[tokio::test]
async fn compaction_preserves_unsampled_input_as_original_message_and_checkpoint_tail() {
    let root = std::env::temp_dir().join(format!(
        "collaboration-compact-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("repo")).unwrap();
    let repo = codebase_agent::RepositoryBinding::new(root.join("repo")).unwrap();
    let path = root.join("thread.jsonl");
    let store = codebase_agent::JsonlThreadStore::create(&path, "child", &repo).unwrap();
    let inbox = CollaborationInbox::default();
    let model = ScriptedModel::from_responses([
        codebase_agent::ModelResponse::tool_calls([codebase_agent::ToolCallIntent::new(
            codebase_agent::ProviderCallId::new("call"),
            "unknown",
            "{}",
        )])
        .unwrap(),
        codebase_agent::ModelResponse::final_text("done"),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 100000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_collaboration_inbox(inbox.clone())
    .with_run_observer(SendAfterTool {
        inbox: inbox.clone(),
    })
    .with_auto_compactor(
        RetainingCompactor {
            inbox: inbox.clone(),
        },
        1,
    )
    .unwrap();
    agent.run_turn("large history ".repeat(500)).await.unwrap();
    let (model, _, _) = agent.into_parts();
    let second = model.received_requests()[1].history();
    assert!(second.iter().any(|entry|matches!(entry,codebase_agent::HistoryEntry::UserMessage(text) if text.contains("content-retain-original"))),"original pending input must reach execution sampling outside the summary");
    assert_eq!(
        format!("{second:?}")
            .matches("content-retain-original")
            .count(),
        1
    );
    assert_eq!(
        format!("{second:?}")
            .matches("content-during-compact")
            .count(),
        1
    );
    assert_eq!(inbox.take_sampled_trigger_ids(), ["retain-original"]);
    let reopened = codebase_agent::JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        format!("{:?}", reopened.restored_history().entries())
            .matches("content-retain-original")
            .count(),
        1
    );
    let log = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        log.matches("\"event\":\"collaboration_message\"").count(),
        2
    );
    drop(reopened);
    std::fs::remove_dir_all(root).unwrap();
}

struct BusyFinalModel {
    started: std::sync::Arc<tokio::sync::Notify>,
    release: std::sync::Arc<tokio::sync::Semaphore>,
    requests: Vec<codebase_agent::ModelRequest>,
}
impl codebase_agent::Model for BusyFinalModel {
    async fn sample(
        &mut self,
        request: codebase_agent::ModelRequest,
    ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
        self.requests.push(request);
        if self.requests.len() == 1 {
            self.started.notify_one();
            self.release.acquire().await.unwrap().forget();
        }
        Ok(codebase_agent::ModelResponse::final_text("answer"))
    }
}
#[tokio::test]
async fn followup_arriving_before_final_response_is_sampled_in_the_same_turn() {
    let inbox = CollaborationInbox::default();
    let started = std::sync::Arc::new(tokio::sync::Notify::new());
    let release = std::sync::Arc::new(tokio::sync::Semaphore::new(0));
    let mut agent = Agent::new(
        BusyFinalModel {
            started: started.clone(),
            release: release.clone(),
            requests: vec![],
        },
        AgentLimits::new(1, 100000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone());
    let send = async {
        started.notified().await;
        inbox
            .send(message("busy-final", CollaborationKind::Trigger))
            .unwrap();
        release.add_permits(1);
    };
    let (result, ()) = tokio::join!(agent.run_turn("initial"), send);
    result.unwrap();
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .filter(|record| matches!(
                record.event(),
                codebase_agent::TraceEvent::TurnStarted { .. }
            ))
            .count(),
        1
    );
    let (model, _, _) = agent.into_parts();
    assert_eq!(model.requests.len(), 2);
    assert!(format!("{:?}", model.requests[1].history()).contains("content-busy-final"));
    assert!(!inbox.has_pending_trigger());
}

struct SendLargeAfterTool(CollaborationInbox);
impl codebase_agent::RunObserver for SendLargeAfterTool {
    fn observe(
        &mut self,
        event: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        if matches!(event,codebase_agent::RunObservation::Trace(record) if matches!(record.event(),codebase_agent::TraceEvent::ModelReturnedToolCalls{..}))
        {
            let mut large = message("large-tail", CollaborationKind::Trigger);
            large.content = "x".repeat(20000);
            self.0.send(large).unwrap();
        }
        Ok(())
    }
}
#[tokio::test]
async fn preserved_collaboration_tail_counts_toward_compaction_capacity() {
    let root = std::env::temp_dir().join(format!(
        "collaboration-capacity-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(root.join("repo")).unwrap();
    let repo = codebase_agent::RepositoryBinding::new(root.join("repo")).unwrap();
    let path = root.join("thread.jsonl");
    let store = codebase_agent::JsonlThreadStore::create(&path, "child", &repo).unwrap();
    let inbox = CollaborationInbox::default();
    let model = ScriptedModel::from_responses([codebase_agent::ModelResponse::tool_calls([
        codebase_agent::ToolCallIntent::new(
            codebase_agent::ProviderCallId::new("call"),
            "unknown",
            "{}",
        ),
    ])
    .unwrap()]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 15000).unwrap(),
        SessionIdentity::new("child", "cs").unwrap(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_collaboration_inbox(inbox.clone())
    .with_run_observer(SendLargeAfterTool(inbox.clone()))
    .with_auto_compactor(
        RetainingCompactor {
            inbox: inbox.clone(),
        },
        1,
    )
    .unwrap();
    assert!(matches!(
        agent.run_turn("history ".repeat(700)).await,
        Err(codebase_agent::TurnError::ContextLimitExceededAfterCompaction { .. })
    ));
    assert!(inbox.has_pending_trigger());
    assert!(inbox.take_sampled_trigger_ids().is_empty());
    let (model, _, _) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    assert!(
        !std::fs::read_to_string(&path)
            .unwrap()
            .contains("collaboration_compaction_checkpoint")
    );
    std::fs::remove_dir_all(root).unwrap();
}
