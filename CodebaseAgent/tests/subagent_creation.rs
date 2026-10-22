use codebase_agent::subagents::{SubagentCreationError, SubagentRuntime, SubagentState};
use codebase_agent::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, NoCompactor, NoTools,
    SessionIdentity, ToolExecutionRuntime, TurnInput,
};
use std::sync::Arc;
use tokio::sync::Semaphore;

struct GatedModel(Arc<Semaphore>);
impl Model for GatedModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.acquire().await.unwrap().forget();
        Ok(ModelResponse::FinalText("child result".into()))
    }
}

#[tokio::test]
async fn creation_returns_before_sampling_finishes_and_idle_retains_capacity() {
    let gate = Arc::new(Semaphore::new(0));
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |identity| {
                Ok(Agent::new(
                    GatedModel(gate.clone()),
                    AgentLimits::new(2, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Running);
    let rejected = runtime
        .create(
            "second",
            SessionIdentity::new("child2", "session2").unwrap(),
            TurnInput::new("initial2", "investigate").unwrap(),
            |_| panic!("capacity must precede factory"),
        )
        .await;
    assert_eq!(rejected, Err(SubagentCreationError::CapacityReached));
    gate.add_permits(1);
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    assert_eq!(runtime.list().len(), 1);
    runtime.close("child").await.unwrap();
    assert!(runtime.list().is_empty());
}

#[tokio::test]
async fn factory_failure_releases_reservation_and_zero_disables_creation() {
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    let result = runtime
        .create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |_| Err("assembly failed".into()),
        )
        .await;
    assert_eq!(
        result,
        Err(SubagentCreationError::Preparation("assembly failed".into()))
    );
    assert!(runtime.list().is_empty());
    let mut disabled = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        0,
        ToolExecutionRuntime::new(2),
    );
    assert_eq!(
        disabled
            .create(
                "research",
                SessionIdentity::new("child", "session").unwrap(),
                TurnInput::new("initial", "investigate").unwrap(),
                |_| panic!("disabled")
            )
            .await,
        Err(SubagentCreationError::CapacityReached)
    );
}

#[tokio::test]
async fn dropping_creation_wait_keeps_admitted_child_owned() {
    let gate = Arc::new(Semaphore::new(0));
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    {
        let creation = runtime.create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |identity| {
                Ok(Agent::new(
                    GatedModel(gate.clone()),
                    AgentLimits::new(2, 100000).unwrap(),
                    identity,
                ))
            },
        );
        tokio::pin!(creation);
        assert!(futures::poll!(&mut creation).is_pending());
        // On this current-thread runtime the worker has not yet run: admission
        // happened but the caller disappears before the commit acknowledgement.
    }
    assert_eq!(runtime.list().len(), 1);
    gate.add_permits(1);
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Idle);
    runtime.shutdown().await;
    assert!(runtime.list().is_empty());
}

#[tokio::test]
async fn two_children_progress_independently_and_names_are_unique() {
    let gate_a = Arc::new(Semaphore::new(0));
    let gate_b = Arc::new(Semaphore::new(0));
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        2,
        ToolExecutionRuntime::new(2),
    );
    for (name, gate) in [("a", gate_a.clone()), ("b", gate_b.clone())] {
        runtime
            .create(
                name,
                SessionIdentity::new(name, name).unwrap(),
                TurnInput::new(name, name).unwrap(),
                |identity| {
                    Ok(Agent::new(
                        GatedModel(gate),
                        AgentLimits::new(2, 100000).unwrap(),
                        identity,
                    ))
                },
            )
            .await
            .unwrap();
    }
    assert_eq!(
        runtime
            .create(
                "a",
                SessionIdentity::new("other", "other").unwrap(),
                TurnInput::new("input", "work").unwrap(),
                |_| panic!("duplicate name")
            )
            .await,
        Err(SubagentCreationError::DuplicateName)
    );
    gate_b.add_permits(1);
    runtime.wait_for_turn("b").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Running);
    assert_eq!(runtime.list()[1].state, SubagentState::Idle);
    runtime.close("a").await.unwrap();
    runtime.close("b").await.unwrap();
}

#[tokio::test]
async fn factory_cannot_substitute_a_different_identity() {
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    let result = runtime
        .create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |_| {
                Ok(Agent::new(
                    GatedModel(Arc::new(Semaphore::new(0))),
                    AgentLimits::new(2, 100000).unwrap(),
                    SessionIdentity::new("other", "session").unwrap(),
                ))
            },
        )
        .await;
    assert_eq!(result, Err(SubagentCreationError::IdentityMismatch));
    assert!(runtime.list().is_empty());
}

