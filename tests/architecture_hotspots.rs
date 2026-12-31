//! Opt-in, offline measurements of the production commit path. No user state.
//! Run one probe at a time in release mode on the target machine.
use clew::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, ObservationDeliveryError,
    ProviderCallId, RunObservation, RunObserver, ScriptedTool, SessionIdentity, ToolCallIntent,
    ToolResult, TraceEvent,
};
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Instant;

// Scoped to this integration-test executable, never the application allocator.
// Requested allocation bytes are NOT RSS or retained/peak memory.
thread_local! {
    static COUNTING: Cell<bool> = const { Cell::new(false) };
    static BYTES: Cell<usize> = const { Cell::new(0) };
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}
struct CountingAllocator;
fn count(bytes: usize) {
    if COUNTING.try_with(Cell::get).unwrap_or(false) {
        let _ = BYTES.try_with(|n| n.set(n.get().saturating_add(bytes)));
        let _ = ALLOCATIONS.try_with(|n| n.set(n.get().saturating_add(1)));
    }
}
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(layout.size());
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(size);
        unsafe { System.realloc(ptr, layout, size) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
}
#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

struct Replay(VecDeque<ModelResponse>);
impl Model for Replay {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        Ok(self
            .0
            .pop_front()
            .expect("complete offline response script"))
    }
}
#[derive(Default)]
struct Samples {
    started: Option<Instant>,
    outputs: Vec<(u128, usize, usize)>,
}
struct Measure {
    enabled: Arc<AtomicBool>,
    samples: Arc<Mutex<Samples>>,
}
impl RunObserver for Measure {
    fn observe(&mut self, observation: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if !self.enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        if let RunObservation::Trace(record) = observation {
            match record.event() {
                TraceEvent::ToolStarted { .. } => {
                    self.samples.lock().unwrap().started = Some(Instant::now());
                    BYTES.set(0);
                    ALLOCATIONS.set(0);
                    COUNTING.set(true);
                }
                TraceEvent::OutputRecorded { .. } => {
                    COUNTING.set(false);
                    let bytes = BYTES.get();
                    let allocations = ALLOCATIONS.get();
                    let mut samples = self.samples.lock().unwrap();
                    let elapsed = samples.started.take().unwrap().elapsed().as_nanos();
                    samples.outputs.push((elapsed, bytes, allocations));
                }
                _ => {}
            }
        }
        Ok(())
    }
}
fn calls(count: usize) -> ModelResponse {
    ModelResponse::tool_calls(
        (0..count).map(|i| {
            ToolCallIntent::new(ProviderCallId::new(format!("fixture-{i}")), "fixture", "{}")
        }),
    )
    .unwrap()
}

#[tokio::test]
#[ignore = "offline release target-platform allocation/time measurement; not a timing gate"]
async fn a02_output_commit_allocation_benchmark() {
    for (turns, old_output_bytes, outputs) in [
        (64, 128 * 1024, 4),
        (512, 1024 * 1024, 4),
        (2048, 4 * 1024 * 1024, 16),
    ] {
        let mut script =
            VecDeque::from_iter((0..turns).map(|_| ModelResponse::final_text("historical answer")));
        script.extend([
            calls(1),
            ModelResponse::final_text("seeded"),
            calls(outputs),
            ModelResponse::final_text("done"),
        ]);
        let results = std::iter::once(ToolResult::success("x".repeat(old_output_bytes)))
            .chain((0..outputs).map(|_| ToolResult::success("r".repeat(1024))));
        let enabled = Arc::new(AtomicBool::new(false));
        let samples = Arc::new(Mutex::new(Samples::default()));
        let mut agent = Agent::with_tool_executor(
            Replay(script),
            ScriptedTool::from_results(results),
            AgentLimits::new(1, 64 * 1024 * 1024).unwrap(),
            SessionIdentity::new("perf", "output").unwrap(),
        )
        .with_run_observer(Measure {
            enabled: enabled.clone(),
            samples: samples.clone(),
        });
        for i in 0..turns {
            agent
                .run_turn(format!("historical question {i}"))
                .await
                .unwrap();
        }
        agent.run_turn("seed large existing result").await.unwrap();
        enabled.store(true, Ordering::Relaxed);
        agent
            .run_turn("measure serial output commits")
            .await
            .unwrap();
        enabled.store(false, Ordering::Relaxed);
        let samples = samples.lock().unwrap();
        assert_eq!(samples.outputs.len(), outputs);
        let mut times: Vec<_> = samples.outputs.iter().map(|s| s.0).collect();
        times.sort_unstable();
        println!(
            "{}",
            serde_json::json!({"probe":"A02","os":std::env::consts::OS,
            "arch":std::env::consts::ARCH,"old_turns":turns,"old_tool_output_bytes":old_output_bytes,
            "output_count":outputs,"output_bytes":1024,"p50_ns":times[times.len()/2],"max_ns":times.last(),
            "requested_allocation_bytes":samples.outputs.iter().map(|s|s.1).sum::<usize>(),
            "allocation_requests":samples.outputs.iter().map(|s|s.2).sum::<usize>(),
            "measurement":"ToolStarted to OutputRecorded, serial, in-memory; includes fixture tool, excludes model and persistence"})
        );
    }
}

