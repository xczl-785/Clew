//! Supervised one-shot workers shared by an application execution domain.

use super::{ToolConcurrency, ToolExecutor, ToolResult, failure};
use crate::TurnCancellation;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

#[derive(Clone)]
pub struct ToolExecutionRuntime {
    state: Arc<Mutex<ExecutionState>>,
    capacity: usize,
    supervisor: std::sync::mpsc::Sender<WorkerEvent>,
}

struct HostJob(Option<super::ToolJob>);
impl ToolExecutor for HostJob {
    fn prepare(&mut self, _: &str, _: &str) -> super::ToolJob {
        self.0.take().expect("host preparation admitted once")
    }
}

impl ToolExecutionRuntime {
    /// Supervised host preparation; no model Call or Output is synthesized.
    /// The caller commits returned state only after this cancellation boundary.
    pub async fn run_host_job<R: Send + 'static>(
        &self,
        owner: &str,
        cancellation: &TurnCancellation,
        work: impl FnOnce(&TurnCancellation) -> R + Send + 'static,
    ) -> Result<R, ToolResult> {
        if cancellation.is_cancelled() {
            return Err(super::cancelled());
        }
        let value = Arc::new(Mutex::new(None));
        let result_slot = value.clone();
        let mut worker = HostJob(Some(Box::new(move |token| {
            if token.is_cancelled() {
                return super::cancelled();
            }
            *result_slot.lock().expect("host result lock") = Some(work(&token));
            ToolResult::success("")
        })));
        let receiver = self.start_in_context(
            &mut worker,
            owner,
            "host_preparation",
            "",
            ToolConcurrency::Shared,
            cancellation.clone(),
            None,
        )?;
        tokio::select! {
            biased;
            () = cancellation.cancelled() => return Err(super::cancelled()),
            result = receiver => {
                let result = result.map_err(|_| failure("HostPreparationFailed", "host worker did not return"))?;
                if result.is_error() { return Err(result); }
            }
        }
        if cancellation.is_cancelled() {
            return Err(super::cancelled());
        }
        let result = value.lock().expect("host result lock").take();
        result.ok_or_else(|| failure("HostPreparationFailed", "host worker did not return"))
    }
}

#[derive(Default)]
struct ExecutionState {
    running: usize,
    exclusive: bool,
    next_id: u64,
    cancellations: std::collections::BTreeMap<u64, TurnCancellation>,
    owners: std::collections::BTreeMap<u64, String>,
    completed: u64,
    detached_results: u64,
    panicked: u64,
}

/// Execution-domain diagnostics, independent of durable Turn outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolExecutionSnapshot {
    pub capacity: usize,
    pub running: usize,
    pub cancellation_requested: usize,
    pub completed: u64,
    pub detached_results: u64,
    pub panicked: u64,
}

struct ExecutionPermit {
    state: Arc<Mutex<ExecutionState>>,
    concurrency: ToolConcurrency,
    id: u64,
}

impl Drop for ExecutionPermit {
    fn drop(&mut self) {
        let mut state = self.state.lock().expect("execution state lock poisoned");
        state.running -= 1;
        state.cancellations.remove(&self.id);
        state.owners.remove(&self.id);
        if self.concurrency == ToolConcurrency::Exclusive {
            state.exclusive = false;
        }
    }
}

struct SupervisedWorker {
    handle: std::thread::JoinHandle<ToolResult>,
    permit: ExecutionPermit,
    output: oneshot::Sender<ToolResult>,
    dispatch: tracing::Dispatch,
    span: tracing::Span,
    started: std::time::Instant,
}

enum WorkerEvent {
    Register(u64, SupervisedWorker),
    Exited(u64),
}

struct ExitNotification {
    id: u64,
    supervisor: std::sync::mpsc::Sender<WorkerEvent>,
}

impl Drop for ExitNotification {
    fn drop(&mut self) {
        let _ = self.supervisor.send(WorkerEvent::Exited(self.id));
    }
}

fn supervise_workers(events: std::sync::mpsc::Receiver<WorkerEvent>) {
    let mut workers = std::collections::BTreeMap::new();
    while let Ok(event) = events.recv() {
        match event {
            WorkerEvent::Register(id, worker) => {
                workers.insert(id, worker);
            }
            WorkerEvent::Exited(id) => {
                let worker = workers
                    .remove(&id)
                    .expect("worker registered before execution");
                let joined = worker.handle.join();
                let panicked = joined.is_err();
                let result = joined
                    .unwrap_or_else(|_| failure("ToolWorkerPanicked", "tool worker panicked"));
                let state = worker.permit.state.clone();
                // Actual exit is confirmed before capacity or result delivery.
                drop(worker.permit);
                let detached = worker.output.send(result).is_err();
                tracing::dispatcher::with_default(&worker.dispatch, || {
                    worker.span.in_scope(|| {
                        tracing::info!(
                            event = "tool_worker_exited",
                            elapsed_ms =
                                worker.started.elapsed().as_millis().min(u64::MAX as u128) as u64,
                            result = if panicked { "panicked" } else { "returned" }
                        );
                        if detached {
                            tracing::info!(
                                event = "tool_late_completion",
                                result = "receiver_closed"
                            );
                        }
                    })
                });
                let mut state = state.lock().expect("execution state lock poisoned");
                state.panicked += u64::from(panicked);
                state.detached_results += u64::from(detached);
                state.completed += 1;
            }
        }
    }
    debug_assert!(workers.is_empty());
}

