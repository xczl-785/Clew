//! Session-owned command handles; supervised workers retain actual process ownership.
use super::backend::execution::{IncrementalOutput, OutputChunk};
use super::*;
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::Notify;

const RETAINED_COMMANDS: usize = 32;
const RETAINED_STREAM_BYTES: usize = 64 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default)]
pub(crate) struct CommandSessions(Arc<Host>);

#[derive(Default)]
struct Host {
    entries: Mutex<BTreeMap<String, Arc<Command>>>,
}

impl Drop for Host {
    fn drop(&mut self) {
        for command in self.entries.get_mut().unwrap().values() {
            command.stop.cancel();
        }
    }
}

struct Command {
    owner: String,
    stop: TurnCancellation,
    data: Mutex<Data>,
    changed: Notify,
}

#[derive(Default)]
struct Data {
    snapshot: Option<Snapshot>,
    stdout: PendingOutput,
    stderr: PendingOutput,
    terminal: bool,
    stopping: bool,
    error: Option<Value>,
}

#[derive(Default)]
struct PendingOutput {
    bytes: VecDeque<u8>,
    start: u64,
    end: u64,
    consumed: u64,
    read_failed: bool,
}

impl PendingOutput {
    fn append(&mut self, chunk: OutputChunk) {
        self.read_failed |= chunk.read_failed;
        if chunk.start_offset > self.end {
            self.bytes.clear();
            self.start = chunk.start_offset;
        }
        self.bytes.extend(chunk.bytes);
        self.end = chunk.end_offset;
        let discard = self.bytes.len().saturating_sub(RETAINED_STREAM_BYTES);
        self.bytes.drain(..discard);
        self.start = self.end - self.bytes.len() as u64;
    }

    fn unread(&self) -> bool {
        !self.bytes.is_empty() || self.consumed < self.start
    }

    fn take(&mut self, terminal: bool) -> Value {
        let count = STREAM_BYTES.min(self.bytes.len());
        let candidate: Vec<u8> = self.bytes.iter().take(count).copied().collect();
        let mut count = candidate.len();
        // Retain an incomplete trailing UTF-8 character for the next read. Actual
        // invalid bytes remain visible through lossy conversion.
        if !terminal || self.bytes.len() > count {
            let mut offset = 0;
            while let Err(error) = std::str::from_utf8(&candidate[offset..]) {
                offset += error.valid_up_to();
                match error.error_len() {
                    Some(length) => offset += length,
                    None => {
                        count = offset;
                        break;
                    }
                }
            }
        }
        let start = self.start;
        let dropped = (self.consumed < start)
            .then(|| json!({"start_offset":self.consumed,"end_offset":start}));
        let bytes: Vec<u8> = self.bytes.drain(..count).collect();
        self.start += count as u64;
        self.consumed = self.start;
        json!({"text":String::from_utf8_lossy(&bytes),"start_offset":start,
            "end_offset":self.start,"available_end_offset":self.end,
            "dropped":dropped,"read_failed":self.read_failed})
    }
}

impl CommandSessions {
    pub(crate) fn start_job(
        &self,
        adapter: &ExecutionAdapter,
        request: ExecutionRequest,
        options: ExecutionOptions,
        yield_time: Duration,
        owner: String,
    ) -> ManagedToolJob {
        // Reserve only in the admitted worker, after execution-time authorization.
        // The worker must not keep the Session host alive after its owner drops it.
        let host = Arc::downgrade(&self.0);
        let adapter = adapter.clone();
        Box::new(move |cancel, mut publisher| {
            if cancel.is_cancelled() {
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            }
            let Some(host) = host.upgrade() else {
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            };
            let (id, command) = match CommandSessions(host).reserve(owner) {
                Ok(value) => value,
                Err(error) => {
                    publisher.complete(error);
                    return;
                }
            };
            if cancel.is_cancelled() || command.stop.is_cancelled() {
                command.data.lock().unwrap().terminal = true;
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            }
            let started = Instant::now();
            match adapter.start(&request) {
                Ok(mut execution) => run_session(
                    &id,
                    &command,
                    &mut execution,
                    &cancel,
                    &mut publisher,
                    options,
                    yield_time,
                    started,
                ),
                Err(error) => {
                    command.data.lock().unwrap().terminal = true;
                    command.changed.notify_waiters();
                    publish_start_error(error, &mut publisher);
                }
            }
        })
    }

