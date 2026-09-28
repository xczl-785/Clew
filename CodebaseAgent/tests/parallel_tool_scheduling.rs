//! Practice 0005 M0 acceptance tests. Gates, rather than elapsed time, determine
//! execution order. The timeout is only a deadlock watchdog.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ObservationDeliveryError, ProviderCallId,
    RunObservation, RunObserver, SessionIdentity, ToolCallIntent, ToolExecutor, ToolJob,
    ToolResult, TraceEvent, TurnCancellation, TurnError,
};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

mod support;
use support::ScriptedModel;

#[derive(Default)]
struct ExecutionCounts {
    running: AtomicUsize,
    maximum: AtomicUsize,
}

struct RunningCall(Arc<ExecutionCounts>);

impl Drop for RunningCall {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::SeqCst);
    }
}

struct GatedTools {
    gates: BTreeMap<String, mpsc::Receiver<ToolResult>>,
    started: UnboundedSender<String>,
    counts: Arc<ExecutionCounts>,
    exclusive: BTreeSet<String>,
}

impl ToolExecutor for GatedTools {
    fn concurrency(&self, tool_name: &str) -> codebase_agent::ToolConcurrency {
        if self.exclusive.contains(tool_name) {
            codebase_agent::ToolConcurrency::Exclusive
        } else {
            codebase_agent::ToolConcurrency::Shared
        }
    }

    fn prepare(&mut self, name: &str, _arguments: &str) -> ToolJob {
        let gate = self.gates.remove(name).expect("one job per test call");
        let name = name.to_owned();
        let started = self.started.clone();
        let counts = self.counts.clone();
        Box::new(move |_cancellation| {
            let running = counts.running.fetch_add(1, Ordering::SeqCst) + 1;
            counts.maximum.fetch_max(running, Ordering::SeqCst);
            let _running = RunningCall(counts);
            // Deliberately ignores cancellation: the harness must be able to
            // isolate a worker that has not stopped. Dropping a gate releases it.
            let _ = started.send(name);
            gate.recv()
                .unwrap_or_else(|_| ToolResult::failure("test gate released during cleanup"))
        })
    }
}

struct Gates {
    release: BTreeMap<String, mpsc::Sender<ToolResult>>,
    started: UnboundedReceiver<String>,
    counts: Arc<ExecutionCounts>,
}

impl Gates {
    fn new(names: &[&str]) -> (GatedTools, Self) {
        let (started, received) = unbounded_channel();
        let counts = Arc::new(ExecutionCounts::default());
        let mut release = BTreeMap::new();
        let mut gates = BTreeMap::new();
        for name in names {
            let (sender, receiver) = mpsc::channel();
            release.insert((*name).to_owned(), sender);
            gates.insert((*name).to_owned(), receiver);
        }
        (
            GatedTools {
                gates,
                started,
                counts: counts.clone(),
                exclusive: BTreeSet::new(),
            },
            Self {
                release,
                started: received,
                counts,
            },
        )
    }

    async fn started(&mut self, expected: &[&str]) {
        let mut actual = Vec::new();
        for _ in expected {
            actual.push(self.started.recv().await.expect("worker start event"));
        }
        actual.sort();
        let mut expected = expected.to_vec();
        expected.sort();
        assert_eq!(actual, expected);
    }

    fn finish(&mut self, name: &str, failed: bool) {
        let result = if failed {
            ToolResult::failure(format!("{name} failed"))
        } else {
            ToolResult::success(format!("{name} result"))
        };
        self.release.remove(name).unwrap().send(result).unwrap();
    }
}

struct CompletionObserver {
    completed: UnboundedSender<u64>,
    cancel_after: Option<(u64, TurnCancellation)>,
}

impl RunObserver for CompletionObserver {
    fn observe(&mut self, observation: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if let RunObservation::Trace(record) = observation
            && let TraceEvent::ToolFinished { call_id, .. } = record.event()
        {
            let _ = self.completed.send(call_id.value());
            if let Some((target, cancellation)) = &self.cancel_after
                && call_id.value() == *target
            {
                // Synchronous with accepted completion, before another call
                // can be admitted; no timing assumption about key presses.
                cancellation.cancel();
                cancellation.cancel();
            }
        }
        Ok(())
    }
}

