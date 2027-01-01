//! Host-owned execution. A timed observation never transfers or drops ownership.

use crate::job::{DrainStatus, ExecutionJob};
use crate::{
    launcher,
    protocol::{self, Event, ExecutionFact, Observer},
    request::ExecutionRequest,
};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject};

pub use crate::stdio::{ProtocolPipes, StdioExecution};

pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const INCREMENTAL_OUTPUT_BYTES: usize = 64 * 1024;

/// Launch failure facts, independent of OS error text or transport details.
/// Only Unconfirmed permits a process to have been created; callers must retain
/// their execution-domain quarantine in that case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    #[error("invalid or oversized execution request")]
    InvalidRequest,
    #[error("helper is unavailable")]
    HelperUnavailable,
    #[error("execution process was not started")]
    NotStarted,
    #[error("execution and cleanup are unconfirmed")]
    Unconfirmed,
}

#[derive(Clone, Debug, Default)]
pub struct CapturedOutput {
    pub bytes: Vec<u8>,
    pub truncated: bool,
    pub read_failed: bool,
}

/// Half-open byte interval omitted before the returned incremental output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputGap {
    pub start_offset: u64,
    pub end_offset: u64,
}

/// Raw bytes from one stream. Offsets are absolute from the stream's start.
/// The next read continues at end_offset unless newer output overflows the ring.
#[derive(Clone, Debug, Default)]
pub struct OutputChunk {
    pub bytes: Vec<u8>,
    pub start_offset: u64,
    pub end_offset: u64,
    /// Total bytes captured at this observation, including any retained tail.
    pub available_end_offset: u64,
    pub dropped: Option<OutputGap>,
    pub read_failed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct IncrementalOutput {
    pub stdout: OutputChunk,
    pub stderr: OutputChunk,
}

#[derive(Default)]
struct OutputCapture {
    log: Option<std::fs::File>,
    head: CapturedOutput,
    pending: VecDeque<u8>,
    produced: u64,
    consumed: u64,
}

impl OutputCapture {
    fn append(&mut self, bytes: &[u8], head_limit: usize) {
        if let Some(log) = &mut self.log {
            if log.write_all(bytes).is_err() {
                self.head.read_failed = true;
            }
        }
        let keep = bytes
            .len()
            .min(head_limit.saturating_sub(self.head.bytes.len()));
        self.head.bytes.extend_from_slice(&bytes[..keep]);
        self.head.truncated |= keep < bytes.len();
        self.produced += bytes.len() as u64;
        if bytes.len() >= INCREMENTAL_OUTPUT_BYTES {
            self.pending.clear();
            self.pending
                .extend(&bytes[bytes.len() - INCREMENTAL_OUTPUT_BYTES..]);
        } else {
            let discard = self
                .pending
                .len()
                .saturating_add(bytes.len())
                .saturating_sub(INCREMENTAL_OUTPUT_BYTES);
            self.pending.drain(..discard);
            self.pending.extend(bytes);
        }
    }

