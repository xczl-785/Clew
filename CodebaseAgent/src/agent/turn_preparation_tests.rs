use super::*;
use std::sync::{Arc, Mutex};

struct PreparedModel {
    name: String,
    calls: Arc<Mutex<Vec<String>>>,
    next_name: Arc<Mutex<String>>,
    call_tool: bool,
}

impl Model for PreparedModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.calls.lock().unwrap().push(self.name.clone());
        if self.call_tool {
            self.call_tool = false;
            *self.next_name.lock().unwrap() = "new-config".to_owned();
            return Ok(ModelResponse::tool_call(crate::ToolCallIntent::new(
                ProviderCallId::new(format!("{}-tool", self.name)),
                "echo",
                "{}",
            )));
        }
        Ok(ModelResponse::final_text(&self.name))
    }
}

fn prepared(model: PreparedModel) -> PreparedTurn<PreparedModel, NoCompactor> {
    PreparedTurn {
        model,
        compactor: NoCompactor,
        limits: AgentLimits::new(1, 1024 * 1024).unwrap(),
        model_request_timing: None,
        usage_model_identity: None,
    }
}

#[tokio::test]
async fn preparation_runs_once_per_turn_and_keeps_internal_steps_frozen() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let name = Arc::new(Mutex::new("first-config".to_owned()));
    let preparations = Arc::new(Mutex::new(0));
    let model = PreparedModel {
        name: "must-not-sample".to_owned(),
        calls: calls.clone(),
        next_name: name.clone(),
        call_tool: false,
    };
    let load_name = name.clone();
    let load_calls = calls.clone();
    let count = preparations.clone();
    let mut agent = Agent::with_tool_executor(
        model,
        crate::ScriptedTool::respond_with(crate::ToolResult::success("tool result")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("refresh-thread", "refresh-session").unwrap(),
    )
    .with_turn_preparation(move || {
        *count.lock().unwrap() += 1;
        Ok(Some(prepared(PreparedModel {
            name: load_name.lock().unwrap().clone(),
            calls: load_calls.clone(),
            next_name: load_name.clone(),
            call_tool: true,
        })))
    });
    assert_eq!(
        agent.run_turn("first").await.unwrap().content(),
        "first-config"
    );
    assert_eq!(
        agent.run_turn("second").await.unwrap().content(),
        "new-config"
    );
    assert_eq!(*preparations.lock().unwrap(), 2);
    assert_eq!(
        *calls.lock().unwrap(),
        ["first-config", "first-config", "new-config", "new-config"]
    );
    assert_eq!(
        agent
            .history
            .entries()
            .iter()
            .filter(|e| matches!(e, HistoryEntry::UserMessage(_)))
            .count(),
        2
    );
}