fn model(names: &[&str]) -> ScriptedModel {
    ScriptedModel::from_responses([
        ModelResponse::tool_calls(names.iter().map(|name| {
            ToolCallIntent::new(ProviderCallId::new(format!("provider-{name}")), *name, "{}")
        }))
        .unwrap(),
        ModelResponse::final_text("all results received"),
    ])
}

fn limits(parallel: usize) -> AgentLimits {
    AgentLimits::new(parallel, 1024 * 1024)
        .expect("0005 must admit a positive parallel tool limit greater than one")
}

fn outputs(entries: &[HistoryEntry]) -> Vec<(u64, String, bool)> {
    entries
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some((
                output.call_id().value(),
                output.content().to_owned(),
                output.is_error(),
            )),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn shared_overlap_refills_a_slot_and_keeps_history_in_call_order() {
    // Repeat with an ordinary failure: it must not cancel either sibling.
    for failed in [false, true] {
        let (tools, mut gates) = Gates::new(&["A", "B", "C"]);
        let (completed, mut completions) = unbounded_channel();
        let mut agent = Agent::with_tool_executor(
            model(&["A", "B", "C"]),
            tools,
            limits(2),
            SessionIdentity::new("parallel", "refill").unwrap(),
        )
        .with_run_observer(CompletionObserver {
            completed,
            cancel_after: None,
        });

        let drive = async {
            // Both bodies must have started before either gate is released.
            gates.started(&["A", "B"]).await;
            assert_eq!(gates.counts.running.load(Ordering::SeqCst), 2);
            gates.finish("B", failed);
            assert_eq!(completions.recv().await, Some(2));
            gates.started(&["C"]).await;
            gates.finish("C", false);
            assert_eq!(completions.recv().await, Some(3));
            gates.finish("A", false);
        };
        let (answer, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(agent.run_turn("read three independent files"), drive)
        })
        .await
        .expect("gate protocol stalled; this timeout is not performance evidence");
        assert_eq!(answer.unwrap().content(), "all results received");
        assert_eq!(gates.counts.maximum.load(Ordering::SeqCst), 2);
        let finished: Vec<_> = agent
            .trace_records()
            .iter()
            .filter_map(|record| match record.event() {
                TraceEvent::ToolFinished { call_id, .. } => Some(call_id.value()),
                _ => None,
            })
            .collect();
        assert_eq!(finished, [2, 3, 1]);
        let (model, _, history) = agent.into_parts();
        let expected = vec![
            (1, "A result".to_owned(), false),
            (
                2,
                if failed { "B failed" } else { "B result" }.to_owned(),
                failed,
            ),
            (3, "C result".to_owned(), false),
        ];
        assert_eq!(outputs(history.entries()), expected);
        assert_eq!(model.received_requests().len(), 2);
        // The model cannot observe a partial batch even if B finishes first.
        assert_eq!(outputs(model.received_requests()[1].history()), expected);
    }
}

#[tokio::test]
async fn cancellation_after_b_completion_preserves_b_and_does_not_start_c() {
    let (tools, mut gates) = Gates::new(&["A", "B", "C"]);
    let cancellation = TurnCancellation::new();
    let (completed, _completions) = unbounded_channel();
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C"]),
        tools,
        limits(2),
        SessionIdentity::new("parallel", "cancel-before-refill").unwrap(),
    )
    .with_run_observer(CompletionObserver {
        completed,
        cancel_after: Some((2, cancellation.clone())),
    });
    let drive = async {
        gates.started(&["A", "B"]).await;
        gates.finish("B", false);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            agent.run_turn_with_cancellation("cancel after B", &cancellation),
            drive
        )
    })
    .await
    .expect("cancellation must not wait for A's unreleased gate");
    assert_eq!(result, Err(TurnError::Cancelled));
    assert!(gates.started.try_recv().is_err(), "C must not start");
    // A is still physically running when the Turn has already closed.
    assert_eq!(gates.counts.running.load(Ordering::SeqCst), 1);
    gates.finish("A", false);
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    let result = outputs(history.entries());
    assert_eq!(result.len(), 3);
    assert_eq!(result[0].0, 1);
    assert!(result[0].1.contains("CallAbortedResultUnconfirmed"));
    assert!(result[0].2);
    assert_eq!(result[1], (2, "B result".to_owned(), false));
    assert_eq!(result[2].0, 3);
    assert!(result[2].1.contains("CallSkippedDueToCancellation"));
    assert!(result[2].2);
}

