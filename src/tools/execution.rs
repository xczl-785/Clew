//! Supervised one-shot workers shared by an application execution domain.

use super::{ToolConcurrency, ToolExecutor, ToolResult, failure};
use crate::TurnCancellation;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;

/// A result may be published before cleanup, but returning certifies resource release.
pub type ManagedToolJob = Box<dyn FnOnce(TurnCancellation, ToolResultPublisher) + Send + 'static>;

pub struct ToolResultPublisher {
    id: u64,
    supervisor: std::sync::mpsc::Sender<WorkerEvent>,
    published: bool,
    approval: Option<crate::approvals::Receipt>,
}

impl ToolResultPublisher {
    /// Publish only after the worker has returned and its permit is released.
    pub fn complete(&mut self, result: ToolResult) -> bool {
        let result = match &self.approval {
            Some(receipt) => result.with_approval(receipt.clone()),
            None => result,
        };
        if self.published {
            return false;
        }
        self.published = true;
        self.supervisor
            .send(WorkerEvent::FinalResult(self.id, result))
            .is_ok()
    }

    /// Preserve admission when ownership could not be recovered after startup.
    pub fn quarantine(&mut self) -> bool {
        self.supervisor
            .send(WorkerEvent::Quarantine(self.id))
            .is_ok()
    }

    /// A confirmed command continuation belongs to its session, not to ordinary
    /// tool admission. The worker remains supervised to actual exit.
    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn release_command_admission(&self) {
        let _ = self.supervisor.send(WorkerEvent::CommandContinued(self.id));
    }

    /// At most one result enters the existing Call/Output path.
    pub fn publish(&mut self, result: ToolResult) -> bool {
        let result = match &self.approval {
            Some(receipt) => result.with_approval(receipt.clone()),
            None => result,
        };
        if self.published {
            return false;
        }
        self.published = true;
        self.supervisor
            .send(WorkerEvent::Result(self.id, result))
            .is_ok()
    }
}

#[derive(Clone)]
pub struct ToolExecutionRuntime {
    state: Arc<Mutex<ExecutionState>>,
    capacity: Option<usize>,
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
            *result_slot
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(work(&token));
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
        let result = value
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        result.ok_or_else(|| failure("HostPreparationFailed", "host worker did not return"))
    }
}

#[derive(Default)]
struct ExecutionState {
    running: usize,
    admitted: usize,
    admissions: std::collections::BTreeMap<AdmissionScope, Admission>,
    next_id: u64,
    cancellations: std::collections::BTreeMap<u64, TurnCancellation>,
    owners: std::collections::BTreeMap<u64, String>,
    completed: u64,
    detached_results: u64,
    panicked: u64,
    quarantined: usize,
    shutting_down: bool,
}

#[derive(Clone, Eq, PartialEq, Ord, PartialOrd)]
enum AdmissionScope {
    Shared,
    Owner(String),
}

#[derive(Default)]
struct Admission {
    calls: usize,
    exclusive: bool,
}

/// Execution-domain diagnostics, independent of durable Turn outcomes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ToolExecutionSnapshot {
    pub capacity: Option<usize>,
    /// All owned workers, including yielded commands and quarantined resources.
    pub running: usize,
    /// Ordinary tool admission only; a confirmed command can still be running.
    pub admitted: usize,
    pub cancellation_requested: usize,
    pub completed: u64,
    pub detached_results: u64,
    pub panicked: u64,
    /// Managed workers that panicked without certifying resource reclamation.
    pub quarantined: usize,
}

struct ExecutionPermit {
    state: Arc<Mutex<ExecutionState>>,
    admission_scope: Option<AdmissionScope>,
    id: u64,
}

impl ExecutionPermit {
    fn release_admission(&mut self, state: &mut ExecutionState) {
        if let Some(scope) = self.admission_scope.take() {
            state.admitted -= 1;
            let admission = state
                .admissions
                .get_mut(&scope)
                .expect("registered admission");
            admission.calls -= 1;
            if admission.calls == 0 {
                // Exclusive is the only call in its scope, so emptiness also
                // retires the Exclusive marker.
                state.admissions.remove(&scope);
            }
        }
    }
}