    fn reserve(&self, owner: String) -> Result<(String, Arc<Command>), ToolResult> {
        let mut entries = self.0.entries.lock().unwrap();
        while entries.len() >= RETAINED_COMMANDS {
            let removable = entries.iter().find_map(|(id, command)| {
                let data = command.data.lock().unwrap();
                (data.terminal && !data.stdout.unread() && !data.stderr.unread())
                    .then(|| id.clone())
            });
            match removable {
                Some(id) => {
                    entries.remove(&id);
                }
                None => {
                    return Err(control_error(
                        "CommandSessionCapacityExceeded",
                        "Command session storage is full. Wait for or stop an active command, or read the retained output of a completed command.",
                    ));
                }
            }
        }
        let id = format!(
            "command-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let command = Arc::new(Command {
            owner,
            stop: TurnCancellation::new(),
            data: Mutex::new(Data::default()),
            changed: Notify::new(),
        });
        entries.insert(id.clone(), command.clone());
        Ok((id, command))
    }

    pub(crate) fn control(
        &self,
        process_id: &str,
        owner: &str,
        stop: bool,
        yield_time: Duration,
        cancellation: TurnCancellation,
    ) -> impl std::future::Future<Output = ToolResult> + Send + 'static {
        let command = self
            .0
            .entries
            .lock()
            .unwrap()
            .get(process_id)
            .filter(|command| command.owner == owner)
            .cloned();
        let id = process_id.to_owned();
        async move {
            let Some(command) = command else {
                return control_error(
                    "UnknownCommandSession",
                    "No command with this identity belongs to the current session.",
                );
            };
            if cancellation.is_cancelled() {
                return control_cancelled();
            }
            if stop {
                command.stop.cancel();
                command.data.lock().unwrap().stopping = true;
            }
            let deadline = tokio::time::Instant::now() + yield_time;
            loop {
                let changed = command.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                {
                    let mut data = command.data.lock().unwrap();
                    if data.terminal
                        || data.stdout.unread()
                        || data.stderr.unread()
                        || tokio::time::Instant::now() >= deadline
                    {
                        // No await follows consumption: cancelling the observer
                        // cannot consume a chunk without returning its result.
                        return response(&id, &mut data);
                    }
                }
                tokio::select! { biased;
                    ()=cancellation.cancelled()=>return control_cancelled(),
                    ()=tokio::time::sleep_until(deadline)=>{},
                    ()=&mut changed=>{},
                }
            }
        }
    }
}

fn control_error(code: &str, message: &str) -> ToolResult {
    ToolResult::failure(json!({"error":{"code":code,"message":message}}).to_string())
}

fn control_cancelled() -> ToolResult {
    control_error(
        "CommandObservationCancelled",
        "Command observation was cancelled; the command was not stopped by this observation.",
    )
}

fn response(id: &str, data: &mut Data) -> ToolResult {
    let mut value = data
        .snapshot
        .as_ref()
        .map(|snapshot| serde_json::from_str::<Value>(outcome(snapshot).content()).unwrap())
        .unwrap_or_else(|| json!({"fact":"unknown","exit_code":null,"resources_reclaimed":false,"reclamation_scope":RECLAMATION_SCOPE}));
    value["process_id"] = json!(id);
    value["status"] = json!(if data.terminal {
        "completed"
    } else {
        "running"
    });
    value["state"] = json!(if data.terminal {
        "exited"
    } else if data.stopping {
        "stopping"
    } else if data.snapshot.as_ref().is_some_and(|snapshot| matches!(
        snapshot.fact,
        ExecutionFact::Unknown {
            started_observed: false
        }
    )) {
        "starting"
    } else {
        "running"
    });
    let mut stdout = data.stdout.take(data.terminal);
    let mut stderr = data.stderr.take(data.terminal);
    value["stdout"] = stdout["text"].clone();
    value["stderr"] = stderr["text"].clone();
    stdout.as_object_mut().unwrap().remove("text");
    stderr.as_object_mut().unwrap().remove("text");
    value["stdout_truncated"] = json!(stdout["dropped"].is_object());
    value["stderr_truncated"] = json!(stderr["dropped"].is_object());
    if let Some(snapshot) = &data.snapshot {
        // The legacy head capture may be truncated while incremental output is
        // still complete. Describe this observation's gaps, not that old head.
        let mut observed = snapshot.clone();
        observed.stdout.truncated = stdout["dropped"].is_object();
        observed.stderr.truncated = stderr["dropped"].is_object();
        value["diagnostic"] = json!(outcome_diagnostic(&observed));
    }
    value["stdout_chunk"] = stdout;
    value["stderr_chunk"] = stderr;
    value["output_pending"] = json!(data.stdout.unread() || data.stderr.unread());
    if let Some(error) = &data.error {
        value["error"] = error.clone();
    }
    let failed = data.error.is_some()
        || data.terminal && data.snapshot.as_ref().is_none_or(|s| outcome(s).is_error());
    if failed {
        ToolResult::failure(value.to_string())
    } else {
        ToolResult::success(value.to_string())
    }
}

