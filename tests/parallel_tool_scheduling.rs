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

struct DurableCase(std::path::PathBuf);

impl DurableCase {
    fn new() -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("parallel-recovery-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(root.join("repository")).unwrap();
        Self(root)
    }

    fn path(&self) -> std::path::PathBuf {
        self.0.join("thread.jsonl")
    }

    fn store(&self) -> codebase_agent::JsonlThreadStore {
        let repository = codebase_agent::RepositoryBinding::new(self.0.join("repository")).unwrap();
        codebase_agent::JsonlThreadStore::create(self.path(), "durable-parallel", &repository)
            .unwrap()
    }
}

impl Drop for DurableCase {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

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

struct RegisteredTools {
    gated: GatedTools,
    specs: Vec<codebase_agent::ToolSpec>,
    active: Arc<AtomicUsize>,
    expect_exclusive: bool,
}

struct PreparedCall(Arc<AtomicUsize>);

impl Drop for PreparedCall {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl ToolExecutor for RegisteredTools {
    fn specifications(&self) -> Vec<codebase_agent::ToolSpec> {
        self.specs.clone()
    }

    // Deliberately uses ToolExecutor's default capability lookup.
    fn prepare(&mut self, _: &str, arguments: &str) -> ToolJob {
        let previous = self.active.fetch_add(1, Ordering::SeqCst);
        let guard = PreparedCall(self.active.clone());
        if self.expect_exclusive {
            assert_eq!(
                previous, 0,
                "exclusive admitted before its predecessor exited"
            );
        }
        let arguments: serde_json::Value = serde_json::from_str(arguments).unwrap();
        let job = self
            .gated
            .prepare(arguments["gate"].as_str().unwrap(), "{}");
        Box::new(move |cancellation| {
            let _guard = guard;
            job(cancellation)
        })
    }
}

#[tokio::test]
async fn registered_capabilities_control_same_and_different_tool_names() {
    for shared in [false, true] {
        for same_name in [false, true] {
            let (gated, mut gates) = Gates::new(&["A", "B"]);
            let names = if same_name {
                ["read", "read"]
            } else {
                ["read", "search"]
            };
            let specs = names
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .into_iter()
                .map(|name| {
                    let spec = codebase_agent::ToolSpec::new(name, "test", serde_json::json!({}));
                    if shared {
                        spec.with_concurrency(codebase_agent::ToolConcurrency::Shared)
                    } else {
                        spec
                    }
                })
                .collect();
            let tools = RegisteredTools {
                gated,
                specs,
                active: Arc::new(AtomicUsize::new(0)),
                expect_exclusive: !shared,
            };
            let model = ScriptedModel::from_responses([
                ModelResponse::tool_calls(names.iter().zip(["A", "B"]).map(|(name, gate)| {
                    ToolCallIntent::new(
                        ProviderCallId::new(gate),
                        *name,
                        serde_json::json!({"gate": gate}).to_string(),
                    )
                }))
                .unwrap(),
                ModelResponse::final_text("done"),
            ]);
            let mut agent = Agent::with_tool_executor(
                model,
                tools,
                limits(2),
                SessionIdentity::new("matrix", "matrix").unwrap(),
            );
            let turn = tokio::spawn(async move {
                agent.run_turn("question").await.unwrap();
                agent
            });
            tokio::time::timeout(Duration::from_secs(10), async {
                if shared {
                    gates.started(&["A", "B"]).await;
                    gates.finish("B", false);
                    gates.finish("A", false);
                } else {
                    gates.started(&["A"]).await;
                    gates.finish("A", false);
                    gates.started(&["B"]).await;
                    gates.finish("B", false);
                }
                let agent = turn.await.unwrap();
                let (_, tools, history) = agent.into_parts();
                assert_eq!(tools.active.load(Ordering::SeqCst), 0);
                assert_eq!(
                    gates.counts.maximum.load(Ordering::SeqCst),
                    if shared { 2 } else { 1 }
                );
                assert_eq!(
                    outputs(history.entries())
                        .iter()
                        .map(|output| output.0)
                        .collect::<Vec<_>>(),
                    vec![1, 2]
                );
            })
            .await
            .expect("capability matrix deadlocked");
        }
    }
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
        let mut in_flight = 0;
        let mut queued = BTreeSet::new();
        let mut admitted = BTreeSet::new();
        let mut recorded = Vec::new();
        for record in agent.trace_records() {
            match record.event() {
                TraceEvent::ToolQueued {
                    call_id,
                    batch_position,
                    ..
                } => {
                    assert_eq!(*batch_position, call_id.value() as usize);
                    assert!(queued.insert(call_id.value()));
                }
                TraceEvent::ToolAdmitted {
                    call_id,
                    batch_in_flight,
                } => {
                    assert!(queued.contains(&call_id.value()));
                    assert!(admitted.insert(call_id.value()));
                    in_flight += 1;
                    assert_eq!(*batch_in_flight, in_flight);
                    assert!(in_flight <= 2);
                }
                TraceEvent::ToolStarted { call_id, .. } => {
                    assert!(admitted.contains(&call_id.value()))
                }
                TraceEvent::ToolFinished { .. } => in_flight -= 1,
                TraceEvent::OutputRecorded { call_id } => recorded.push(call_id.value()),
                _ => {}
            }
        }
        assert_eq!(in_flight, 0);
        assert_eq!(recorded, [1, 2, 3]);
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
    let queued: Vec<_> = agent
        .trace_records()
        .iter()
        .filter_map(|record| match record.event() {
            TraceEvent::ToolQueued {
                call_id,
                batch_position,
                concurrency,
                parallel_limit,
                execution_capacity,
            } => {
                assert!(record.step_id().is_some());
                assert_eq!(*concurrency, codebase_agent::ToolConcurrency::Shared);
                assert_eq!((*parallel_limit, *execution_capacity), (Some(2), None));
                Some((call_id.value(), *batch_position))
            }
            _ => None,
        })
        .collect();
    assert_eq!(queued, vec![(1, 1), (2, 2), (3, 3)]);
    let admitted: Vec<_> = agent
        .trace_records()
        .iter()
        .filter_map(|record| match record.event() {
            TraceEvent::ToolAdmitted {
                call_id,
                batch_in_flight,
            } => Some((call_id.value(), *batch_in_flight)),
            _ => None,
        })
        .collect();
    assert_eq!(admitted, vec![(1, 1), (2, 2)]);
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

struct BarrierTools {
    gated: GatedTools,
    finished: Arc<AtomicUsize>,
}

#[tokio::test]
async fn parallel_cancellation_persists_real_results_and_recovers_without_replay() {
    let case = DurableCase::new();
    let (tools, mut gates) = Gates::new(&["A", "B", "C"]);
    let cancellation = TurnCancellation::new();
    let (completed, _) = unbounded_channel();
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C"]),
        tools,
        limits(2),
        SessionIdentity::new("durable-parallel", "original").unwrap(),
    )
    .with_thread_store(case.store())
    .unwrap()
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
            agent.run_turn_with_cancellation("question", &cancellation),
            drive
        )
    })
    .await
    .unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    let expected = outputs(agent.into_parts().2.entries());
    assert!(expected[0].1.contains("CallAbortedResultUnconfirmed"));
    assert_eq!(expected[1], (2, "B result".to_owned(), false));
    assert!(expected[2].1.contains("CallSkippedDueToCancellation"));
    gates.finish("A", false);
    let store = codebase_agent::JsonlThreadStore::open(case.path()).unwrap();
    assert!(store.recovery_events().is_empty());
    let mut recovered = Agent::with_tool_executor(
        ScriptedModel::respond_with("new answer"),
        codebase_agent::ScriptedTool::from_results([]),
        limits(2),
        SessionIdentity::new("durable-parallel", "recovered").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    recovered.run_turn("new question").await.unwrap();
    let (model, tools, history) = recovered.into_parts();
    assert!(tools.received_invocations().is_empty());
    assert_eq!(outputs(model.received_requests()[0].history()), expected);
    assert_eq!(outputs(history.entries()), expected);
    assert!(
        codebase_agent::JsonlThreadStore::open(case.path())
            .unwrap()
            .recovery_events()
            .is_empty()
    );
}

