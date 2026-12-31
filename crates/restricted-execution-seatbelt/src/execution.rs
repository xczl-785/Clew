//! Host-owned Mac execution with an explicit restricted or Full Access launch.
//!
//! Output capture is reused from Clew's locally authored Windows owner.
//! Mac process ownership delegates to the limited Codex-derived process module.

use crate::{policy, protocol::ExecutionFact, request::ExecutionRequest};
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[path = "process.rs"]
mod process;

pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;
const INCREMENTAL_OUTPUT_BYTES: usize = 64 * 1024;

/// Launch failure facts, independent of OS error text or transport details.
/// Only Unconfirmed permits a helper to have been created; callers must retain
/// their execution-domain quarantine in that case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StartError {
    InvalidRequest,
    HelperUnavailable,
    NotStarted,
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
    /// True only after the directly owned child is reaped, the original process
    /// group no longer exists, and the two output readers ended. Detached descendants
    /// are outside this named reclamation scope; this is not a whole-tree claim.
    pub resources_reclaimed: bool,
    pub stdout: CapturedOutput,
    pub stderr: CapturedOutput,
}

impl std::fmt::Display for StartError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidRequest => "invalid or unsupported execution request",
            Self::HelperUnavailable => "fixed Seatbelt launcher unavailable",
            Self::NotStarted => "execution process was not started",
            Self::Unconfirmed => "execution cleanup is unconfirmed",
        })
    }
}
impl std::error::Error for StartError {}

pub struct Execution {
    process: process::Process,
    fact: ExecutionFact,
    stdout: Arc<Mutex<OutputCapture>>,
    stderr: Arc<Mutex<OutputCapture>>,
    workers: Vec<JoinHandle<()>>,
    abandon_readers: Arc<AtomicBool>,
    stop_reason: Option<StopReason>,
    stopping_since: Option<Instant>,
    reclaimed: bool,
}