impl Drop for ExecutionPermit {
    fn drop(&mut self) {
        let state = self.state.clone();
        let mut state = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.running -= 1;
        state.cancellations.remove(&self.id);
        state.owners.remove(&self.id);
        self.release_admission(&mut state);
    }
}

struct SupervisedWorker {
    handle: std::thread::JoinHandle<ToolResult>,
    permit: ExecutionPermit,
    output: Option<oneshot::Sender<ToolResult>>,
    managed: bool,
    quarantine: bool,
    final_result: Option<ToolResult>,
    dispatch: tracing::Dispatch,
    span: tracing::Span,
    started: std::time::Instant,
}

enum WorkerEvent {
    Register(u64, SupervisedWorker),
    Result(u64, ToolResult),
    FinalResult(u64, ToolResult),
    #[cfg(any(windows, target_os = "macos"))]
    CommandContinued(u64),
    Quarantine(u64),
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
    // Panic does not prove that external resources have stopped. Keep admission
    // occupied for this execution domain; process shutdown remains the OS fallback.
    let mut quarantined = Vec::new();
    while let Ok(event) = events.recv() {
        match event {
            WorkerEvent::Register(id, worker) => {
                workers.insert(id, worker);
            }
            WorkerEvent::Quarantine(id) => {
                if let Some(worker) = workers.get_mut(&id) {
                    worker.quarantine = true;
                }
            }
            WorkerEvent::FinalResult(id, result) => {
                if let Some(worker) = workers.get_mut(&id) {
                    worker.final_result = Some(result);
                }
            }
            #[cfg(any(windows, target_os = "macos"))]
            WorkerEvent::CommandContinued(id) => {
                if let Some(worker) = workers.get_mut(&id) {
                    let state = worker.permit.state.clone();
                    let mut state = state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    worker.permit.release_admission(&mut state);
                }
            }
            WorkerEvent::Result(id, result) => {
                if let Some(worker) = workers.get_mut(&id)
                    && let Some(output) = worker.output.take()
                    && output.send(result).is_err()
                {
                    worker
                        .permit
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .detached_results += 1;
                }
            }
            WorkerEvent::Exited(id) => {
                let mut worker = workers
                    .remove(&id)
                    .expect("worker registered before execution");
                let joined = worker.handle.join();
                let panicked = joined.is_err();
                let result = match joined {
                    Ok(fallback) => worker.final_result.take().unwrap_or(fallback),
                    Err(_) => failure("ToolWorkerPanicked", "tool worker panicked"),
                };
                let state = worker.permit.state.clone();
                // Actual exit is confirmed before capacity or result delivery.
                if worker.quarantine || (panicked && worker.managed) {
                    state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .quarantined += 1;
                    quarantined.push(worker.permit);
                } else {
                    drop(worker.permit);
                }
                let detached = worker
                    .output
                    .take()
                    .is_some_and(|output| output.send(result).is_err());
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
                let mut state = state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                state.panicked += u64::from(panicked);
                state.detached_results += u64::from(detached);
                state.completed += 1;
            }
        }
    }
    debug_assert!(workers.is_empty());
}

impl ToolExecutionRuntime {
    /// Explicit shared admission limit, including actual ordinary calls that
    /// have been cancelled but not exited. Existing callers opt into this domain.
    pub fn new(capacity: usize) -> Self {
        Self::with_capacity(Some(capacity))
    }

    /// Keep shared supervision without implicit cross-owner contention. Only
    /// a configured limit opts into legacy shared admission/Exclusive.
    pub fn with_capacity(capacity: Option<usize>) -> Self {
        assert_ne!(
            capacity,
            Some(0),
            "tool execution capacity must be positive"
        );
        let (supervisor, events) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("clew-tool-supervisor".to_owned())
            .spawn(move || supervise_workers(events))
            .expect("tool supervisor could not be started");
        Self {
            state: Arc::new(Mutex::new(ExecutionState::default())),
            capacity,
            supervisor,
        }
    }

    pub fn snapshot(&self) -> ToolExecutionSnapshot {
        let state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        ToolExecutionSnapshot {
            capacity: self.capacity,
            running: state.running,
            admitted: state.admitted,
            cancellation_requested: state
                .cancellations
                .values()
                .filter(|token| token.is_cancelled())
                .count(),
            completed: state.completed,
            detached_results: state.detached_results,
            panicked: state.panicked,
            quarantined: state.quarantined,
        }
    }