#[tokio::test]
async fn losing_parallel_agent_memory_recovers_even_completed_b_as_unknown() {
    let case = DurableCase::new();
    let (tools, mut gates) = Gates::new(&["A", "B", "C"]);
    let (completed, mut completions) = unbounded_channel();
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C"]),
        tools,
        limits(2),
        SessionIdentity::new("durable-parallel", "lost").unwrap(),
    )
    .with_thread_store(case.store())
    .unwrap()
    .with_run_observer(CompletionObserver {
        completed,
        cancel_after: None,
    });
    let turn = tokio::spawn(async move { agent.run_turn("question").await });
    tokio::time::timeout(Duration::from_secs(10), async {
        gates.started(&["A", "B"]).await;
        gates.finish("B", false);
        assert_eq!(completions.recv().await, Some(2));
        gates.started(&["C"]).await;
    })
    .await
    .unwrap();
    let log = std::fs::read_to_string(case.path()).unwrap();
    assert!(!log.contains("function_call_output"));
    // Drop the owning task and volatile state without invoking cooperative Turn
    // cancellation. This models memory loss, not a real OS process kill.
    turn.abort();
    assert!(turn.await.unwrap_err().is_cancelled());
    gates.finish("A", false);
    gates.finish("C", false);
    let store = codebase_agent::JsonlThreadStore::open(case.path()).unwrap();
    assert_eq!(
        store
            .recovery_events()
            .iter()
            .filter(|event| matches!(
                event,
                codebase_agent::ThreadRecoveryEvent::CallOutcomeUnknownRecorded { .. }
            ))
            .count(),
        3
    );
    let recovered = Agent::new(
        ScriptedModel::respond_with("unused"),
        limits(2),
        SessionIdentity::new("durable-parallel", "recovered").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    let (model, _, history) = recovered.into_parts();
    assert!(
        model.received_requests().is_empty(),
        "recovery must not sample"
    );
    let results = outputs(history.entries());
    assert_eq!(results.len(), 3);
    for (index, output) in results.iter().enumerate() {
        assert_eq!(output.0, index as u64 + 1);
        assert!(output.2 && output.1.contains("CallOutcomeUnknown"));
    }
    let repaired = std::fs::read_to_string(case.path()).unwrap();
    assert!(
        codebase_agent::JsonlThreadStore::open(case.path())
            .unwrap()
            .recovery_events()
            .is_empty()
    );
    assert_eq!(std::fs::read_to_string(case.path()).unwrap(), repaired);
}