impl Execution {
    /// Explicit Full Access, with the same process-group and output ownership.
    /// Resource restrictions are rejected rather than silently discarded.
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
        if request.network != NetworkMode::Allow
            || !request.filesystem.readwrite.is_empty()
            || !request.filesystem.readonly.is_empty()
            || !request.filesystem.denied.is_empty()
            || serde_json::to_vec(request)
                .map_err(|_| StartError::InvalidRequest)?
                .len()
                > MAX_REQUEST_BYTES
        {
            return Err(StartError::InvalidRequest);
        }
        let Environment::Explicit(environment) = &request.environment else {
            return Err(StartError::InvalidRequest);
        };
        Self::start_prepared(
            policy::PreparedCommand {
                argv: request.argv.clone(),
                cwd: request.cwd.clone(),
                environment: environment.clone(),
            },
            output_limit,
            stdout_log,
            stderr_log,
        )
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
        let prepared = prepare_restricted(helper, request)?;
        Self::start_prepared(prepared, output_limit, stdout_log, stderr_log)
    }

    fn start_prepared(
        prepared: policy::PreparedCommand,
        output_limit: usize,
        stdout_log: Option<std::fs::File>,
        stderr_log: Option<std::fs::File>,
    ) -> Result<Self, StartError> {
        let (process, stdout_pipe, stderr_pipe) =
            process::Process::spawn(&prepared.argv, &prepared.cwd, &prepared.environment)
                .map_err(|_| StartError::NotStarted)?;
        let stdout = Arc::new(Mutex::new(OutputCapture {
            log: stdout_log,
            ..Default::default()
        }));
        let stderr = Arc::new(Mutex::new(OutputCapture {
            log: stderr_log,
            ..Default::default()
        }));
        let abandon_readers = Arc::new(AtomicBool::new(false));
        let mut execution = Self {
            process,
            fact: ExecutionFact::Unknown {
                started_observed: true,
            },
            stdout: stdout.clone(),
            stderr: stderr.clone(),
            workers: Vec::new(),
            abandon_readers: abandon_readers.clone(),
            stop_reason: None,
            stopping_since: None,
            reclaimed: false,
        };
        for (name, pipe, output) in [
            ("seatbelt-stdout", stdout_pipe, stdout),
            ("seatbelt-stderr", stderr_pipe, stderr),
        ] {
            let stop = abandon_readers.clone();
            match thread::Builder::new()
                .name(name.into())
                .spawn(move || drain(pipe, output_limit, output, stop))
            {
                Ok(worker) => execution.workers.push(worker),
                // Drop retains kill-and-reap ownership if a reader cannot be created.
                Err(_) => return Err(StartError::Unconfirmed),
            }
        }
        Ok(execution)
    }

    pub fn cancel(&mut self) -> io::Result<()> {
        self.stop(StopReason::Cancelled)
    }
    pub fn timeout(&mut self) -> io::Result<()> {
        self.stop(StopReason::TimedOut)
    }

    pub fn take_output(&mut self, maximum_bytes: usize) -> IncrementalOutput {
        IncrementalOutput {
            stdout: self.stdout.lock().unwrap().take_output(maximum_bytes),
            stderr: self.stderr.lock().unwrap().take_output(maximum_bytes),
        }
    }

    fn stop(&mut self, reason: StopReason) -> io::Result<()> {
        if self.reclaimed {
            return Ok(());
        }
        if self.stop_reason.is_none() {
            self.stop_reason = Some(reason);
        }
        let since = *self.stopping_since.get_or_insert_with(Instant::now);
        self.process
            .signal(if since.elapsed() >= Duration::from_millis(100) {
                libc::SIGKILL
            } else {
                libc::SIGTERM
            })
    }

    /// Bounded observation retains process ownership. Reclamation is scoped to
    /// the original process group, directly reaped child and both owned readers.
    /// Detached descendants and automatic cleanup after host hard death are not
    /// promised by this Codex-derived Mac process model.
    pub fn observe(&mut self, budget: Duration) -> io::Result<Snapshot> {
        let started = Instant::now();
        loop {
            match self.process.try_wait() {
                Ok(Some(code)) => {
                    self.fact = ExecutionFact::RootExited(code);
                    if self.stop_reason.is_none() {
                        self.stop_reason = Some(StopReason::Completed);
                        self.stopping_since = Some(Instant::now());
                    }
                    // First retire an already-empty terminal group. Darwin may
                    // reject killpg against a group containing only its zombie
                    // leader; no signal is required in that state. Live members
                    // still require cleanup, and any real signal denial remains
                    // an error rather than a per-PID fallback.
                    if !self.process.reap_if_group_complete()? {
                        self.process.signal(libc::SIGKILL)?;
                    }
                }
                Ok(None) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            }
            if self
                .stopping_since
                .is_some_and(|at| at.elapsed() >= Duration::from_millis(100))
            {
                self.process.signal(libc::SIGKILL)?;
            }
            if matches!(self.fact, ExecutionFact::RootExited(_))
                && self.process.reap_if_group_complete()?
                && self.workers.iter().all(JoinHandle::is_finished)
            {
                for worker in self.workers.drain(..) {
                    if worker.join().is_err() {
                        self.stdout.lock().unwrap().head.read_failed = true;
                        self.stderr.lock().unwrap().head.read_failed = true;
                    }
                }
                self.reclaimed = true;
            }
            if self.reclaimed || started.elapsed() >= budget {
                return Ok(Snapshot {
                    fact: self.fact,
                    stop_reason: self.stop_reason,
                    resources_reclaimed: self.reclaimed,
                    stdout: self.stdout.lock().unwrap().head.clone(),
                    stderr: self.stderr.lock().unwrap().head.clone(),
                });
            }
            thread::sleep(Duration::from_millis(5).min(budget.saturating_sub(started.elapsed())));
        }
    }
}

impl Drop for Execution {
    fn drop(&mut self) {
        if !self.reclaimed {
            let _ = self.process.signal(libc::SIGKILL);
        }
        // Unlike a blocking read, these readers can relinquish their own FDs if
        // an out-of-scope detached descendant kept a writer alive.
        self.abandon_readers.store(true, Ordering::Release);
    }
}

fn prepare_restricted(
    helper: &Path,
    request: &ExecutionRequest,
) -> Result<policy::PreparedCommand, StartError> {
    if helper != Path::new(policy::SANDBOX_EXECUTABLE) || !helper.is_file() {
        return Err(StartError::HelperUnavailable);
    }
    let encoded = serde_json::to_vec(request).map_err(|_| StartError::InvalidRequest)?;
    if encoded.len() > MAX_REQUEST_BYTES {
        return Err(StartError::InvalidRequest);
    }
    policy::prepare(request).map_err(|_| StartError::InvalidRequest)
}

/// Direct pipes for a host-owned protocol. No PTY, shell, unrestricted
/// fallback, capture buffer, or separately spawned process owner.
pub struct StdioExecution(process::Process);

pub struct ProtocolPipes {
    pub stdin: std::fs::File,
    pub stdout: std::fs::File,
    pub stderr: std::fs::File,
}