    fn take_output(&mut self, maximum_bytes: usize) -> OutputChunk {
        let start_offset = self.produced - self.pending.len() as u64;
        let count = maximum_bytes.min(self.pending.len());
        let bytes = self.pending.drain(..count).collect();
        let end_offset = start_offset + count as u64;
        let dropped = (self.consumed < start_offset).then_some(OutputGap {
            start_offset: self.consumed,
            end_offset: start_offset,
        });
        self.consumed = end_offset;
        OutputChunk {
            bytes,
            start_offset,
            end_offset,
            available_end_offset: self.produced,
            dropped,
            read_failed: self.head.read_failed,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Cancelled,
    TimedOut,
    Completed,
    HelperLost,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub fact: ExecutionFact,
    pub stop_reason: Option<StopReason>,
    /// True only after the outer job is empty and all pipe workers have ended.
    pub resources_reclaimed: bool,
    pub stdout: CapturedOutput,
    pub stderr: CapturedOutput,
}

enum Control {
    Event(Event),
    Invalid,
    Closed,
}

pub struct Execution {
    job: ExecutionJob,
    process: OwnedHandle,
    unrestricted: bool,
    observer: Option<Observer>,
    fact: ExecutionFact,
    control: mpsc::Receiver<Control>,
    workers: Vec<JoinHandle<()>>,
    stdout: Arc<Mutex<OutputCapture>>,
    stderr: Arc<Mutex<OutputCapture>>,
    stop_reason: Option<StopReason>,
    reclaimed: bool,
}

struct FlushLog(Arc<Mutex<OutputCapture>>);
impl Drop for FlushLog {
    fn drop(&mut self) {
        let mut out = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(log) = out.log.take() {
            if log.sync_all().is_err() {
                out.head.read_failed = true;
            }
        }
    }
}

fn drain(mut reader: impl Read, limit: usize, output: Arc<Mutex<OutputCapture>>) {
    let _flush = FlushLog(output.clone());
    let mut buffer = [0; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => {
                output
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .append(&buffer[..count], limit);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                output
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .head
                    .read_failed = true;
                return;
            }
        }
    }
}

impl Execution {
    /// No policy is silently discarded: callers must explicitly supply an
    /// unrestricted resource request and a host-filtered environment.
    pub fn start_unrestricted(
        request: &ExecutionRequest,
        output_limit: usize,
    ) -> Result<Self, StartError> {
        Self::start_unrestricted_logged(request, output_limit, None, None)
    }
    pub fn start_unrestricted_logged(
        request: &ExecutionRequest,
        output_limit: usize,
        stdout_log: Option<std::fs::File>,
        stderr_log: Option<std::fs::File>,
    ) -> Result<Self, StartError> {
        use crate::request::{Environment, NetworkMode};
        request.validate().map_err(|_| StartError::InvalidRequest)?;
        if !Path::new(&request.argv[0]).is_absolute()
            || !matches!(request.environment, Environment::Explicit(_))
            || request.network != NetworkMode::Allow
            || !request.filesystem.readwrite.is_empty()
            || !request.filesystem.readonly.is_empty()
            || !request.filesystem.denied.is_empty()
            || request.filesystem.readonly_volume_snapshot.is_some()
            || serde_json::to_vec(request)
                .map_err(|_| StartError::InvalidRequest)?
                .len()
                > MAX_REQUEST_BYTES
        {
            return Err(StartError::InvalidRequest);
        }
        let workload = launcher::spawn_unrestricted(request).map_err(|error| match error {
            launcher::SpawnError::NotCreated(_) => StartError::NotStarted,
            launcher::SpawnError::Unconfirmed(_) => StartError::Unconfirmed,
        })?;
        let stdout = Arc::new(Mutex::new(OutputCapture {
            log: stdout_log,
            ..Default::default()
        }));
        let stderr = Arc::new(Mutex::new(OutputCapture {
            log: stderr_log,
            ..Default::default()
        }));
        let (_sender, control) = mpsc::channel();
        let mut execution = Self {
            job: workload.job,
            process: workload.process,
            unrestricted: true,
            observer: None,
            fact: ExecutionFact::Unknown {
                started_observed: true,
            },
            control,
            workers: Vec::new(),
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            stop_reason: None,
            reclaimed: false,
        };
        for (name, pipe, output) in [
            ("full-access-stdout", workload.stdout, stdout),
            ("full-access-stderr", workload.stderr, stderr),
        ] {
            let worker = thread::Builder::new()
                .name(name.into())
                .spawn(move || drain(pipe, output_limit, output))
                .map_err(|_| StartError::Unconfirmed)?;
            execution.workers.push(worker);
        }
        Ok(execution)
    }