impl ToolExecutor for BarrierTools {
    fn specifications(&self) -> Vec<codebase_agent::ToolSpec> {
        ["A", "B", "C", "D", "E"]
            .into_iter()
            .map(|name| {
                codebase_agent::ToolSpec::new(name, "barrier test", serde_json::json!({}))
                    .with_concurrency(if name == "C" {
                        codebase_agent::ToolConcurrency::Exclusive
                    } else {
                        codebase_agent::ToolConcurrency::Shared
                    })
            })
            .collect()
    }

    fn prepare(&mut self, name: &str, arguments: &str) -> ToolJob {
        let finished = self.finished.load(Ordering::SeqCst);
        match name {
            "C" => assert_eq!(finished & 3, 3, "C admitted before A and B exited"),
            "D" | "E" => assert_ne!(finished & 4, 0, "later Shared bypassed C"),
            _ => {}
        }
        let bit = 1 << (name.as_bytes()[0] - b'A');
        let finished = self.finished.clone();
        let job = self.gated.prepare(name, arguments);
        Box::new(move |cancellation| {
            let result = job(cancellation);
            finished.fetch_or(bit, Ordering::SeqCst);
            result
        })
    }
}

#[tokio::test]
async fn exclusive_barrier_waits_for_both_shared_calls_then_reopens_parallel_admission() {
    for exclusive_fails in [false, true] {
        let (gated, mut gates) = Gates::new(&["A", "B", "C", "D", "E"]);
        let tools = BarrierTools {
            gated,
            finished: Arc::new(AtomicUsize::new(0)),
        };
        let (completed, mut completions) = unbounded_channel();
        let mut agent = Agent::with_tool_executor(
            model(&["A", "B", "C", "D", "E"]),
            tools,
            limits(2),
            SessionIdentity::new("parallel", "exclusive-five").unwrap(),
        )
        .with_run_observer(CompletionObserver {
            completed,
            cancel_after: None,
        });
        let drive = async {
            gates.started(&["A", "B"]).await;
            gates.finish("B", false);
            assert_eq!(completions.recv().await, Some(2));
            gates.finish("A", false);
            assert_eq!(completions.recv().await, Some(1));
            gates.started(&["C"]).await;
            assert_eq!(gates.counts.running.load(Ordering::SeqCst), 1);
            gates.finish("C", exclusive_fails);
            assert_eq!(completions.recv().await, Some(3));
            gates.started(&["D", "E"]).await;
            gates.finish("E", false);
            assert_eq!(completions.recv().await, Some(5));
            gates.finish("D", false);
            assert_eq!(completions.recv().await, Some(4));
        };
        let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
            tokio::join!(agent.run_turn("barrier"), drive)
        })
        .await
        .expect("exclusive barrier deadlocked");
        assert!(result.is_ok());
        let (model, _, history) = agent.into_parts();
        let results = outputs(history.entries());
        assert_eq!(
            results.iter().map(|output| output.0).collect::<Vec<_>>(),
            vec![1, 2, 3, 4, 5]
        );
        assert_eq!(results[2].2, exclusive_fails);
        assert_eq!(model.received_requests().len(), 2);
        assert_eq!(outputs(model.received_requests()[1].history()), results);
        assert_eq!(gates.counts.maximum.load(Ordering::SeqCst), 2);
    }
}