struct PanicModel(Arc<tokio::sync::Notify>);
impl Drop for PanicModel {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

struct FailingObserver(Arc<std::sync::atomic::AtomicUsize>);
impl codebase_agent::RunObserver for FailingObserver {
    fn observe(
        &mut self,
        _: &codebase_agent::RunObservation,
    ) -> Result<(), codebase_agent::ObservationDeliveryError> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Err(codebase_agent::ObservationDeliveryError)
    }
}

#[tokio::test]
async fn creation_preserves_observer_and_does_not_depend_on_its_delivery() {
    let observations = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |identity| {
                Ok(Agent::new(
                    GatedModel(Arc::new(Semaphore::new(0))),
                    AgentLimits::new(2, 100000).unwrap(),
                    identity,
                )
                .with_run_observer(FailingObserver(observations.clone())))
            },
        )
        .await
        .unwrap();
    assert!(observations.load(std::sync::atomic::Ordering::SeqCst) > 0);
    runtime.shutdown().await;
}

struct DropModel(Arc<tokio::sync::Notify>);
impl Model for DropModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        std::future::pending().await
    }
}
impl Drop for DropModel {
    fn drop(&mut self) {
        self.0.notify_one();
    }
}

#[tokio::test]
async fn dropping_owner_cancels_and_reaps_active_child() {
    let dropped = Arc::new(tokio::sync::Notify::new());
    let mut runtime = SubagentRuntime::<DropModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |identity| {
                Ok(Agent::new(
                    DropModel(dropped.clone()),
                    AgentLimits::new(2, 100000).unwrap(),
                    identity,
                ))
            },
        )
        .await
        .unwrap();
    drop(runtime);
    tokio::time::timeout(std::time::Duration::from_secs(2), dropped.notified())
        .await
        .expect("owner drop must drain its child");
}

impl Model for PanicModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        panic!("test worker unwind")
    }
}

#[tokio::test]
async fn worker_panic_after_commit_does_not_rewrite_creation_success() {
    let unwound = Arc::new(tokio::sync::Notify::new());
    let mut runtime = SubagentRuntime::<PanicModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    {
        let creation = runtime.create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "investigate").unwrap(),
            |identity| {
                Ok(Agent::new(
                    PanicModel(unwound.clone()),
                    AgentLimits::new(2, 100000).unwrap(),
                    identity,
                ))
            },
        );
        tokio::pin!(creation);
        assert!(futures::poll!(&mut creation).is_pending());
        // Wait for the model's unwind. The current-thread worker finishes before
        // this task resumes, so both ACK and JoinError are ready on the next poll.
        unwound.notified().await;
        creation.await.unwrap();
    }
    assert_eq!(runtime.list()[0].state, SubagentState::Failed);
    runtime.wait_for_turn("child").await.unwrap();
    assert_eq!(runtime.list()[0].state, SubagentState::Failed);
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
async fn children_cannot_bypass_shared_tool_capacity() {
    let tools = ToolExecutionRuntime::new(1);
    let started = Arc::new(tokio::sync::Notify::new());
    let (release, receiver) = std::sync::mpsc::channel();
    let receiver = Arc::new(std::sync::Mutex::new(receiver));
    let executed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let mut runtime =
        SubagentRuntime::<ToolModel, GateTool, NoCompactor>::new("parent", 2, tools.clone());
    for name in ["a", "b"] {
        runtime
            .create(
                name,
                SessionIdentity::new(name, name).unwrap(),
                TurnInput::new(name, name).unwrap(),
                |identity| {
                    Ok(Agent::with_tool_executor(
                        ToolModel(true),
                        GateTool {
                            started: started.clone(),
                            release: receiver.clone(),
                            executed: executed.clone(),
                        },
                        AgentLimits::new(2, 100000).unwrap(),
                        identity,
                    ))
                },
            )
            .await
            .unwrap();
        if name == "a" {
            started.notified().await;
        }
    }
    runtime.wait_for_turn("b").await.unwrap();
    assert_eq!(tools.snapshot().running, 1);
    assert_eq!(executed.load(std::sync::atomic::Ordering::SeqCst), 1);
    release.send(()).unwrap();
    runtime.wait_for_turn("a").await.unwrap();
    assert_eq!(tools.snapshot().running, 0);
    runtime.shutdown().await;
}
