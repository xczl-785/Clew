use codebase_agent::collaboration_input::{
    CollaborationKind, CollaborationMessage, CollaborationSource,
};
use codebase_agent::subagents::{
    SubagentCreationError, SubagentMessageError, SubagentRuntime, SubagentState,
};
use codebase_agent::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, NoCompactor, NoTools,
    SessionIdentity, ToolExecutionRuntime, TurnInput,
};
use std::sync::{Arc, Mutex};
use tokio::sync::Notify;

fn followup(id: &str) -> CollaborationMessage {
    CollaborationMessage {
        id: id.into(),
        source: CollaborationSource {
            thread_id: "parent".into(),
            session_id: "parent-session".into(),
            turn_id: Some(1),
        },
        kind: CollaborationKind::Trigger,
        content: id.into(),
        trigger_ids: vec![],
    }
}
struct GatedModel {
    started: Arc<Notify>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
    gate_first: bool,
}
impl Model for GatedModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.lock().unwrap().push(request);
        self.started.notify_one();
        if std::mem::replace(&mut self.gate_first, false) {
            std::future::pending::<()>().await;
        }
        Ok(ModelResponse::FinalText("new answer".into()))
    }
}
type Runtime = SubagentRuntime<GatedModel, NoTools, NoCompactor>;
async fn create(
    runtime: &mut Runtime,
    id: &str,
    gate: bool,
    started: Arc<Notify>,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
) -> Result<(), SubagentCreationError> {
    runtime
        .create(
            id,
            SessionIdentity::new(id, id).unwrap(),
            TurnInput::new(id, "original").unwrap(),
            |identity| {
                Ok(Agent::new(
                    GatedModel {
                        started,
                        requests,
                        gate_first: gate,
                    },
                    AgentLimits::new(4, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .map(|_| ())
}
#[tokio::test]
async fn interrupt_then_immediate_followup_uses_a_fresh_token_and_retains_identity() {
    let mut runtime = Runtime::new("parent", 1, ToolExecutionRuntime::new(1));
    let started = Arc::new(Notify::new());
    let requests = Arc::new(Mutex::new(Vec::new()));
    create(
        &mut runtime,
        "child",
        true,
        started.clone(),
        requests.clone(),
    )
    .await
    .unwrap();
    started.notified().await;
    assert!(runtime.interrupt("child").unwrap().interrupted);
    runtime.send("child", followup("new requirement")).unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    assert_eq!(runtime.list()[0].thread_id, "child");
    let captured = requests.lock().unwrap();
    assert_eq!(captured.len(), 2);
    assert!(format!("{:?}", captured[1].history()).contains("new requirement"));
    assert!(!format!("{:?}", captured[0].history()).contains("new requirement"));
    drop(captured);
    assert!(!runtime.interrupt("child").unwrap().interrupted);
    assert_eq!(
        create(&mut runtime, "other", false, started, requests).await,
        Err(SubagentCreationError::CapacityReached)
    );
    runtime.shutdown().await;
}
#[tokio::test]
async fn close_waiter_cancellation_preserves_join_and_releases_only_after_driver_exit() {
    let mut runtime = Runtime::new("parent", 1, ToolExecutionRuntime::new(1));
    let started = Arc::new(Notify::new());
    let requests = Arc::new(Mutex::new(Vec::new()));
    create(
        &mut runtime,
        "child",
        true,
        started.clone(),
        requests.clone(),
    )
    .await
    .unwrap();
    started.notified().await;
    let first = runtime.request_close("child").unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Closing);
    assert_eq!(
        runtime.send("child", followup("rejected")),
        Err(SubagentMessageError::Unavailable)
    );
    assert!(!runtime.finish_close("child"));
    // On this current-thread executor the driver cannot run before this await.
    assert_eq!(
        create(
            &mut runtime,
            "other",
            false,
            started.clone(),
            requests.clone()
        )
        .await,
        Err(SubagentCreationError::CapacityReached)
    );
    let mut waiting = Box::pin(first.wait());
    assert!(futures::poll!(&mut waiting).is_pending());
    drop(waiting);
    let second = runtime.request_close("child").unwrap();
    let third = second.clone();
    tokio::join!(second.wait(), third.wait());
    assert!(runtime.finish_close("child"));
    assert!(!runtime.finish_close("child"));
    assert_eq!(
        runtime.interrupt("child"),
        Err(SubagentMessageError::UnknownChild)
    );
    assert_eq!(
        runtime.send("child", followup("closed")),
        Err(SubagentMessageError::UnknownChild)
    );
    create(&mut runtime, "other", false, started, requests)
        .await
        .unwrap();
    runtime.shutdown().await;
}
#[tokio::test]
async fn completed_close_is_reaped_by_creation_even_when_all_receipts_are_dropped() {
    let mut runtime = Runtime::new("parent", 1, ToolExecutionRuntime::new(1));
    let started = Arc::new(Notify::new());
    let requests = Arc::new(Mutex::new(Vec::new()));
    create(
        &mut runtime,
        "child",
        false,
        started.clone(),
        requests.clone(),
    )
    .await
    .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    drop(runtime.request_close("child"));
    // The resident driver is already waiting on its lifetime cancellation.
    tokio::task::yield_now().await;
    create(&mut runtime, "other", false, started, requests)
        .await
        .unwrap();
    runtime.shutdown().await;
}

struct ToolModel(bool);
impl Model for ToolModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        if std::mem::replace(&mut self.0, false) {
            Ok(ModelResponse::tool_call(
                codebase_agent::ToolCallIntent::new(
                    codebase_agent::ProviderCallId::new("call"),
                    "gate",
                    "{}",
                ),
            ))
        } else {
            Ok(ModelResponse::FinalText("done".into()))
        }
    }
}

struct GateTool {
    started: Arc<tokio::sync::Notify>,
    release: Arc<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>,
    executed: Arc<std::sync::atomic::AtomicUsize>,
}
impl codebase_agent::ToolExecutor for GateTool {
    fn specifications(&self) -> Vec<codebase_agent::ToolSpec> {
        vec![
            codebase_agent::ToolSpec::new("gate", "gate", serde_json::json!({}))
                .with_concurrency(codebase_agent::ToolConcurrency::Shared),
        ]
    }
    fn prepare(&mut self, _: &str, _: &str) -> codebase_agent::ToolJob {
        let started = self.started.clone();
        let release = self.release.clone();
        let executed = self.executed.clone();
        Box::new(move |_| {
            executed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            started.notify_one();
            release.lock().unwrap().recv().unwrap();
            codebase_agent::ToolResult::success("released")
        })
    }
}

#[tokio::test]
async fn interrupt_and_close_keep_late_synchronous_work_in_shared_capacity() {
    let tools = ToolExecutionRuntime::new(1);
    let started = Arc::new(Notify::new());
    let (release, receiver) = std::sync::mpsc::channel();
    let receiver = Arc::new(Mutex::new(receiver));
    let executed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut runtime =
        SubagentRuntime::<ToolModel, GateTool, NoCompactor>::new("parent", 1, tools.clone());
    runtime
        .create(
            "child",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "work").unwrap(),
            |identity| {
                Ok(Agent::with_tool_executor(
                    ToolModel(true),
                    GateTool {
                        started: started.clone(),
                        release: receiver.clone(),
                        executed: executed.clone(),
                    },
                    AgentLimits::new(3, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    started.notified().await;
    assert!(runtime.interrupt("child").unwrap().interrupted);
    runtime
        .send("child", followup("continue with new instructions"))
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    assert_eq!(tools.snapshot().running, 1);
    runtime.close("child").await.unwrap();
    assert!(runtime.list().is_empty());
    assert_eq!(
        tools.snapshot().running,
        1,
        "close drains the Agent, not an uncooperative worker"
    );
    assert_eq!(executed.load(std::sync::atomic::Ordering::SeqCst), 1);
    release.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while tools.snapshot().running != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}