// A credential worker must not survive a terminal or dropped Task just
// because the Agent retains its model while the session is idle.
#[tokio::test]
async fn model_sampling_scope_follows_task_lifetime_not_agent_lifetime() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct Scope(Arc<AtomicUsize>);
    impl Drop for Scope {
        fn drop(&mut self) {
            self.0.fetch_sub(1, Ordering::SeqCst);
        }
    }
    struct ScopedModel {
        active: Arc<AtomicUsize>,
        samples: usize,
    }
    impl Model for ScopedModel {
        fn sampling_scope(&self) -> Option<Box<dyn Send>> {
            assert_eq!(self.active.fetch_add(1, Ordering::SeqCst), 0);
            Some(Box::new(Scope(self.active.clone())))
        }
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            assert_eq!(self.active.load(Ordering::SeqCst), 1);
            self.samples += 1;
            match self.samples {
                1 => Ok(ModelResponse::tool_call(crate::ToolCallIntent::new(
                    ProviderCallId::new("step-call"),
                    "echo",
                    "{}",
                ))),
                2 => Ok(ModelResponse::final_text("done")),
                3 => Err(ModelError::new(ModelErrorKind::RequestRejected, "fixture")),
                _ => std::future::pending().await,
            }
        }
    }
    let active = Arc::new(AtomicUsize::new(0));
    let mut agent = Agent::with_tool_executor(
        ScopedModel {
            active: active.clone(),
            samples: 0,
        },
        crate::ScriptedTool::respond_with(crate::ToolResult::success("worked")),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("scope-thread", "scope-session").unwrap(),
    );
    assert_eq!(agent.run_turn("steps").await.unwrap().content(), "done");
    assert_eq!(active.load(Ordering::SeqCst), 0);
    assert!(agent.run_turn("failure").await.is_err());
    assert_eq!(active.load(Ordering::SeqCst), 0);
    let cancellation = TurnCancellation::new();
    let stop = cancellation.clone();
    let exercise = agent.run_turn_with_cancellation("cancel", &cancellation);
    let (result, ()) = tokio::join!(exercise, async {
        while active.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        stop.cancel();
    });
    assert!(matches!(result, Err(TurnError::Cancelled)));
    assert_eq!(active.load(Ordering::SeqCst), 0);

    let mut abandoned = Box::pin(agent.run_turn("abandon future"));
    assert!(futures::poll!(abandoned.as_mut()).is_pending());
    assert_eq!(active.load(Ordering::SeqCst), 1);
    drop(abandoned);
    assert_eq!(active.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn mapped_tools_preserve_the_preparation_and_unchanged_result_reuses_model() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let name = Arc::new(Mutex::new("bound".to_owned()));
    let count = Arc::new(Mutex::new(0));
    let prepared_count = count.clone();
    let mut agent = Agent::new(
        PreparedModel {
            name: "bound".to_owned(),
            calls: calls.clone(),
            next_name: name,
            call_tool: false,
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("mapped", "mapped-session").unwrap(),
    )
    .with_turn_preparation(move || {
        *prepared_count.lock().unwrap() += 1;
        Ok(None)
    })
    .map_tool_executor(|tools| tools);
    agent.run_turn("first").await.unwrap();
    agent.run_turn("second").await.unwrap();
    assert_eq!(*count.lock().unwrap(), 2);
    assert_eq!(*calls.lock().unwrap(), ["bound", "bound"]);
}

#[tokio::test]
async fn preparation_failure_preserves_history_and_retries_without_old_model() {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let name = Arc::new(Mutex::new("repaired".to_owned()));
    let model = PreparedModel {
        name: "old".to_owned(),
        calls: calls.clone(),
        next_name: name.clone(),
        call_tool: false,
    };
    let count = Arc::new(Mutex::new(0));
    let preparation_count = count.clone();
    let new_calls = calls.clone();
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("refresh-thread", "refresh-session").unwrap(),
    )
    .with_turn_preparation(move || {
        let mut count = preparation_count.lock().unwrap();
        *count += 1;
        if *count == 1 {
            return Err(ModelError::new(
                ModelErrorKind::Authentication,
                "configuration unavailable",
            ));
        }
        Ok(Some(prepared(PreparedModel {
            name: "repaired".to_owned(),
            calls: new_calls.clone(),
            next_name: name.clone(),
            call_tool: false,
        })))
    });
    assert!(matches!(
        agent.run_turn("not committed").await,
        Err(TurnError::Model {
            kind: ModelErrorKind::Authentication,
            ..
        })
    ));
    assert!(calls.lock().unwrap().is_empty());
    assert!(agent.history.entries().is_empty());
    assert!(agent.trace_records().is_empty());
    assert_eq!(agent.next_turn_id, 1);
    assert!(!agent.is_unavailable());
    assert_eq!(agent.run_turn("retry").await.unwrap().content(), "repaired");
    assert_eq!(*calls.lock().unwrap(), ["repaired"]);
    assert_eq!(agent.history.entries().len(), 2);
}