    pub fn start(
        helper: &Path,
        request: &ExecutionRequest,
        output_limit: usize,
    ) -> Result<Self, StartError> {
        Self::start_logged(helper, request, output_limit, None, None)
    }
    pub fn start_logged(
        helper: &Path,
        request: &ExecutionRequest,
        output_limit: usize,
        stdout_log: Option<std::fs::File>,
        stderr_log: Option<std::fs::File>,
    ) -> Result<Self, StartError> {
        request.validate().map_err(|_| StartError::InvalidRequest)?;
        let bytes = serde_json::to_vec(request).map_err(|_| StartError::InvalidRequest)?;
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(StartError::InvalidRequest);
        }
        if !helper.is_file() {
            return Err(StartError::HelperUnavailable);
        }
        let helper = launcher::spawn(helper).map_err(|error| match error {
            launcher::SpawnError::NotCreated(_) => StartError::NotStarted,
            launcher::SpawnError::Unconfirmed(_) => StartError::Unconfirmed,
        })?;
        let stdout = Arc::new(Mutex::new(OutputCapture {
            log: stdout_log,
            ..Default::default()
        }));
        let stderr = Arc::new(Mutex::new(OutputCapture {
            log: stderr_log,
            ..Default::default()
        }));
        let (tx, control) = mpsc::channel();
        let mut execution = Self {
            job: helper.job,
            process: helper.process,
            unrestricted: false,
            observer: Some(Observer::default()),
            fact: ExecutionFact::Unknown {
                started_observed: false,
            },
            control,
            workers: Vec::new(),
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            stop_reason: None,
            reclaimed: false,
        };
        // Keep the Job in an owner before any fallible worker spawn. A failure
        // closes KILL_ON_JOB_CLOSE and returns Unconfirmed, never an unsandboxed retry.
        for (name, pipe, output) in [
            ("mxc-stdout", helper.stdout, stdout),
            ("mxc-stderr", helper.stderr, stderr.clone()),
        ] {
            let worker = thread::Builder::new()
                .name(name.into())
                .spawn(move || drain(pipe, output_limit, output))
                .map_err(|_| StartError::Unconfirmed)?;
            execution.workers.push(worker);
        }
        let worker = thread::Builder::new()
            .name("mxc-diagnostics".into())
            .spawn(move || {
                let mut bytes = Vec::new();
                if helper
                    .diagnostics
                    .take(crate::diagnostics::MAX_DIAGNOSTIC_BYTES as u64)
                    .read_to_end(&mut bytes)
                    .is_ok()
                {
                    stderr
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .append(&bytes, output_limit);
                }
            })
            .map_err(|_| StartError::Unconfirmed)?;
        execution.workers.push(worker);
        let worker = thread::Builder::new()
            .name("mxc-request".into())
            .spawn(move || {
                let mut input = helper.input;
                // Request EOF/BrokenPipe is transport evidence, not a protocol
                // violation. The helper can reject before consuming the request.
                // Only the private control reader may invalidate control facts.
                let _ = input.write_all(&bytes);
            })
            .map_err(|_| StartError::Unconfirmed)?;
        execution.workers.push(worker);
        let worker = thread::Builder::new()
            .name("mxc-control".into())
            .spawn(move || {
                let mut pipe = helper.control;
                loop {
                    match protocol::read_event(&mut pipe) {
                        Ok(Some(event)) => {
                            if tx.send(Control::Event(event)).is_err() {
                                return;
                            }
                        }
                        Ok(None) => {
                            let _ = tx.send(Control::Closed);
                            return;
                        }
                        Err(_) => {
                            let _ = tx.send(Control::Invalid);
                            return;
                        }
                    }
                }
            })
            .map_err(|_| StartError::Unconfirmed)?;
        execution.workers.push(worker);
        Ok(execution)
    }

    pub fn cancel(&mut self) -> io::Result<()> {
        self.stop(StopReason::Cancelled)
    }

    pub fn timeout(&mut self) -> io::Result<()> {
        self.stop(StopReason::TimedOut)
    }

    /// Consume at most maximum_bytes from each stream's 64 KiB ring. Retains
    /// unread bytes, including after reclamation. This does not wait or alter
    /// process ownership; the command owner uses observe to wait for progress.
    /// Decoding bytes and handling split UTF-8 characters belong to the caller.
    pub fn take_output(&mut self, maximum_bytes: usize) -> IncrementalOutput {
        IncrementalOutput {
            stdout: self
                .stdout
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take_output(maximum_bytes),
            stderr: self
                .stderr
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take_output(maximum_bytes),
        }
    }

    fn stop(&mut self, reason: StopReason) -> io::Result<()> {
        if self.reclaimed {
            return Ok(());
        }
        if self.stop_reason.is_none() {
            self.stop_reason = Some(reason);
        }
        self.job.terminate(u32::MAX)
    }

    fn drain_control(&mut self) -> io::Result<()> {
        while let Ok(control) = self.control.try_recv() {
            match control {
                Control::Event(event) => {
                    let valid = self
                        .observer
                        .as_mut()
                        .is_some_and(|o| o.accept(event).is_ok());
                    if !valid {
                        if !matches!(
                            self.stop_reason,
                            Some(StopReason::Cancelled | StopReason::TimedOut)
                        ) {
                            self.stop_reason = Some(StopReason::HelperLost);
                        }
                        self.stop(StopReason::HelperLost)?;
                    } else if matches!(
                        event,
                        Event::Exited(_) | Event::Rejected(_) | Event::LaunchFailedUnconfirmed
                    ) {
                        self.stop(StopReason::Completed)?;
                    }
                }
                Control::Invalid => {
                    if let Some(observer) = self.observer.as_mut() {
                        observer.invalidate();
                    }
                    if !matches!(
                        self.stop_reason,
                        Some(StopReason::Cancelled | StopReason::TimedOut)
                    ) {
                        self.stop_reason = Some(StopReason::HelperLost);
                    }
                    self.job.terminate(u32::MAX)?;
                }
                Control::Closed => {
                    self.job.terminate(u32::MAX)?;
                }
            }
        }
        Ok(())
    }

