use codebase_agent::*;
mod support;
use std::sync::mpsc;
use std::time::Duration;
use support::ScriptedModel;

struct HeldTool {
    started: mpsc::Sender<()>,
    release: mpsc::Receiver<()>,
}

impl ToolExecutor for HeldTool {
    fn concurrency(&self, _: &str) -> ToolConcurrency {
        ToolConcurrency::Shared
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        let (_, empty) = mpsc::channel();
        let release = std::mem::replace(&mut self.release, empty);
        let started = self.started.clone();
        Box::new(move |_| {
            started.send(()).unwrap();
            let _ = release.recv();
            ToolResult::success("late result")
        })
    }
}

fn model() -> ScriptedModel {
    ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("call"),
            "held",
            "{}",
        )),
        ModelResponse::final_text("done"),
    ])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelled_worker_remains_owned_across_agent_replacement_until_joined() {
    let runtime = ToolExecutionRuntime::new(1);
    let (started_tx, started_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let mut old = Agent::with_tool_executor(
        model(),
        HeldTool {
            started: started_tx,
            release: release_rx,
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("old", "old").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let cancellation = TurnCancellation::new();
    let signal = cancellation.clone();
    let turn = tokio::spawn(async move {
        let result = old.run_turn_with_cancellation("question", &signal).await;
        (result, old)
    });
    started_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    cancellation.cancel();
    let (result, old) = tokio::time::timeout(Duration::from_secs(5), turn)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    let (_, _, history) = old.into_parts();
    assert_eq!(runtime.snapshot().running, 1);
    assert!(runtime.has_running_thread("old"));
    assert!(!runtime.has_running_thread("new"));
    assert_eq!(runtime.snapshot().cancellation_requested, 1);

    let mut next = Agent::with_tool_executor(
        model(),
        ScriptedTool::respond_with(ToolResult::success("new")),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("new", "new").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    next.run_turn("new question").await.unwrap();
    let (_, tools, _) = next.into_parts();
    assert!(tools.received_invocations().is_empty());
    release_tx.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while runtime.snapshot().completed != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(runtime.snapshot().running, 0);
    assert!(!runtime.has_running_thread("old"));
    assert_eq!(runtime.snapshot().detached_results, 1);
    assert!(history.entries().iter().any(|entry| matches!(entry,
        HistoryEntry::FunctionCallOutput(output) if output.content().contains("unconfirmed"))));
    assert!(!history.entries().iter().any(|entry| matches!(entry,
        HistoryEntry::FunctionCallOutput(output) if output.content() == "late result")));

    let mut recovered = Agent::with_tool_executor(
        model(),
        ScriptedTool::respond_with(ToolResult::success("new")),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("third", "third").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    recovered.run_turn("after cleanup").await.unwrap();
    let (_, tools, _) = recovered.into_parts();
    assert_eq!(tools.received_invocations().len(), 1);
    assert_eq!(runtime.snapshot().completed, 2);
}