#[tokio::test]
async fn cancellation_after_refill_closes_c_as_started_not_skipped() {
    let (tools, mut gates) = Gates::new(&["A", "B", "C"]);
    let cancellation = TurnCancellation::new();
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C"]),
        tools,
        limits(2),
        SessionIdentity::new("parallel", "cancel-after-refill").unwrap(),
    );
    let drive = async {
        gates.started(&["A", "B"]).await;
        gates.finish("B", false);
        gates.started(&["C"]).await;
        cancellation.cancel();
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(
            agent.run_turn_with_cancellation("cancel after refill", &cancellation),
            drive
        )
    })
    .await
    .expect("cancellation must not wait for A or C");
    assert_eq!(result, Err(TurnError::Cancelled));
    assert_eq!(gates.counts.running.load(Ordering::SeqCst), 2);
    gates.finish("A", false);
    gates.finish("C", false);
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    let result = outputs(history.entries());
    assert_eq!(result.len(), 3);
    assert_eq!(result[1], (2, "B result".to_owned(), false));
    for index in [0, 2] {
        assert_eq!(result[index].0, index as u64 + 1);
        assert!(result[index].1.contains("CallAbortedResultUnconfirmed"));
        assert!(result[index].2);
    }
}

#[tokio::test]
async fn a_limit_of_three_reaches_three_real_workers() {
    let (tools, mut gates) = Gates::new(&["A", "B", "C"]);
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C"]),
        tools,
        limits(3),
        SessionIdentity::new("parallel", "three-workers").unwrap(),
    );
    let drive = async {
        gates.started(&["A", "B", "C"]).await;
        assert_eq!(gates.counts.running.load(Ordering::SeqCst), 3);
        for name in ["C", "B", "A"] {
            gates.finish(name, false);
        }
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(agent.run_turn("three workers"), drive)
    })
    .await
    .expect("the old worker capacity of two must not limit this batch");
    assert!(result.is_ok());
    assert_eq!(gates.counts.maximum.load(Ordering::SeqCst), 3);
}

#[tokio::test]
async fn an_exclusive_head_prevents_later_shared_calls_from_bypassing_it() {
    let (mut tools, mut gates) = Gates::new(&["A", "B", "C"]);
    tools.exclusive.insert("B".to_owned());
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C"]),
        tools,
        limits(3),
        SessionIdentity::new("parallel", "exclusive-head").unwrap(),
    );
    let drive = async {
        for name in ["A", "B", "C"] {
            gates.started(&[name]).await;
            gates.finish(name, false);
        }
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(agent.run_turn("exclusive barrier"), drive)
    })
    .await
    .expect("exclusive head must eventually be admitted");
    assert!(result.is_ok());
    assert_eq!(gates.counts.maximum.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn limit_one_preserves_serial_execution_with_the_same_gate_fixture() {
    let (tools, mut gates) = Gates::new(&["A", "B"]);
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B"]),
        tools,
        limits(1),
        SessionIdentity::new("parallel", "serial-baseline").unwrap(),
    );
    let drive = async {
        gates.started(&["A"]).await;
        gates.finish("A", false);
        gates.started(&["B"]).await;
        gates.finish("B", false);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(agent.run_turn("serial baseline"), drive)
    })
    .await
    .expect("serial gate fixture must complete");
    assert!(result.is_ok());
    assert_eq!(gates.counts.maximum.load(Ordering::SeqCst), 1);
    assert_eq!(
        outputs(agent.into_parts().2.entries()),
        [
            (1, "A result".to_owned(), false),
            (2, "B result".to_owned(), false)
        ]
    );
}