    /// Wait at most this observation budget, retaining the execution object and
    /// its job when reclamation is unconfirmed. This is not an execution timeout.
    pub fn observe(&mut self, budget: Duration) -> io::Result<Snapshot> {
        let start = Instant::now();
        loop {
            self.drain_control()?;
            // Helper exit requests cleanup, but terminal facts are classified only
            // after all channel events have arrived. Never race stderr or EOF.
            if unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
                if self.unrestricted && !matches!(self.fact, ExecutionFact::RootExited(_)) {
                    let mut code = 0;
                    // SAFETY: This owner retains the exact process handle; no
                    // PID lookup or reuse is involved in observing its result.
                    if unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) } == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    self.fact = ExecutionFact::RootExited(code as i32);
                    self.stop_reason.get_or_insert(StopReason::Completed);
                }
                self.job.terminate(u32::MAX)?;
            }
            if self.job.wait_empty(Duration::ZERO)? == DrainStatus::Empty
                && self.workers.iter().all(JoinHandle::is_finished)
            {
                self.drain_control()?;
                for worker in self.workers.drain(..) {
                    if worker.join().is_err()
                        && let Some(observer) = self.observer.as_mut()
                    {
                        observer.invalidate();
                    }
                }
                if let Some(observer) = self.observer.take() {
                    self.fact = observer.finish();
                    if self.stop_reason.is_none() {
                        self.stop_reason = Some(StopReason::HelperLost);
                    }
                }
                self.reclaimed = true;
            }
            if self.reclaimed || start.elapsed() >= budget {
                return Ok(Snapshot {
                    fact: self.observer.as_ref().map_or(self.fact, Observer::snapshot),
                    stop_reason: self.stop_reason,
                    resources_reclaimed: self.reclaimed,
                    stdout: self
                        .stdout
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .head
                        .clone(),
                    stderr: self
                        .stderr
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .head
                        .clone(),
                });
            }
            thread::sleep(Duration::from_millis(5).min(budget.saturating_sub(start.elapsed())));
        }
    }
}

#[cfg(test)]
mod unrestricted_tests {
    use super::*;
    use crate::request::{Environment, FileSystemPolicy, NetworkMode};

    fn request(kind: &str, target: &Path) -> ExecutionRequest {
        ExecutionRequest {
            argv: vec![
                std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                "--exact".into(),
                "execution::unrestricted_tests::native_child".into(),
                "--nocapture".into(),
                "--skip".into(),
                "space \"quote\" slash\\ emoji😀".into(),
            ],
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            environment: Environment::Explicit(vec![
                format!("CLEW_FULL_CHILD={kind}"),
                format!("CLEW_FULL_TARGET={}", target.display()),
                "CLEW_FULL_EXPECT_ARG=space \"quote\" slash\\ emoji😀".into(),
            ]),
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Allow,
        }
    }

