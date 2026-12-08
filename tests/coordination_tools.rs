use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, SessionIdentity,
    ToolCallContext, ToolCallIntent, ToolConcurrency, ToolExecutionRuntime, ToolExecutor, ToolJob,
    ToolResult, ToolSpec, TurnCancellation,
};
use codebase_agent::{ToolExecutionKind, ToolFuture};
use std::sync::Arc;
use tokio::sync::Notify;
mod support;
use support::ScriptedModel;

struct WaitingTool {
    started: Arc<Notify>,
    release: Arc<Notify>,
}
impl ToolExecutor for WaitingTool {
    fn specifications(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::new("wait", "coordinate", serde_json::json!({}))
                .with_concurrency(ToolConcurrency::Shared)
                .with_execution_kind(ToolExecutionKind::Coordination),
        ]
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        panic!("coordination must not use worker path")
    }
    fn prepare_coordination(
        &mut self,
        _: &str,
        _: &str,
        context: ToolCallContext<'_>,
        _: TurnCancellation,
    ) -> ToolFuture {
        assert_eq!(context.identity.thread_id().as_str(), "parent");
        let started = self.started.clone();
        let release = self.release.clone();
        Box::pin(async move {
            started.notify_one();
            release.notified().await;
            ToolResult::success("ready")
        })
    }
}
struct WorkTool;
impl ToolExecutor for WorkTool {
    fn specifications(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::new("work", "work", serde_json::json!({}))
                .with_concurrency(ToolConcurrency::Shared),
        ]
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        Box::new(|_| ToolResult::success("evidence"))
    }
}
fn model(tool: &str) -> ScriptedModel {
    ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(ProviderCallId::new("call"), tool, "{}")),
        ModelResponse::final_text("done"),
    ])
}
#[tokio::test]
async fn coordination_wait_does_not_take_the_only_repository_worker_slot() {
    let runtime = ToolExecutionRuntime::new(1);
    let started = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let mut parent = Agent::with_tool_executor(
        model("wait"),
        WaitingTool {
            started: started.clone(),
            release: release.clone(),
        },
        AgentLimits::new(1, 100_000).unwrap(),
        SessionIdentity::new("parent", "p").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let mut child = Agent::with_tool_executor(
        model("work"),
        WorkTool,
        AgentLimits::new(1, 100_000).unwrap(),
        SessionIdentity::new("child", "c").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let parent_task = tokio::spawn(async move {
        parent.run_turn("wait").await.unwrap();
        parent
    });
    started.notified().await;
    child.run_turn("read").await.unwrap();
    release.notify_one();
    parent_task.await.unwrap();
    let (_, _, history) = child.into_parts();
    assert!(history.entries().iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if !output.is_error() && output.content() == "evidence")));
}

#[tokio::test]
async fn cancelling_coordination_drops_its_future_and_records_one_output() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    struct DropSignal(Arc<AtomicUsize>);
    impl Drop for DropSignal {
        fn drop(&mut self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    struct PendingTool {
        started: Arc<Notify>,
        dropped: Arc<AtomicUsize>,
    }
    impl ToolExecutor for PendingTool {
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![
                ToolSpec::new("wait", "coordinate", serde_json::json!({}))
                    .with_execution_kind(ToolExecutionKind::Coordination),
            ]
        }
        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            panic!("not a worker")
        }
        fn prepare_coordination(
            &mut self,
            _: &str,
            _: &str,
            _: ToolCallContext<'_>,
            _: TurnCancellation,
        ) -> ToolFuture {
            let started = self.started.clone();
            let guard = DropSignal(self.dropped.clone());
            Box::pin(async move {
                let _guard = guard;
                started.notify_one();
                std::future::pending::<ToolResult>().await
            })
        }
    }
    let started = Arc::new(Notify::new());
    let dropped = Arc::new(AtomicUsize::new(0));
    let runtime = ToolExecutionRuntime::new(1);
    let mut agent = Agent::with_tool_executor(
        model("wait"),
        PendingTool {
            started: started.clone(),
            dropped: dropped.clone(),
        },
        AgentLimits::new(1, 100_000).unwrap(),
        SessionIdentity::new("parent", "p").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let cancellation = TurnCancellation::new();
    let task_cancellation = cancellation.clone();
    let task = tokio::spawn(async move {
        let result = agent
            .run_turn_with_cancellation("wait", &task_cancellation)
            .await;
        (agent, result)
    });
    started.notified().await;
    assert_eq!(runtime.snapshot().running, 0);
    cancellation.cancel();
    let (agent, result) = task.await.unwrap();
    assert!(matches!(result, Err(codebase_agent::TurnError::Cancelled)));
    assert_eq!(dropped.load(Ordering::SeqCst), 1);
    let (_, _, history) = agent.into_parts();
    let outputs: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), 1);
    assert!(outputs[0].is_error());
    assert_eq!(runtime.snapshot().running, 0);
}