#[tokio::test]
async fn cancellation_skips_a_waiting_exclusive_and_every_call_behind_it() {
    let (gated, mut gates) = Gates::new(&["A", "B", "C", "D", "E"]);
    let tools = BarrierTools {
        gated,
        finished: Arc::new(AtomicUsize::new(0)),
    };
    let cancellation = TurnCancellation::new();
    let (completed, _) = unbounded_channel();
    let mut agent = Agent::with_tool_executor(
        model(&["A", "B", "C", "D", "E"]),
        tools,
        limits(2),
        SessionIdentity::new("parallel", "cancel-exclusive").unwrap(),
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
            agent.run_turn_with_cancellation("cancel barrier", &cancellation),
            drive
        )
    })
    .await
    .expect("cancellation must not wait for A");
    assert_eq!(result, Err(TurnError::Cancelled));
    assert!(gates.started.try_recv().is_err());
    gates.finish("A", false);
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    let results = outputs(history.entries());
    assert_eq!(results.len(), 5);
    assert!(results[0].1.contains("CallAbortedResultUnconfirmed"));
    assert_eq!(results[1], (2, "B result".to_owned(), false));
    for (index, output) in results.iter().enumerate().skip(2) {
        assert_eq!(output.0, index as u64 + 1);
        assert!(output.1.contains("CallSkippedDueToCancellation"));
    }
}