    #[test]
    fn native_child() {
        let Ok(kind) = std::env::var("CLEW_FULL_CHILD") else {
            return;
        };
        if let Ok(expected) = std::env::var("CLEW_FULL_EXPECT_ARG") {
            assert_eq!(std::env::args().last().unwrap(), expected);
        }
        if kind == "write" {
            std::fs::write(
                std::env::var_os("CLEW_FULL_TARGET").unwrap(),
                b"unrestricted",
            )
            .unwrap();
            println!("full-access-output");
            assert!(std::env::var_os("USERPROFILE").is_none());
            std::process::exit(7);
        }
        if kind == "descendant" {
            let child = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "execution::unrestricted_tests::native_child",
                    "--nocapture",
                ])
                .env_clear()
                .env("CLEW_FULL_CHILD", "sleep")
                .spawn()
                .unwrap();
            println!("full-access-descendant={}", child.id());
            // Ownership is deliberately left to the execution Job, not Child.
            drop(child);
        }
        println!("full-access-running");
        loop {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn unrestricted_native_write_output_and_exit_are_observed_without_helper() {
        let target = std::env::temp_dir().join(format!(
            "cba-full-{}-{}.txt",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let mut execution =
            Execution::start_unrestricted(&request("write", &target), 2048).unwrap();
        let snapshot = execution.observe(Duration::from_secs(5)).unwrap();
        assert!(snapshot.resources_reclaimed);
        assert_eq!(snapshot.fact, ExecutionFact::RootExited(7));
        assert!(String::from_utf8_lossy(&snapshot.stdout.bytes).contains("full-access-output"));
        assert_eq!(std::fs::read(&target).unwrap(), b"unrestricted");
        std::fs::remove_file(target).unwrap();
    }

    #[test]
    fn unrestricted_timeout_retains_job_ownership_until_reclaimed() {
        let mut execution =
            Execution::start_unrestricted(&request("sleep", Path::new("unused")), 2048).unwrap();
        assert!(
            !execution
                .observe(Duration::from_millis(30))
                .unwrap()
                .resources_reclaimed
        );
        execution.timeout().unwrap();
        let snapshot = execution.observe(Duration::from_secs(5)).unwrap();
        assert!(snapshot.resources_reclaimed);
        assert_eq!(snapshot.stop_reason, Some(StopReason::TimedOut));
    }

    #[test]
    fn unrestricted_cancel_reclaims_descendant_in_same_job() {
        use std::os::windows::io::FromRawHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE};
        let mut execution =
            Execution::start_unrestricted(&request("descendant", Path::new("unused")), 2048)
                .unwrap();
        let started = Instant::now();
        let pid = loop {
            let snapshot = execution.observe(Duration::from_millis(20)).unwrap();
            let output = String::from_utf8_lossy(&snapshot.stdout.bytes);
            if let Some(pid) = output.lines().find_map(|line| {
                line.strip_prefix("full-access-descendant=")
                    .and_then(|pid| pid.parse::<u32>().ok())
            }) {
                break pid;
            }
            assert!(started.elapsed() < Duration::from_secs(5));
        };
        let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
        assert!(!raw.is_null());
        let descendant = unsafe { OwnedHandle::from_raw_handle(raw) };
        execution.cancel().unwrap();
        let snapshot = execution.observe(Duration::from_secs(5)).unwrap();
        assert!(snapshot.resources_reclaimed);
        assert_eq!(snapshot.stop_reason, Some(StopReason::Cancelled));
        assert_eq!(
            unsafe { WaitForSingleObject(descendant.as_raw_handle(), 0) },
            WAIT_OBJECT_0
        );
    }

    #[test]
    fn unrestricted_rejects_resource_restrictions_instead_of_ignoring_them() {
        let mut request = request("write", Path::new("unused"));
        request.network = NetworkMode::Deny;
        assert!(matches!(
            Execution::start_unrestricted(&request, 2048),
            Err(StartError::InvalidRequest)
        ));
        request.network = NetworkMode::Allow;
        request.filesystem.denied.push(request.cwd.clone());
        assert!(matches!(
            Execution::start_unrestricted(&request, 2048),
            Err(StartError::InvalidRequest)
        ));
    }
}

#[cfg(test)]
mod output_tests {
    use super::*;

    #[test]
    fn incremental_capture_consumes_new_bytes_without_changing_legacy_head() {
        let mut capture = OutputCapture::default();
        capture.append(b"first", 4);
        let first = capture.take_output(usize::MAX);
        assert_eq!(first.bytes, b"first");
        assert_eq!((first.start_offset, first.end_offset), (0, 5));
        assert!(first.dropped.is_none());
        assert!(!first.read_failed);
        capture.append(b"second", 4);
        let second = capture.take_output(usize::MAX);
        assert_eq!(second.bytes, b"second");
        assert_eq!((second.start_offset, second.end_offset), (5, 11));
        assert!(second.dropped.is_none());
        let empty = capture.take_output(usize::MAX);
        assert!(empty.bytes.is_empty());
        assert_eq!((empty.start_offset, empty.end_offset), (11, 11));
        assert!(empty.dropped.is_none());
        assert_eq!(capture.head.bytes, b"firs");
        assert!(capture.head.truncated);
    }

    #[test]
    fn bounded_capture_reports_exact_lost_interval_and_can_continue_after_consumption() {
        let mut capture = OutputCapture::default();
        capture.append(b"old", 2);
        capture.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES + 7], 2);
        assert_eq!(capture.pending.len(), INCREMENTAL_OUTPUT_BYTES);
        let chunk = capture.take_output(usize::MAX);
        assert_eq!(chunk.bytes, vec![b'x'; INCREMENTAL_OUTPUT_BYTES]);
        assert_eq!(chunk.start_offset, 10);
        assert_eq!(chunk.end_offset, INCREMENTAL_OUTPUT_BYTES as u64 + 10);
        assert_eq!(
            chunk.dropped,
            Some(OutputGap {
                start_offset: 0,
                end_offset: 10
            })
        );
        assert!(capture.pending.is_empty());
        capture.append(b"tail", 2);
        let tail = capture.take_output(usize::MAX);
        assert_eq!(tail.bytes, b"tail");
        assert_eq!(tail.start_offset, chunk.end_offset);
        assert_eq!(tail.end_offset, chunk.end_offset + 4);
        assert!(tail.dropped.is_none());
    }

    #[test]
    fn overflow_after_a_read_reports_only_new_loss_and_preserves_raw_byte_boundaries() {
        let mut capture = OutputCapture::default();
        capture.append(b"seen", 16);
        capture.take_output(usize::MAX);
        capture.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES - 1], 16);
        capture.append("中".as_bytes(), 16);
        let chunk = capture.take_output(usize::MAX);
        assert_eq!(chunk.start_offset, 6);
        assert_eq!(chunk.end_offset, INCREMENTAL_OUTPUT_BYTES as u64 + 6);
        assert_eq!(
            chunk.dropped,
            Some(OutputGap {
                start_offset: 4,
                end_offset: 6
            })
        );
        assert!(chunk.bytes.ends_with("中".as_bytes()));
        capture.append(&[0xe4], 16);
        capture.head.read_failed = true;
        let chunk = capture.take_output(usize::MAX);
        assert_eq!(chunk.bytes, [0xe4]);
        assert!(chunk.read_failed);
    }

    #[test]
    fn limited_reads_retain_unread_tail_and_report_new_overflow_from_last_delivery() {
        let mut capture = OutputCapture::default();
        capture.append(b"abcdef", 2);
        let first = capture.take_output(2);
        assert_eq!(first.bytes, b"ab");
        assert_eq!(
            (
                first.start_offset,
                first.end_offset,
                first.available_end_offset
            ),
            (0, 2, 6)
        );
        let second = capture.take_output(2);
        assert_eq!(second.bytes, b"cd");
        assert_eq!(
            (
                second.start_offset,
                second.end_offset,
                second.available_end_offset
            ),
            (2, 4, 6)
        );
        assert!(second.dropped.is_none());
        capture.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES], 2);
        let third = capture.take_output(2);
        assert_eq!(third.bytes, b"xx");
        assert_eq!(
            third.dropped,
            Some(OutputGap {
                start_offset: 4,
                end_offset: 6
            })
        );
        assert_eq!((third.start_offset, third.end_offset), (6, 8));
        assert_eq!(
            third.available_end_offset,
            INCREMENTAL_OUTPUT_BYTES as u64 + 6
        );
        let fourth = capture.take_output(2);
        assert_eq!((fourth.start_offset, fourth.end_offset), (8, 10));
        assert!(fourth.dropped.is_none());
        assert_eq!(capture.pending.len(), INCREMENTAL_OUTPUT_BYTES - 4);
    }

    #[test]
    fn pipe_drain_preserves_legacy_head_and_incremental_output_after_read_failure() {
        struct BrokenReader(bool);
        impl Read for BrokenReader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(io::Error::other("injected pipe failure"));
                }
                buffer[..6].copy_from_slice(b"abcdef");
                Ok(6)
            }
        }
        let output = Arc::new(Mutex::new(OutputCapture::default()));
        drain(BrokenReader(false), 2, output.clone());
        let mut capture = output.lock().unwrap();
        assert_eq!(capture.head.bytes, b"ab");
        assert!(capture.head.truncated);
        assert!(capture.head.read_failed);
        let first = capture.take_output(3);
        assert_eq!(first.bytes, b"abc");
        assert!(first.read_failed);
        let last = capture.take_output(3);
        assert_eq!(last.bytes, b"def");
        assert_eq!(last.end_offset, last.available_end_offset);
        assert!(last.read_failed);
        assert!(capture.take_output(3).bytes.is_empty());
    }
}