#[tokio::test]
async fn preparation_is_shared_by_initial_commit_and_collaboration_turns() {
    use crate::collaboration_input::{
        CollaborationInbox, CollaborationKind, CollaborationMessage, CollaborationSource,
    };
    let calls = Arc::new(Mutex::new(Vec::new()));
    let name = Arc::new(Mutex::new("first".to_owned()));
    let preparations = Arc::new(Mutex::new(0));
    let count = preparations.clone();
    let load_name = name.clone();
    let load_calls = calls.clone();
    let inbox = CollaborationInbox::default();
    let mut agent = Agent::new(
        PreparedModel {
            name: "old".to_owned(),
            calls: calls.clone(),
            next_name: name.clone(),
            call_tool: false,
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("child", "child-session").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_turn_preparation(move || {
        *count.lock().unwrap() += 1;
        Ok(Some(prepared(PreparedModel {
            name: load_name.lock().unwrap().clone(),
            calls: load_calls.clone(),
            next_name: load_name.clone(),
            call_tool: false,
        })))
    });
    let committed = Arc::new(Mutex::new(false));
    let observed_commit = committed.clone();
    agent
        .run_turn_with_initial_commit(
            TurnInput::new("initial", "first").unwrap(),
            &TurnCancellation::new(),
            &mut TurnExecutionReceipt::default(),
            move |_| *observed_commit.lock().unwrap() = true,
        )
        .await
        .unwrap();
    assert!(*committed.lock().unwrap());
    *name.lock().unwrap() = "next".to_owned();
    inbox
        .send(CollaborationMessage {
            id: "followup".to_owned(),
            source: CollaborationSource {
                thread_id: "parent".to_owned(),
                session_id: "parent-session".to_owned(),
                turn_id: None,
            },
            kind: CollaborationKind::Trigger,
            content: "new task".to_owned(),
            trigger_ids: vec![],
        })
        .unwrap();
    assert_eq!(
        agent
            .run_collaboration_turn(&TurnCancellation::new())
            .await
            .unwrap()
            .content(),
        "next"
    );
    assert_eq!(*preparations.lock().unwrap(), 2);
    assert_eq!(*calls.lock().unwrap(), ["first", "next"]);
}

struct CancelPreparedRequest(TurnCancellation);

impl RunObserver for CancelPreparedRequest {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if let RunObservation::Trace(record) = event
            && matches!(record.event(), TraceEvent::ModelRequested { .. })
        {
            self.0.cancel();
        }
        Ok(())
    }
}

#[tokio::test]
async fn a_prepared_request_receipt_does_not_mark_mailbox_inputs_sampled() {
    use crate::collaboration_input::{
        CollaborationInbox, CollaborationKind, CollaborationMessage, CollaborationSource,
    };
    let calls = Arc::new(Mutex::new(Vec::new()));
    let inbox = CollaborationInbox::default();
    inbox
        .send(CollaborationMessage {
            id: "followup".into(),
            source: CollaborationSource {
                thread_id: "parent".into(),
                session_id: "parent-session".into(),
                turn_id: None,
            },
            kind: CollaborationKind::Trigger,
            content: "new work".into(),
            trigger_ids: vec![],
        })
        .unwrap();
    let token = TurnCancellation::new();
    let mut agent = Agent::new(
        PreparedModel {
            name: "fixture".into(),
            calls: calls.clone(),
            next_name: Arc::default(),
            call_tool: false,
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("child", "session").unwrap(),
    )
    .with_collaboration_inbox(inbox.clone())
    .with_run_observer(CancelPreparedRequest(token.clone()));
    let mut receipt = TurnExecutionReceipt::default();

    assert!(matches!(
        agent
            .run_turn_with_initial_commit(
                TurnInput::new("initial", "work").unwrap(),
                &token,
                &mut receipt,
                |_| {},
            )
            .await,
        Err(TurnError::Cancelled)
    ));
    assert_eq!(receipt.started_turn(), Some(TurnId(1)));
    assert!(receipt.model_request_prepared());
    assert!(!receipt.model_sampling_started());
    assert!(calls.lock().unwrap().is_empty());
    assert!(inbox.take_sampled_trigger_ids().is_empty());
    assert!(inbox.has_pending_trigger());

    // A later attempt that never starts must not expose these facts again.
    assert!(matches!(
        agent
            .run_collaboration_turn_with_receipt(&token, &mut receipt)
            .await,
        Err(TurnError::Cancelled)
    ));
    assert_eq!(receipt.started_turn(), None);
    assert!(!receipt.model_request_prepared());
    assert!(!receipt.model_sampling_started());
}