#[tokio::test]
async fn default_checks_declared_exclusive_barrier_without_a_fixed_number() {
    let before = ["A", "B", "C", "D", "E", "F", "G", "H"];
    let names = before
        .into_iter()
        .chain(["exclusive", "after"])
        .collect::<Vec<_>>();
    let (mut tools, mut gates) = Gates::new(&names);
    tools.exclusive.insert("exclusive".to_owned());
    let mut agent = Agent::with_tool_executor(
        model(&names),
        tools,
        AgentLimits::with_tool_parallel_limit(None, 1024 * 1024).unwrap(),
        SessionIdentity::new("default-order", "session").unwrap(),
    );
    let drive = async {
        gates.started(&before).await;
        assert_eq!(gates.counts.maximum.load(Ordering::SeqCst), before.len());
        assert!(gates.started.try_recv().is_err());
        for name in before.into_iter().rev() {
            gates.finish(name, false);
        }
        gates.started(&["exclusive"]).await;
        assert_eq!(gates.counts.running.load(Ordering::SeqCst), 1);
        assert!(gates.started.try_recv().is_err());
        gates.finish("exclusive", false);
        gates.started(&["after"]).await;
        gates.finish("after", false);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(agent.run_turn("ordinary verification"), drive)
    })
    .await
    .expect("every admissible Call progresses without a generic gate");
    result.unwrap();
    let (_, _, history) = agent.into_parts();
    assert_eq!(
        outputs(history.entries()),
        names
            .iter()
            .enumerate()
            .map(|(i, name)| { ((i + 1) as u64, format!("{name} result"), false) })
            .collect::<Vec<_>>()
    );
}

#[tokio::test]
async fn explicit_shared_capacity_alone_refills_workers_instead_of_rejecting_own_batch() {
    let names = ["A", "B", "C"];
    let (tools, mut gates) = Gates::new(&names);
    let runtime = codebase_agent::ToolExecutionRuntime::new(1);
    let mut agent = Agent::with_tool_executor(
        model(&names),
        tools,
        AgentLimits::with_tool_parallel_limit(None, 1024 * 1024).unwrap(),
        SessionIdentity::new("capacity-alone", "session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let drive = async {
        for name in names {
            gates.started(&[name]).await;
            assert_eq!(runtime.snapshot().admitted, 1);
            assert!(gates.started.try_recv().is_err());
            gates.finish(name, false);
        }
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(agent.run_turn("ordinary verification"), drive)
    })
    .await
    .expect("one actual Worker at a time");
    result.unwrap();
    assert!(
        agent
            .trace_records()
            .iter()
            .all(|record| !matches!(record.event(), TraceEvent::ToolRejected { .. }))
    );
    let (_, _, history) = agent.into_parts();
    assert_eq!(outputs(history.entries()).len(), names.len());
    assert_eq!(runtime.snapshot().running, 0);
}

#[tokio::test]
async fn default_paired_agents_share_cleanup_not_a_parent_exclusive_slot() {
    let (mut tools, mut gates) = Gates::new(&["parent"]);
    tools.exclusive.insert("parent".to_owned());
    let runtime = codebase_agent::ToolExecutionRuntime::with_capacity(None);
    let limits = AgentLimits::with_tool_parallel_limit(None, 1024 * 1024).unwrap();
    let mut parent = Agent::with_tool_executor(
        model(&["parent"]),
        tools,
        limits,
        SessionIdentity::new("parent", "session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let drive = async {
        gates.started(&["parent"]).await;
        assert!(runtime.has_exclusive_work());
        assert!(runtime.has_running_thread("parent"));
        for (thread, expected_failure) in [("child", false), ("parent", true)] {
            let mut peer = Agent::with_tool_executor(
                model(&["check"]),
                codebase_agent::ScriptedTool::respond_with(ToolResult::success(
                    "child examined file",
                )),
                limits,
                SessionIdentity::new(thread, "other-session").unwrap(),
            )
            .with_tool_execution_runtime(runtime.clone());
            peer.run_turn("inspect fixture").await.unwrap();
            let (_, _, history) = peer.into_parts();
            let actual = outputs(history.entries());
            assert_eq!(actual.len(), 1);
            assert_eq!(actual[0].2, expected_failure);
            if expected_failure {
                assert!(actual[0].1.contains("ToolExecutionConflict"));
            } else {
                assert_eq!(actual[0].1, "child examined file");
            }
            assert!(
                runtime.has_running_thread("parent"),
                "parent really is not done"
            );
        }
        gates.finish("parent", false);
    };
    let (result, ()) = tokio::time::timeout(Duration::from_secs(10), async {
        tokio::join!(parent.run_turn("perform ongoing local work"), drive)
    })
    .await
    .expect("separate owning Threads do not block each other");
    result.unwrap();
    assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
}