impl StdioExecution {
    pub fn start_restricted(
        request: &ExecutionRequest,
    ) -> Result<(Self, ProtocolPipes), StartError> {
        let prepared = prepare_restricted(Path::new(policy::SANDBOX_EXECUTABLE), request)?;
        let (process, stdin, stdout, stderr) = process::Process::spawn_with_stdin(
            &prepared.argv,
            &prepared.cwd,
            &prepared.environment,
        )
        .map_err(|_| StartError::NotStarted)?;
        Ok((
            Self(process),
            ProtocolPipes {
                stdin,
                stdout,
                stderr,
            },
        ))
    }

    pub fn signal_stop(&mut self, force: bool) -> io::Result<()> {
        self.0
            .signal(if force { libc::SIGKILL } else { libc::SIGTERM })
    }

    /// False means the original group is still within this owner's scope. An
    /// exited leader is pinned until the group is proven empty and waitpid
    /// reaps it. No detached descendants or host hard death guarantee.
    pub fn try_reclaim(&mut self) -> io::Result<bool> {
        if self.0.try_wait()?.is_none() {
            return Ok(false);
        }
        if self.0.reap_if_group_complete()? {
            return Ok(true);
        }
        self.signal_stop(true)?;
        Ok(false)
    }
}

struct FlushLog(Arc<Mutex<OutputCapture>>);
impl Drop for FlushLog {
    fn drop(&mut self) {
        let mut out = self.0.lock().unwrap();
        if let Some(log) = out.log.take() {
            if log.sync_all().is_err() {
                out.head.read_failed = true;
            }
        }
    }
}

fn drain(
    mut reader: std::fs::File,
    limit: usize,
    output: Arc<Mutex<OutputCapture>>,
    stop: Arc<AtomicBool>,
) {
    let _flush = FlushLog(output.clone());
    let mut buffer = [0; 8192];
    while !stop.load(Ordering::Acquire) {
        match reader.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => output.lock().unwrap().append(&buffer[..count], limit),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(2))
            }
            Err(_) => {
                output.lock().unwrap().head.read_failed = true;
                return;
            }
        }
    }
}

#[cfg(test)]
mod unrestricted_tests {
    use super::*;
    use crate::request::{Environment, FileSystemPolicy, NetworkMode};

    fn request(command: &str) -> ExecutionRequest {
        ExecutionRequest {
            argv: vec!["/bin/sh".into(), "-c".into(), command.into()],
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            environment: Environment::Explicit(vec!["CLEW_FULL_ENV=isolated".into()]),
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Allow,
        }
    }

    #[test]
    fn unrestricted_output_and_exit_without_seatbelt() {
        let mut execution =
            Execution::start_unrestricted(&request("printf '%s' \"$CLEW_FULL_ENV\"; exit 7"), 2048)
                .unwrap();
        let snapshot = execution.observe(Duration::from_secs(5)).unwrap();
        assert!(snapshot.resources_reclaimed);
        assert_eq!(snapshot.fact, ExecutionFact::RootExited(7));
        assert_eq!(snapshot.stdout.bytes, b"isolated");
    }

    #[test]
    fn unrestricted_timeout_still_reclaims_original_process_group() {
        let mut execution = Execution::start_unrestricted(&request("/bin/sleep 10"), 2048).unwrap();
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
    fn unrestricted_rejects_remaining_restrictions() {
        let mut request = request("exit 0");
        request.network = NetworkMode::Deny;
        assert!(matches!(
            Execution::start_unrestricted(&request, 2048),
            Err(StartError::InvalidRequest)
        ));
        request.network = NetworkMode::Allow;
        request.filesystem.readonly.push(request.cwd.clone());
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
    fn capture_retains_head_and_bounds_incremental_output_with_exact_gap() {
        let mut output = OutputCapture::default();
        output.append(b"old", 2);
        output.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES + 7], 2);
        let first = output.take_output(3);
        assert_eq!(output.head.bytes, b"ol");
        assert!(output.head.truncated);
        assert_eq!(first.bytes, b"xxx");
        assert_eq!(first.start_offset, 10);
        assert_eq!(first.end_offset, 13);
        assert_eq!(
            first.available_end_offset,
            INCREMENTAL_OUTPUT_BYTES as u64 + 10
        );
        assert_eq!(
            first.dropped,
            Some(OutputGap {
                start_offset: 0,
                end_offset: 10
            })
        );
        let next = output.take_output(3);
        assert_eq!(next.start_offset, first.end_offset);
        assert_eq!(next.dropped, None);
    }
}