/// Real disk commits and an independent OS-thread cancellation signal. This
/// measures the core cancellation route, not Desktop/stdin request ACK latency.
#[tokio::test]
#[ignore = "offline release real-disk cancellation probe; choose target filesystem with TMPDIR/TEMP"]
async fn a03_durable_commit_cancellation_benchmark() {
    use clew::{JsonlThreadStore, RepositoryBinding, TurnCancellation, TurnError};
    use std::time::Duration;
    for trial in 0..8 {
        let directory = tempfile::tempdir().unwrap();
        let repo = directory.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let path = directory.path().join("thread.jsonl");
        let store =
            JsonlThreadStore::create(&path, "disk-perf", &RepositoryBinding::new(repo).unwrap())
                .unwrap();
        let token = TurnCancellation::new();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let sent = Arc::new(Mutex::new(None));
        struct StopSignal(Option<std::sync::mpsc::Sender<()>>);
        impl RunObserver for StopSignal {
            fn observe(&mut self, e: &RunObservation) -> Result<(), ObservationDeliveryError> {
                if matches!(e, RunObservation::Trace(r) if matches!(r.event(), TraceEvent::ToolStarted {..}))
                {
                    if let Some(sender) = self.0.take() {
                        sender.send(()).unwrap();
                    }
                }
                Ok(())
            }
        }
        let cancel = token.clone();
        let timing = sent.clone();
        let signal = std::thread::spawn(move || {
            started_rx.recv_timeout(Duration::from_secs(30)).unwrap();
            std::thread::sleep(Duration::from_millis(2));
            *timing.lock().unwrap() = Some(Instant::now());
            cancel.cancel();
        });
        let mut agent = Agent::with_tool_executor(
            Replay(VecDeque::from([
                calls(256),
                ModelResponse::final_text("done"),
            ])),
            ScriptedTool::from_results((0..256).map(|_| ToolResult::success("r".repeat(4096)))),
            AgentLimits::new(1, 64 * 1024 * 1024).unwrap(),
            SessionIdentity::new("disk-perf", "cancel").unwrap(),
        )
        .with_thread_store(store)
        .unwrap()
        .with_run_observer(StopSignal(Some(started_tx)));
        let result = agent
            .run_turn_with_cancellation("exercise durable serial outputs", &token)
            .await;
        let finished = Instant::now();
        signal.join().unwrap();
        assert!(matches!(result, Err(TurnError::Cancelled)));
        let delay = finished.duration_since(sent.lock().unwrap().unwrap());
        let outputs = agent
            .trace_records()
            .iter()
            .filter(|r| matches!(r.event(), TraceEvent::OutputRecorded { .. }))
            .count();
        drop(agent);
        let recovered = JsonlThreadStore::open(&path).unwrap();
        assert!(
            recovered.recovery_events().is_empty(),
            "normal cancellation has durable closure"
        );
        assert_eq!(
            recovered
                .restored_history()
                .entries()
                .iter()
                .filter(|e| matches!(e, clew::HistoryEntry::FunctionCallOutput(_)))
                .count(),
            256,
            "cancelled unstarted tools retain explicit outputs"
        );
        println!(
            "{}",
            serde_json::json!({"probe":"A03","os":std::env::consts::OS,"arch":std::env::consts::ARCH,
            "trial":trial,"cancel_signal_to_core_terminal_us":delay.as_micros(),"recorded_outputs":outputs,
            "measurement":"actual filesystem sync, core cancel token; not UI/stdio ACK; no simulated disk pause"})
        );
    }
}