trait SessionProcess: OwnedProcess {
    fn take_output(&mut self) -> IncrementalOutput;
}
impl SessionProcess for Execution {
    fn take_output(&mut self) -> IncrementalOutput {
        Execution::take_output(self, STREAM_BYTES)
    }
}

fn run_session(
    id: &str,
    command: &Command,
    process: &mut impl SessionProcess,
    cancellation: &TurnCancellation,
    publisher: &mut ToolResultPublisher,
    options: ExecutionOptions,
    yield_time: Duration,
    started: Instant,
) {
    let mut stopping = None;
    let mut stop_delivered = false;
    let mut published = false;
    let mut continued = false;
    loop {
        if stopping.is_none() {
            if cancellation.is_cancelled() || command.stop.is_cancelled() {
                stopping = Some(false);
            } else if started.elapsed() >= options.execution_timeout {
                stopping = Some(true);
            }
        }
        if let Some(timed_out) = stopping
            && !stop_delivered
        {
            stop_delivered = process.stop(timed_out).is_ok();
        }
        if stopping.is_some() {
            command.data.lock().unwrap().stopping = true;
        }
        match process.observe(POLL) {
            Ok(snapshot) => {
                let terminal = snapshot.resources_reclaimed;
                let mut data = command.data.lock().unwrap();
                data.stopping |= snapshot.stop_reason.is_some() && !terminal;
                loop {
                    let output = process.take_output();
                    let pending = output.stdout.end_offset < output.stdout.available_end_offset
                        || output.stderr.end_offset < output.stderr.available_end_offset;
                    data.stdout.append(output.stdout);
                    data.stderr.append(output.stderr);
                    if !terminal || !pending {
                        break;
                    }
                }
                let started_observed = matches!(
                    snapshot.fact,
                    ExecutionFact::Unknown {
                        started_observed: true
                    } | ExecutionFact::RootExited(_)
                );
                data.snapshot = Some(snapshot);
                data.error = None;
                data.terminal = terminal;
                let observation_due = started.elapsed() >= yield_time;
                if !continued && !terminal && !data.stopping && started_observed && observation_due
                {
                    // The host already holds the exact command identity; release
                    // ordinary admission before exposing a successful continuation.
                    publisher.release_command_admission();
                    continued = true;
                }
                if !published && (terminal || observation_due) {
                    let result = response(id, &mut data);
                    if terminal {
                        publisher.complete(result);
                    } else {
                        publisher.publish(result);
                    }
                    published = true;
                }
                drop(data);
                command.changed.notify_waiters();
                if terminal {
                    return;
                }
            }
            Err(_) => {
                let mut data = command.data.lock().unwrap();
                data.stopping = true;
                data.error = Some(json!({"code":"RestrictedExecutionObservationUnconfirmed",
                    "message":"Execution observation and resource reclamation are unconfirmed; the owner continues stopping this command."}));
                if !published {
                    publisher.publish(response(id, &mut data));
                    published = true;
                }
                drop(data);
                command.changed.notify_waiters();
                stopping.get_or_insert(false);
                stop_delivered = false;
                std::thread::sleep(POLL);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    #[cfg(windows)]
    #[test]
    fn unrestricted_native_child() {
        if std::env::var_os("CBA_FULL_SESSION_CHILD").is_none() {
            return;
        }
        println!("full-session-running");
        loop {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn unrestricted_session_continues_and_stops_under_same_worker_owner() {
        use crate::{ToolConcurrency, ToolExecutionRuntime};
        let sessions = CommandSessions::default();
        let request = ExecutionRequest {
            argv: vec![
                std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                "--exact".into(),
                "restricted_execution::command_sessions::tests::unrestricted_native_child".into(),
                "--nocapture".into(),
            ],
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            environment: Environment::Explicit(vec!["CBA_FULL_SESSION_CHILD=1".into()]),
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Allow,
        };
        let job = sessions.start_job(
            &ExecutionAdapter::unrestricted(),
            request,
            ExecutionOptions::default(),
            Duration::from_millis(20),
            "owner".into(),
        );
        let runtime = ToolExecutionRuntime::new(1);
        let mut executor = Managed(Some(job));
        let receiver = runtime
            .start(
                &mut executor,
                "thread",
                "fixture",
                "{}",
                ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap();
        let first = tokio::time::timeout(Duration::from_secs(5), receiver)
            .await
            .unwrap()
            .unwrap();
        let value: Value = serde_json::from_str(first.content()).unwrap();
        assert_eq!(value["state"], "running");
        assert_eq!(runtime.snapshot().running, 1);
        assert!(!runtime.has_exclusive_work());
        assert_eq!(runtime.snapshot().admitted, 0);
        let id = value["process_id"].as_str().unwrap();
        let stopped = sessions
            .control(
                id,
                "owner",
                true,
                Duration::from_secs(2),
                TurnCancellation::new(),
            )
            .await;
        let value: Value = serde_json::from_str(stopped.content()).unwrap();
        assert_eq!(value["state"], "exited");
        assert_eq!(value["resources_reclaimed"], true);
        assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
        assert_eq!(runtime.snapshot().running, 0);
        assert!(!runtime.has_exclusive_work());
    }

    #[test]
    fn output_keeps_utf8_tail_and_reports_bounded_buffer_gaps() {
        let mut output = PendingOutput::default();
        output.append(OutputChunk {
            bytes: vec![0xe4, 0xb8],
            end_offset: 2,
            available_end_offset: 2,
            ..Default::default()
        });
        assert_eq!(output.take(false)["text"], "");
        output.append(OutputChunk {
            bytes: vec![0xad],
            start_offset: 2,
            end_offset: 3,
            available_end_offset: 3,
            ..Default::default()
        });
        assert_eq!(output.take(false)["text"], "中");
        output.append(OutputChunk {
            bytes: vec![b'x'; RETAINED_STREAM_BYTES + 5],
            start_offset: 3,
            end_offset: 3 + (RETAINED_STREAM_BYTES + 5) as u64,
            ..Default::default()
        });
        let chunk = output.take(false);
        assert_eq!(chunk["dropped"], json!({"start_offset":3,"end_offset":8}));
        assert_eq!(chunk["text"].as_str().unwrap().len(), STREAM_BYTES);
    }

    #[tokio::test]
    async fn owner_mismatch_and_cancelled_poll_do_not_consume_or_stop_command() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let wrong = sessions
            .control(&id, "other", true, Duration::ZERO, TurnCancellation::new())
            .await;
        assert!(wrong.content().contains("UnknownCommandSession"));
        assert!(!command.stop.is_cancelled());
        command.data.lock().unwrap().stdout.append(OutputChunk {
            bytes: b"kept".to_vec(),
            end_offset: 4,
            available_end_offset: 4,
            ..Default::default()
        });
        let cancel = TurnCancellation::new();
        cancel.cancel();
        assert!(
            sessions
                .control(&id, "owner", false, Duration::ZERO, cancel)
                .await
                .is_error()
        );
        assert!(!command.stop.is_cancelled());
        let result = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let value: Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(value["stdout"], "kept");
        let clone = sessions.clone();
        drop(sessions);
        assert!(!command.stop.is_cancelled());
        drop(clone);
        assert!(command.stop.is_cancelled());
    }

    #[test]
    fn terminal_output_is_retained_and_capacity_is_bounded() {
        let sessions = CommandSessions::default();
        for _ in 0..RETAINED_COMMANDS {
            let (_, command) = sessions.reserve("owner".into()).unwrap();
            let mut data = command.data.lock().unwrap();
            data.terminal = true;
            data.stdout.append(OutputChunk {
                bytes: vec![b'x'],
                end_offset: 1,
                available_end_offset: 1,
                ..Default::default()
            });
        }
        assert!(sessions.reserve("owner".into()).is_err());
        let first = sessions
            .0
            .entries
            .lock()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .clone();
        first.data.lock().unwrap().stdout.take(true);
        assert!(sessions.reserve("owner".into()).is_ok());
        assert_eq!(sessions.0.entries.lock().unwrap().len(), RETAINED_COMMANDS);
    }

    struct FakeProcess {
        started: Option<Arc<AtomicBool>>,
        stopped: bool,
        output_taken: bool,
        observation_failure: bool,
    }
    impl OwnedProcess for FakeProcess {
        fn observe(&mut self, _: Duration) -> io::Result<Snapshot> {
            if self.observation_failure {
                self.observation_failure = false;
                return Err(io::Error::other("fixture observer loss"));
            }
            std::thread::sleep(Duration::from_millis(1));
            Ok(Snapshot {
                fact: ExecutionFact::Unknown {
                    started_observed: self
                        .started
                        .as_ref()
                        .is_none_or(|started| started.load(Ordering::Acquire)),
                },
                stop_reason: self.stopped.then_some(StopReason::Cancelled),
                resources_reclaimed: self.stopped,
                stdout: Default::default(),
                stderr: Default::default(),
            })
        }
        fn stop(&mut self, _: bool) -> io::Result<()> {
            self.stopped = true;
            Ok(())
        }
    }
    impl SessionProcess for FakeProcess {
        fn take_output(&mut self) -> IncrementalOutput {
            let stdout = if self.output_taken {
                OutputChunk {
                    start_offset: 5,
                    end_offset: 5,
                    available_end_offset: 5,
                    ..Default::default()
                }
            } else {
                self.output_taken = true;
                OutputChunk {
                    bytes: b"first".to_vec(),
                    end_offset: 5,
                    available_end_offset: 5,
                    ..Default::default()
                }
            };
            IncrementalOutput {
                stdout,
                stderr: Default::default(),
            }
        }
    }
    struct Managed(Option<ManagedToolJob>);
    impl crate::ToolExecutor for Managed {
        fn prepare(&mut self, _: &str, _: &str) -> crate::ToolJob {
            panic!("managed only")
        }
        fn prepare_managed(
            &mut self,
            _: &str,
            _: &str,
            _: Option<&crate::ToolCallContext<'_>>,
        ) -> Option<ManagedToolJob> {
            self.0.take()
        }
    }

    #[tokio::test]
    async fn yielded_command_releases_tool_admission_but_stop_and_last_host_drop_still_reach_worker()
     {
        for stop_mode in ["stop", "drop", "cancel", "timeout"] {
            let sessions = CommandSessions::default();
            let (id, command) = sessions.reserve("owner".into()).unwrap();
            let job_id = id.clone();
            let job_command = command.clone();
            let cancel = TurnCancellation::new();
            let launch_cancel = cancel.clone();
            let mut executor = Managed(Some(Box::new(move |cancel, mut publisher| {
                let mut fake = FakeProcess {
                    started: None,
                    stopped: false,
                    output_taken: false,
                    observation_failure: false,
                };
                run_session(
                    &job_id,
                    &job_command,
                    &mut fake,
                    &cancel,
                    &mut publisher,
                    ExecutionOptions {
                        execution_timeout: if stop_mode == "timeout" {
                            Duration::from_millis(20)
                        } else {
                            Duration::from_secs(30)
                        },
                        ..ExecutionOptions::default()
                    },
                    Duration::ZERO,
                    Instant::now(),
                );
            })));
            let runtime = crate::ToolExecutionRuntime::new(1);
            let receiver = runtime
                .start(
                    &mut executor,
                    "owner",
                    "run_command",
                    "{}",
                    crate::ToolConcurrency::Exclusive,
                    launch_cancel,
                )
                .unwrap();
            let first = receiver.await.unwrap();
            let first: Value = serde_json::from_str(first.content()).unwrap();
            assert_eq!(first["state"], "running");
            assert_eq!(first["stdout"], "first");
            assert_eq!(runtime.snapshot().running, 1);
            assert!(
                !runtime.has_exclusive_work(),
                "a usable command handle must release ordinary tool admission"
            );
            assert!(runtime.has_running_thread("owner"));
            if stop_mode == "drop" {
                drop(sessions);
            } else if stop_mode == "cancel" {
                cancel.cancel();
            } else if stop_mode == "stop" {
                let result = sessions
                    .control(
                        &id,
                        "owner",
                        true,
                        Duration::from_secs(1),
                        TurnCancellation::new(),
                    )
                    .await;
                let value: Value = serde_json::from_str(result.content()).unwrap();
                assert!(matches!(
                    value["state"].as_str(),
                    Some("stopping" | "exited")
                ));
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while runtime.snapshot().running != 0 {
                assert!(Instant::now() < deadline);
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            let data = command.data.lock().unwrap();
            assert!(data.terminal);
            assert!(data.snapshot.as_ref().unwrap().resources_reclaimed);
            assert_eq!(runtime.snapshot().quarantined, 0);
        }
    }

    #[tokio::test]
    async fn an_unconfirmed_start_keeps_admission_until_the_same_handle_can_continue() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let command_id = id.clone();
        let started = Arc::new(AtomicBool::new(false));
        let start_signal = started.clone();
        let mut executor = Managed(Some(Box::new(move |token, mut publisher| {
            let mut fake = FakeProcess {
                started: Some(start_signal),
                stopped: false,
                output_taken: false,
                observation_failure: false,
            };
            run_session(
                &command_id,
                &command,
                &mut fake,
                &token,
                &mut publisher,
                ExecutionOptions::default(),
                Duration::ZERO,
                Instant::now(),
            );
        })));
        let runtime = crate::ToolExecutionRuntime::new(1);
        let first = runtime
            .start(
                &mut executor,
                "owner",
                "run_command",
                "{}",
                crate::ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap()
            .await
            .unwrap();
        let value: Value = serde_json::from_str(first.content()).unwrap();
        assert_eq!(value["state"], "starting");
        assert_eq!(value["started_observed"], false);
        assert_eq!(value["process_id"], id);
        assert_eq!(runtime.snapshot().admitted, 1);
        assert!(runtime.has_exclusive_work());

        started.store(true, Ordering::Release);
        tokio::time::timeout(Duration::from_secs(2), async {
            while runtime.snapshot().admitted != 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(runtime.has_running_thread("owner"));
        let snapshot = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let snapshot: Value = serde_json::from_str(snapshot.content()).unwrap();
        assert_eq!(snapshot["process_id"], id);
        assert_eq!(snapshot["state"], "running");
        assert_eq!(snapshot["resources_reclaimed"], false);
        assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
        assert!(!runtime.has_running_thread("owner"));
    }

    #[test]
    fn maximally_escaped_chunks_stay_within_tool_output_bound() {
        let mut data = Data::default();
        for stream in [&mut data.stdout, &mut data.stderr] {
            stream.append(OutputChunk {
                bytes: vec![0; STREAM_BYTES],
                end_offset: STREAM_BYTES as u64,
                available_end_offset: STREAM_BYTES as u64,
                ..Default::default()
            });
        }
        let output = response("command-test", &mut data);
        assert!(
            output.content().len() <= 32 * 1024,
            "{}",
            output.content().len()
        );
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert!(value["stdout_chunk"].get("text").is_none());
        assert_eq!(value["stdout_chunk"]["end_offset"], STREAM_BYTES);
    }

    #[tokio::test]
    async fn observation_failure_publishes_a_controllable_stopping_identity() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let job_id = id.clone();
        let job_command = command.clone();
        let mut executor = Managed(Some(Box::new(move |cancel, mut publisher| {
            let mut fake = FakeProcess {
                started: None,
                stopped: false,
                output_taken: false,
                observation_failure: true,
            };
            run_session(
                &job_id,
                &job_command,
                &mut fake,
                &cancel,
                &mut publisher,
                ExecutionOptions::default(),
                Duration::from_secs(1),
                Instant::now(),
            );
        })));
        let runtime = crate::ToolExecutionRuntime::new(1);
        let output = runtime
            .start(
                &mut executor,
                "owner",
                "run_command",
                "{}",
                crate::ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap()
            .await
            .unwrap();
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["process_id"], id);
        assert_eq!(value["state"], "stopping");
        assert_eq!(value["resources_reclaimed"], false);
        assert!(output.is_error());
        let deadline = Instant::now() + Duration::from_secs(2);
        while runtime.snapshot().running != 0 {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let output = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["state"], "exited");
        assert_eq!(value["resources_reclaimed"], true);
        assert!(value.get("error").is_none());
    }
}