impl ToolExecutionRuntime {
    /// Create an execution domain. Share clones across replacement Agents.
    /// Capacity counts actual workers, including cancelled work awaiting exit.
    pub fn new(capacity: usize) -> Self {
        assert!(capacity > 0, "tool execution capacity must be positive");
        let (supervisor, events) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("codebase-agent-tool-supervisor".to_owned())
            .spawn(move || supervise_workers(events))
            .expect("tool supervisor could not be started");
        Self {
            state: Arc::new(Mutex::new(ExecutionState::default())),
            capacity,
            supervisor,
        }
    }

    pub fn snapshot(&self) -> ToolExecutionSnapshot {
        let state = self.state.lock().expect("execution state lock poisoned");
        ToolExecutionSnapshot {
            capacity: self.capacity,
            running: state.running,
            cancellation_requested: state
                .cancellations
                .values()
                .filter(|token| token.is_cancelled())
                .count(),
            completed: state.completed,
            detached_results: state.detached_results,
            panicked: state.panicked,
        }
    }

    /// Includes cancelled workers until the supervisor has confirmed actual exit.
    pub fn has_running_thread(&self, thread_id: &str) -> bool {
        self.state
            .lock()
            .expect("execution state lock poisoned")
            .owners
            .values()
            .any(|owner| owner == thread_id)
    }

    #[cfg(test)]
    pub(crate) fn start<T: ToolExecutor>(
        &self,
        executor: &mut T,
        thread_id: &str,
        tool_name: &str,
        arguments: &str,
        concurrency: ToolConcurrency,
        cancellation: TurnCancellation,
    ) -> Result<oneshot::Receiver<ToolResult>, ToolResult> {
        self.start_in_context(
            executor,
            thread_id,
            tool_name,
            arguments,
            concurrency,
            cancellation,
            None,
        )
    }

    pub(crate) fn start_in_context<T: ToolExecutor>(
        &self,
        executor: &mut T,
        thread_id: &str,
        tool_name: &str,
        arguments: &str,
        concurrency: ToolConcurrency,
        cancellation: TurnCancellation,
        context: Option<super::ToolCallContext<'_>>,
    ) -> Result<oneshot::Receiver<ToolResult>, ToolResult> {
        let id = {
            let mut state = self.state.lock().expect("execution state lock poisoned");
            if state.running >= self.capacity {
                let running = state.running;
                drop(state);
                tracing::warn!(
                    event = "tool_admission_rejected",
                    reason = "capacity_exhausted",
                    count = running,
                    capacity = self.capacity
                );
                return Err(failure(
                    "ToolExecutionCapacityExceeded",
                    "tool execution capacity is exhausted",
                ));
            }
            if state.exclusive || (concurrency == ToolConcurrency::Exclusive && state.running != 0)
            {
                let running = state.running;
                drop(state);
                tracing::warn!(
                    event = "tool_admission_rejected",
                    reason = "execution_conflict",
                    count = running
                );
                return Err(failure(
                    "ToolExecutionConflict",
                    "unfinished tool work prevents safe admission",
                ));
            }
            state.running += 1;
            state.exclusive = concurrency == ToolConcurrency::Exclusive;
            state.next_id += 1;
            let id = state.next_id;
            state.cancellations.insert(id, cancellation.clone());
            state.owners.insert(id, thread_id.to_owned());
            id
        };
        let permit = ExecutionPermit {
            state: self.state.clone(),
            concurrency,
            id,
        };
        let job = match context {
            Some(context) => executor.prepare_in_context(tool_name, arguments, context),
            None => executor.prepare(tool_name, arguments),
        };
        let (sender, receiver) = oneshot::channel();
        let (begin, ready) = std::sync::mpsc::channel();
        let supervisor = self.supervisor.clone();
        let dispatch = tracing::dispatcher::get_default(Clone::clone);
        let span = tracing::Span::current();
        let worker_dispatch = dispatch.clone();
        let worker_span = span.clone();
        let started = std::time::Instant::now();
        let spawn = std::thread::Builder::new()
            .name("codebase-agent-tool".to_owned())
            .spawn(move || {
                ready
                    .recv()
                    .expect("worker must be registered before execution");
                let _notification = ExitNotification { id, supervisor };
                tracing::dispatcher::with_default(&worker_dispatch, || {
                    worker_span.in_scope(|| {
                        tracing::info!(event = "tool_worker_started");
                        job(cancellation)
                    })
                })
            });
        let handle = spawn.map_err(|_| {
            tracing::warn!(
                event = "tool_admission_rejected",
                reason = "worker_start_failed"
            );
            failure("ToolWorkerStartFailed", "tool worker could not be started")
        })?;
        self.supervisor
            .send(WorkerEvent::Register(
                id,
                SupervisedWorker {
                    handle,
                    permit,
                    output: sender,
                    dispatch,
                    span,
                    started,
                },
            ))
            .unwrap_or_else(|_| panic!("supervisor lives while runtime or workers own senders"));
        begin
            .send(())
            .expect("registered worker waits for admission");
        Ok(receiver)
    }
}