    /// Diagnostic query across the supervised domain, not an admission check.
    pub fn has_exclusive_work(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .admissions
            .values()
            .any(|admission| admission.exclusive)
    }

    pub(crate) fn has_exclusive_work_for(&self, owner: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .admissions
            .get(&self.admission_scope(owner))
            .is_some_and(|admission| admission.exclusive)
    }

    /// Actual owner work, including yields and quarantined workers after a Turn returned.
    pub(crate) fn has_retained_work_for(&self, owner: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .owners
            .values()
            .any(|current| current == owner)
    }

    fn admission_scope(&self, owner: &str) -> AdmissionScope {
        if self.capacity.is_some() {
            AdmissionScope::Shared
        } else {
            AdmissionScope::Owner(owner.to_owned())
        }
    }

    /// Request cleanup for the execution domain without inventing Turn history.
    /// The caller may stop waiting; worker permits remain until actual exit.
    pub fn request_shutdown(&self) {
        let tokens: Vec<_> = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.shutting_down = true;
            state.cancellations.values().cloned().collect()
        };
        for token in tokens {
            token.cancel();
        }
    }

    /// Shutdown is a request; wait separately for the supervisor to confirm all
    /// actual worker exits. A false result preserves unconfirmed ownership facts.
    pub async fn shutdown_and_wait(&self, budget: std::time::Duration) -> bool {
        self.request_shutdown();
        let deadline = tokio::time::Instant::now() + budget;
        while self.snapshot().running != 0 {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        true
    }

    /// Includes cancelled workers until the supervisor has confirmed actual exit.
    pub fn has_running_thread(&self, thread_id: &str) -> bool {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
        self.start_authorized_in_context(
            executor,
            thread_id,
            tool_name,
            arguments,
            concurrency,
            cancellation,
            context,
            None,
        )
    }

    pub(crate) fn start_authorized_in_context<T: ToolExecutor>(
        &self,
        executor: &mut T,
        thread_id: &str,
        tool_name: &str,
        arguments: &str,
        concurrency: ToolConcurrency,
        cancellation: TurnCancellation,
        context: Option<super::ToolCallContext<'_>>,
        mut authorization: Option<crate::approvals::Authorization>,
    ) -> Result<oneshot::Receiver<ToolResult>, ToolResult> {
        if let Some(authorization) = &authorization {
            let identity = authorization.identity();
            let matches = context.as_ref().is_some_and(|context| {
                identity.thread_id == context.identity.thread_id().as_str()
                    && identity.session_id == context.identity.session_id().as_str()
                    && identity.turn == context.turn_id.value()
                    && identity.step == context.step_id.value()
                    && identity.call_id == context.call_id.value()
            });
            if !matches
                || authorization.action().tool_name() != tool_name
                || serde_json::from_str::<serde_json::Value>(arguments)
                    .ok()
                    .as_ref()
                    != Some(authorization.action().arguments())
            {
                return Err(super::approval_failure(
                    crate::approvals::ApprovalError::IdentityMismatch,
                ));
            }
        }
        let scope = self.admission_scope(thread_id);
        let id = {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.shutting_down {
                return Err(failure(
                    "ToolExecutionShuttingDown",
                    "execution domain is shutting down",
                ));
            }
            if let Some(capacity) = self.capacity
                && state.admitted >= capacity
            {
                let running = state.admitted;
                drop(state);
                tracing::warn!(
                    event = "tool_admission_rejected",
                    reason = "capacity_exhausted",
                    count = running,
                    capacity
                );
                return Err(failure(
                    "ToolExecutionCapacityExceeded",
                    "tool execution capacity is exhausted",
                ));
            }
            if let Some(admission) = state.admissions.get(&scope)
                && (admission.exclusive || concurrency == ToolConcurrency::Exclusive)
            {
                let running = admission.calls;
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
            let admission = state.admissions.entry(scope.clone()).or_default();
            admission.calls += 1;
            admission.exclusive = concurrency == ToolConcurrency::Exclusive;
            state.running += 1;
            state.admitted += 1;
            state.next_id += 1;
            let id = state.next_id;
            state.cancellations.insert(id, cancellation.clone());
            state.owners.insert(id, thread_id.to_owned());
            id
        };
        let permit = ExecutionPermit {
            state: self.state.clone(),
            admission_scope: Some(scope),
            id,
        };
        let managed_job = match authorization.as_ref() {
            Some(authorization) => executor.prepare_authorized_managed(
                tool_name,
                arguments,
                context.as_ref(),
                authorization,
            ),
            None => executor.prepare_managed(tool_name, arguments, context.as_ref()),
        };
        let managed = managed_job.is_some();
        let job: Box<
            dyn FnOnce(TurnCancellation, Option<crate::approvals::Receipt>) -> ToolResult + Send,
        > = match managed_job {
            Some(job) => {
                let supervisor = self.supervisor.clone();
                Box::new(move |token, receipt| {
                    let publisher = ToolResultPublisher {
                        id,
                        supervisor,
                        published: false,
                        approval: receipt,
                    };
                    job(token, publisher);
                    failure(
                        "ManagedToolResultMissing",
                        "managed worker returned without a result",
                    )
                })
            }
            None => {
                let job = match context {
                    Some(context) => match authorization.as_ref() {
                        Some(authorization) => executor.prepare_authorized_in_context(
                            tool_name,
                            arguments,
                            context,
                            authorization,
                        ),
                        None => executor.prepare_in_context(tool_name, arguments, context),
                    },
                    None => executor.prepare(tool_name, arguments),
                };
                Box::new(move |token, _| job(token))
            }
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
            .name("clew-tool".to_owned())
            .spawn(move || {
                ready
                    .recv()
                    .expect("worker must be registered before execution");
                let _notification = ExitNotification { id, supervisor };
                tracing::dispatcher::with_default(&worker_dispatch, || {
                    worker_span.in_scope(|| {
                        if cancellation.is_cancelled() {
                            return match authorization.as_ref() {
                                Some(authorization) => super::cancelled().with_approval(
                                    crate::approvals::Receipt::from_error(
                                        authorization.mode(),
                                        authorization.version(),
                                        crate::approvals::ApprovalError::Cancelled,
                                    ),
                                ),
                                None => super::cancelled(),
                            };
                        }
                        if let Some(authorization) = authorization.as_mut()
                            && let Err(error) = authorization.commit_start()
                        {
                            let receipt = crate::approvals::Receipt::from_error(
                                authorization.mode(),
                                authorization.version(),
                                error.clone(),
                            );
                            return super::approval_failure(error).with_approval(receipt);
                        }
                        tracing::info!(event = "tool_worker_started");
                        let receipt = authorization
                            .as_ref()
                            .map(|authorization| authorization.receipt());
                        let result = job(cancellation, receipt.clone());
                        match receipt {
                            Some(receipt) => result.with_approval(receipt),
                            None => result,
                        }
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
                    output: Some(sender),
                    managed,
                    quarantine: false,
                    final_result: None,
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

#[cfg(test)]
mod managed_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn permit_drop_recovers_poisoned_state_without_double_panic() {
        let state = Arc::new(Mutex::new(ExecutionState {
            running: 1,
            admitted: 1,
            ..Default::default()
        }));
        state.lock().unwrap().admissions.insert(
            AdmissionScope::Shared,
            Admission {
                calls: 1,
                exclusive: false,
            },
        );
        let poisoned = state.clone();
        let _ = std::panic::catch_unwind(move || {
            let _guard = poisoned.lock().unwrap();
            panic!("test poison");
        });
        drop(ExecutionPermit {
            state: state.clone(),
            admission_scope: Some(AdmissionScope::Shared),
            id: 1,
        });
        let state = state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(state.running, 0);
        assert_eq!(state.admitted, 0);
        assert!(state.admissions.is_empty());
    }

    struct Managed(Option<ManagedToolJob>);
    impl ToolExecutor for Managed {
        fn prepare(&mut self, _: &str, _: &str) -> super::super::ToolJob {
            panic!("managed job must use its resource-owning entry")
        }
        fn prepare_managed(
            &mut self,
            _: &str,
            _: &str,
            _: Option<&super::super::ToolCallContext<'_>>,
        ) -> Option<ManagedToolJob> {
            self.0.take()
        }
    }

    fn until(mut condition: impl FnMut() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while !condition() {
            assert!(Instant::now() < deadline, "supervisor deadline");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[tokio::test]
    async fn shutdown_waits_for_the_real_worker_exit() {
        let runtime = ToolExecutionRuntime::new(1);
        let mut executor = Managed(Some(Box::new(|token, mut output| {
            output.publish(ToolResult::success("running"));
            while !token.is_cancelled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            std::thread::sleep(Duration::from_millis(40));
        })));
        runtime
            .start(
                &mut executor,
                "owner",
                "managed",
                "{}",
                ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap()
            .await
            .unwrap();
        let started = Instant::now();
        assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
        assert!(started.elapsed() >= Duration::from_millis(35));
        assert_eq!(runtime.snapshot().running, 0);
    }

    #[test]
    fn early_result_does_not_release_capacity_or_conflict_and_shutdown_reaches_owner() {
        let runtime = ToolExecutionRuntime::new(2);
        let (release, wait) = std::sync::mpsc::channel();
        let (cancelled, cancellation_seen) = std::sync::mpsc::channel();
        let mut executor = Managed(Some(Box::new(move |token, mut output| {
            assert!(output.publish(ToolResult::failure("TimedOutUnconfirmed")));
            assert!(!output.publish(ToolResult::success("must not replace")));
            while !token.is_cancelled() {
                std::thread::sleep(Duration::from_millis(2));
            }
            cancelled.send(()).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        })));
        let mut result = runtime
            .start(
                &mut executor,
                "old",
                "managed",
                "{}",
                ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap();
        let mut received = None;
        until(|| {
            received = result.try_recv().ok();
            received.is_some()
        });
        assert_eq!(received.unwrap().content(), "TimedOutUnconfirmed");
        assert_eq!(runtime.snapshot().running, 1);
        assert!(runtime.has_running_thread("old"));
        let mut other = Managed(None);
        assert!(
            runtime
                .start(
                    &mut other,
                    "new",
                    "next",
                    "{}",
                    ToolConcurrency::Shared,
                    TurnCancellation::new()
                )
                .unwrap_err()
                .content()
                .contains("ToolExecutionConflict")
        );
        runtime.request_shutdown();
        cancellation_seen
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        assert_eq!(runtime.snapshot().running, 1);
        release.send(()).unwrap();
        until(|| runtime.snapshot().completed == 1);
        assert_eq!(runtime.snapshot().running, 0);
        assert_eq!(runtime.snapshot().quarantined, 0);
        assert!(
            runtime
                .start(
                    &mut other,
                    "new",
                    "next",
                    "{}",
                    ToolConcurrency::Shared,
                    TurnCancellation::new()
                )
                .unwrap_err()
                .content()
                .contains("ToolExecutionShuttingDown")
        );
    }

    #[test]
    fn managed_panic_keeps_capacity_quarantined() {
        let runtime = ToolExecutionRuntime::new(1);
        let mut executor = Managed(Some(Box::new(|_, mut result| {
            result.complete(ToolResult::success("must not survive panic"));
            panic!("fixture panic");
        })));
        let mut result = runtime
            .start(
                &mut executor,
                "owner",
                "managed",
                "{}",
                ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap();
        until(|| runtime.snapshot().quarantined == 1);
        let mut received = None;
        until(|| {
            received = result.try_recv().ok();
            received.is_some()
        });
        assert!(received.unwrap().content().contains("ToolWorkerPanicked"));
        assert_eq!(runtime.snapshot().running, 1);
        assert!(runtime.has_running_thread("owner"));
    }

    #[test]
    fn explicit_quarantine_survives_normal_worker_return() {
        let runtime = ToolExecutionRuntime::new(1);
        let mut executor = Managed(Some(Box::new(|_, mut result| {
            result.quarantine();
            result.publish(ToolResult::failure("startup resources unconfirmed"));
        })));
        let _result = runtime
            .start(
                &mut executor,
                "owner",
                "managed",
                "{}",
                ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap();
        until(|| runtime.snapshot().completed == 1);
        assert_eq!(runtime.snapshot().running, 1);
        assert_eq!(runtime.snapshot().quarantined, 1);
        assert_eq!(runtime.snapshot().panicked, 0);
    }
}
