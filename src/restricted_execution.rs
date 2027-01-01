//! Host-approved platform execution through the existing managed Worker boundary.
//! This adapter does not register a model tool or derive authorization from text.

use crate::{ManagedToolJob, ToolResult, ToolResultPublisher, TurnCancellation};
use backend::execution::{Execution, Snapshot, StartError, StopReason};
use backend::protocol::{ExecutionFact, Rejection};
pub use backend::request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode};
#[cfg(windows)]
use restricted_execution_mxc as backend;
#[cfg(target_os = "macos")]
use restricted_execution_seatbelt as backend;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

// Even JSON escaping both streams remains below the existing 32 KiB tool bound.
pub(crate) const STREAM_BYTES: usize = 16 * 1024;
const JSON_STREAM_BUDGET: usize = 7 * 1024;
const OBSERVATION_STOP_AFTER: usize = 3;
const OBSERVATION_RETRY_LIMIT: usize = 6;
const POLL: Duration = Duration::from_millis(25);

mod command_sessions;
pub(crate) use command_sessions::{CommandOutputStream, CommandSessions};

#[derive(Clone, Copy)]
pub struct ExecutionOptions {
    pub execution_timeout: Duration,
    pub cleanup_grace: Duration,
}

impl Default for ExecutionOptions {
    fn default() -> Self {
        Self {
            execution_timeout: Duration::from_secs(120),
            cleanup_grace: Duration::from_secs(2),
        }
    }
}

#[derive(Clone)]
pub struct ExecutionAdapter {
    helper: PathBuf,
    unrestricted: bool,
    output_files: Option<(PathBuf, PathBuf)>,
}

impl ExecutionAdapter {
    pub fn installed() -> io::Result<Self> {
        #[cfg(target_os = "macos")]
        return Self::from_helper(PathBuf::from("/usr/bin/sandbox-exec"));
        #[cfg(windows)]
        {
            let executable = std::env::current_exe()?;
            let directory = executable
                .parent()
                .ok_or_else(|| io::Error::other("application directory unavailable"))?;
            Self::from_helper(directory.join("mxc/0.1.0/mxc-helper.exe"))
        }
    }

    /// Explicit host-owned helper path, including isolated integration fixtures.
    /// Never searches PATH or the working directory for a replacement helper.
    pub fn from_helper(helper: PathBuf) -> io::Result<Self> {
        if !helper.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "helper path must be absolute",
            ));
        }
        Ok(Self {
            helper,
            unrestricted: false,
            output_files: None,
        })
    }

    /// Explicit host-approved Full Access. This does not depend on an installed
    /// sandbox helper and is never selected as an error fallback.
    pub fn unrestricted() -> Self {
        Self {
            helper: PathBuf::new(),
            unrestricted: true,
            output_files: None,
        }
    }

    pub fn with_unrestricted(mut self) -> Self {
        self.unrestricted = true;
        self
    }

    pub(crate) fn with_output_files(mut self, files: Option<(PathBuf, PathBuf)>) -> Self {
        self.output_files = files;
        self
    }

    fn start(&self, request: &ExecutionRequest) -> Result<Execution, StartError> {
        let (stdout, stderr) = match &self.output_files {
            Some((out, err)) => (
                Some(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(out)
                        .map_err(|_| StartError::NotStarted)?,
                ),
                Some(
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(err)
                        .map_err(|_| StartError::NotStarted)?,
                ),
            ),
            None => (None, None),
        };
        if self.unrestricted {
            Execution::start_unrestricted_logged(request, STREAM_BYTES, stdout, stderr)
        } else {
            Execution::start_logged(&self.helper, request, STREAM_BYTES, stdout, stderr)
        }
    }

    #[cfg(windows)]
    pub(crate) fn start_stdio(
        request: &ExecutionRequest,
    ) -> Result<
        (
            backend::execution::StdioExecution,
            backend::execution::ProtocolPipes,
        ),
        StartError,
    > {
        let adapter = Self::installed().map_err(|_| StartError::HelperUnavailable)?;
        backend::execution::StdioExecution::start_restricted(&adapter.helper, request)
    }

    /// The caller owns the authorization decision and immutable request snapshot.
    /// Only a supervised Worker may invoke this job; ordinary ToolRegistry does
    /// not expose it to the model.
    pub fn job(&self, request: ExecutionRequest, options: ExecutionOptions) -> ManagedToolJob {
        let adapter = self.clone();
        Box::new(move |cancellation, mut publisher| {
            if cancellation.is_cancelled() {
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            }
            if options.execution_timeout.is_zero() {
                publisher.complete(failure("RestrictedExecutionInvalidRequest", true));
                return;
            }
            let started = Instant::now();
            match adapter.start(&request) {
                Ok(mut execution) => run_owned(
                    &mut execution,
                    &cancellation,
                    &mut publisher,
                    options,
                    started,
                ),
                Err(error) => publish_start_error(error, &mut publisher),
            }
        })
    }
}

/// Compatibility name for existing Windows consumers.
#[cfg(windows)]
pub type MxcExecutionAdapter = ExecutionAdapter;

#[cfg(windows)]
const RECLAMATION_SCOPE: &str = "job_tree";
#[cfg(target_os = "macos")]
const RECLAMATION_SCOPE: &str = "process_group";

trait OwnedProcess {
    fn observe(&mut self, budget: Duration) -> io::Result<Snapshot>;
    fn stop(&mut self, timed_out: bool) -> io::Result<()>;
}

impl OwnedProcess for Execution {
    fn observe(&mut self, budget: Duration) -> io::Result<Snapshot> {
        Execution::observe(self, budget)
    }
    fn stop(&mut self, timed_out: bool) -> io::Result<()> {
        if timed_out {
            self.timeout()
        } else {
            self.cancel()
        }
    }
}

fn publish_start_error(error: StartError, publisher: &mut ToolResultPublisher) {
    let code = match error {
        StartError::InvalidRequest => "RestrictedExecutionInvalidRequest",
        StartError::HelperUnavailable => "RestrictedExecutionHelperUnavailable",
        StartError::NotStarted => "RestrictedExecutionStartFailed",
        StartError::Unconfirmed => {
            publish_start_unconfirmed(publisher);
            return;
        }
    };
    publisher.complete(failure(code, true));
}

fn publish_start_unconfirmed(publisher: &mut ToolResultPublisher) {
    publisher.publish(failure("RestrictedExecutionStartFailedUnconfirmed", false));
    publisher.quarantine();
}

fn failure(code: &str, reclaimed: bool) -> ToolResult {
    let message = match code {
        "RestrictedExecutionSkipped" => "Execution was cancelled before launch.",
        "RestrictedExecutionInvalidRequest" => {
            "The execution request is invalid; execution was not started."
        }
        "RestrictedExecutionHelperUnavailable" => {
            "The restricted execution helper is unavailable; execution was not started."
        }
        "RestrictedExecutionStartFailed" => "The execution process could not be started.",
        "RestrictedExecutionStartFailedUnconfirmed" => {
            "Launch failed and process cleanup is unconfirmed; execution capacity remains quarantined."
        }
        "RestrictedExecutionObservationUnconfirmed" => {
            "The execution state could not be observed; the command result and resource reclamation are unconfirmed."
        }
        _ => "Restricted execution failed; inspect the error code and resource reclamation status.",
    };
    ToolResult::failure(
        serde_json::json!({
            "error": { "code": code, "message": message }, "resources_reclaimed": reclaimed, "reclamation_scope": RECLAMATION_SCOPE
        })
        .to_string(),
    )
}

// Explain backend facts at the host boundary. Output text and exit codes are
// evidence for the caller, not a reliable classifier of sandbox enforcement.
fn outcome_diagnostic(snapshot: &Snapshot) -> String {
    if snapshot.fact == ExecutionFact::RootExited(0)
        && snapshot.stop_reason == Some(StopReason::Completed)
        && snapshot.resources_reclaimed
        && !snapshot.stdout.read_failed
        && !snapshot.stderr.read_failed
        && !snapshot.stdout.truncated
        && !snapshot.stderr.truncated
    {
        return "Exited successfully (0); resources reclaimed.".into();
    }
    let mut message = match snapshot.fact {
        ExecutionFact::RootExited(code) => {
            format!("The root process exited with exit code {code}.")
        }
        ExecutionFact::NotStarted(Rejection::InvalidRequest) => {
            "Execution was not started: the request is invalid.".to_owned()
        }
        ExecutionFact::NotStarted(Rejection::BackendUnavailable) => {
            "Execution was not started: the restricted execution backend is unavailable.".to_owned()
        }
        ExecutionFact::NotStarted(Rejection::UnsupportedPolicy) => {
            "Execution was not started: the backend cannot enforce the requested policy.".to_owned()
        }
        ExecutionFact::LaunchFailedUnconfirmed => {
            "Launch failed; whether a process started is unconfirmed.".to_owned()
        }
        ExecutionFact::Unknown {
            started_observed: true,
        } => "Process startup was observed, but its exit result is unknown.".to_owned(),
        ExecutionFact::Unknown {
            started_observed: false,
        } => "Process startup was not observed; its execution result is unknown.".to_owned(),
    };
    message.push_str(match snapshot.stop_reason {
        Some(StopReason::Cancelled) => " Cancellation was requested.",
        Some(StopReason::TimedOut) => " The execution time limit was reached.",
        Some(StopReason::Completed) => " The backend reported completion.",
        Some(StopReason::HelperLost) => " The helper connection was lost.",
        None => " No stop reason has been reported.",
    });
    message.push_str(if snapshot.resources_reclaimed {
        " Resources in the reported reclamation_scope have been reclaimed."
    } else {
        " Resource reclamation is unconfirmed."
    });
    if snapshot.stdout.read_failed || snapshot.stderr.read_failed {
        message.push_str(" Capturing command output failed; output may be incomplete.");
    }
    if snapshot.stdout.truncated || snapshot.stderr.truncated {
        message.push_str(" Captured output was truncated.");
    }
    if !matches!(snapshot.fact, ExecutionFact::NotStarted(_)) {
        message.push_str(" No structured launch rejection was reported; this does not establish whether sandbox restrictions blocked an operation.");
    }
    message
}

fn output_text(bytes: &[u8], truncated: bool) -> std::borrow::Cow<'_, str> {
    let mut end = bytes.len();
    if truncated {
        let mut offset = 0;
        while let Err(error) = std::str::from_utf8(&bytes[offset..]) {
            offset += error.valid_up_to();
            match error.error_len() {
                // Retain actual invalid bytes for lossy conversion; only an
                // incomplete trailing character may come from the byte cap.
                Some(length) => offset += length,
                None => {
                    end = offset;
                    break;
                }
            }
        }
    }
    String::from_utf8_lossy(&bytes[..end])
}

fn execution_fact_fields(fact: ExecutionFact) -> (&'static str, Option<i32>, bool) {
    match fact {
        ExecutionFact::RootExited(code) => ("root_exited", Some(code), true),
        ExecutionFact::NotStarted(_) => ("not_started", None, false),
        ExecutionFact::LaunchFailedUnconfirmed => ("launch_failed_unconfirmed", None, false),
        ExecutionFact::Unknown { started_observed } => ("unknown", None, started_observed),
    }
}

// Bound escaped JSON text, not raw byte count (control characters expand sixfold).
fn bounded_output(bytes: &[u8], truncated: bool) -> (std::borrow::Cow<'_, str>, usize) {
    let mut low = 0;
    let mut high = bytes.len();
    while low < high {
        let count = low + (high - low).div_ceil(2);
        let text = output_text(&bytes[..count], truncated || count < bytes.len());
        let length = serde_json::to_string(&text).map_or(usize::MAX, |s| s.len());
        if length <= JSON_STREAM_BUDGET {
            low = count;
        } else {
            high = count - 1;
        }
    }
    let truncated = truncated || low < bytes.len();
    let consumed = if truncated {
        complete_output_prefix(&bytes[..low])
    } else {
        low
    };
    (output_text(&bytes[..low], truncated), consumed)
}

fn complete_output_prefix(bytes: &[u8]) -> usize {
    let mut offset = 0;
    while let Err(error) = std::str::from_utf8(&bytes[offset..]) {
        offset += error.valid_up_to();
        match error.error_len() {
            Some(length) => offset += length,
            None => return offset,
        }
    }
    bytes.len()
}

fn outcome_success(snapshot: &Snapshot) -> bool {
    snapshot.fact == ExecutionFact::RootExited(0)
        && snapshot.stop_reason == Some(StopReason::Completed)
        && snapshot.resources_reclaimed
        && !snapshot.stdout.read_failed
        && !snapshot.stderr.read_failed
}

fn outcome_value(snapshot: &Snapshot) -> serde_json::Value {
    let (fact, exit_code, started_observed) = execution_fact_fields(snapshot.fact);
    let rejection = match snapshot.fact {
        ExecutionFact::NotStarted(Rejection::InvalidRequest) => Some("invalid_request"),
        ExecutionFact::NotStarted(Rejection::BackendUnavailable) => Some("backend_unavailable"),
        ExecutionFact::NotStarted(Rejection::UnsupportedPolicy) => Some("unsupported_policy"),
        _ => None,
    };
    let reason = match snapshot.stop_reason {
        Some(StopReason::Cancelled) => "cancelled",
        Some(StopReason::TimedOut) => "timed_out",
        Some(StopReason::Completed) => "completed",
        Some(StopReason::HelperLost) => "helper_lost",
        None => "none",
    };
    let (stdout, out_count) = bounded_output(&snapshot.stdout.bytes, snapshot.stdout.truncated);
    let (stderr, err_count) = bounded_output(&snapshot.stderr.bytes, snapshot.stderr.truncated);
    serde_json::json!({
        "diagnostic": outcome_diagnostic(snapshot),
        "fact": fact, "rejection": rejection, "exit_code": exit_code, "started_observed": started_observed,
        "stop_reason": reason, "resources_reclaimed": snapshot.resources_reclaimed,
        "reclamation_scope": RECLAMATION_SCOPE,
        "stdout": stdout,
        "stderr": stderr,
        "stdout_truncated": snapshot.stdout.truncated || out_count < snapshot.stdout.bytes.len(),
        "stderr_truncated": snapshot.stderr.truncated || err_count < snapshot.stderr.bytes.len(),
        "stdout_read_failed": snapshot.stdout.read_failed,
        "stderr_read_failed": snapshot.stderr.read_failed,
    })
}

fn outcome(snapshot: &Snapshot) -> ToolResult {
    let content = outcome_value(snapshot).to_string();
    if outcome_success(snapshot) {
        ToolResult::success(content)
    } else {
        ToolResult::failure(content)
    }
}

fn run_owned(
    process: &mut impl OwnedProcess,
    cancellation: &TurnCancellation,
    publisher: &mut ToolResultPublisher,
    options: ExecutionOptions,
    started: Instant,
) {
    let mut stopping: Option<(Instant, bool)> = None;
    let mut stop_delivered = false;
    let mut reported = false;
    let mut observation_errors = 0;
    loop {
        if stopping.is_none() {
            if cancellation.is_cancelled() {
                stopping = Some((Instant::now(), false));
            } else if started.elapsed() >= options.execution_timeout {
                stopping = Some((Instant::now(), true));
            }
        }
        if let Some((_, timed_out)) = stopping
            && !stop_delivered
        {
            stop_delivered = process.stop(timed_out).is_ok();
        }
        match process.observe(POLL) {
            Ok(snapshot) => {
                observation_errors = 0;
                if snapshot.resources_reclaimed {
                    if !reported {
                        publisher.complete(outcome(&snapshot));
                    }
                    return;
                }
                if stopping.is_none() && snapshot.stop_reason.is_some() {
                    // The backend is already stopping after completion/loss.
                    stopping = Some((Instant::now(), false));
                }
                if !reported
                    && stopping.is_some_and(|(at, _)| at.elapsed() >= options.cleanup_grace)
                {
                    publisher.publish(outcome(&snapshot));
                    reported = true;
                }
            }
            Err(_) => {
                observation_errors += 1;
                if observation_errors >= OBSERVATION_STOP_AFTER {
                    stopping.get_or_insert((Instant::now(), false));
                }
                if observation_errors >= OBSERVATION_RETRY_LIMIT {
                    if !reported {
                        publisher
                            .publish(failure("RestrictedExecutionObservationUnconfirmed", false));
                    }
                    // Keep the execution permit quarantined without retaining a
                    // permanently spinning worker. Backend Drop requests cleanup;
                    // it is not proof of reclamation.
                    publisher.quarantine();
                    return;
                }
                std::thread::sleep(POLL * observation_errors as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::backend::execution::CapturedOutput;
    use super::*;
    use crate::{
        Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse, ProviderCallId,
        SessionIdentity, ToolCallContext, ToolCallIntent, ToolConcurrency, ToolExecutionRuntime,
        ToolExecutor, ToolJob,
    };
    use std::collections::VecDeque;
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    struct ModelFixture(VecDeque<ModelResponse>);
    impl Model for ModelFixture {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(self.0.pop_front().unwrap())
        }
    }
    fn model() -> ModelFixture {
        ModelFixture(VecDeque::from([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("native"),
                "fixture",
                "{}",
            )),
            ModelResponse::final_text("done"),
        ]))
    }
    struct Executor(Option<ManagedToolJob>);
    impl ToolExecutor for Executor {
        fn concurrency(&self, _: &str) -> ToolConcurrency {
            ToolConcurrency::Exclusive
        }
        fn prepare_managed(
            &mut self,
            _: &str,
            _: &str,
            _: Option<&ToolCallContext<'_>>,
        ) -> Option<ManagedToolJob> {
            self.0.take()
        }
        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            panic!("managed path required")
        }
    }
    struct FakeProcess {
        release: Arc<AtomicBool>,
        observed: Arc<AtomicBool>,
        error_once: bool,
        stop: Option<StopReason>,
    }
    impl OwnedProcess for FakeProcess {
        fn stop(&mut self, timed_out: bool) -> io::Result<()> {
            self.stop = Some(if timed_out {
                StopReason::TimedOut
            } else {
                StopReason::Cancelled
            });
            Ok(())
        }
        fn observe(&mut self, budget: Duration) -> io::Result<Snapshot> {
            self.observed.store(true, Ordering::SeqCst);
            if std::mem::take(&mut self.error_once) {
                return Err(io::Error::other("injected query failure"));
            }
            std::thread::sleep(budget);
            Ok(Snapshot {
                fact: ExecutionFact::Unknown {
                    started_observed: true,
                },
                stop_reason: self.stop,
                resources_reclaimed: self.release.load(Ordering::SeqCst),
                stdout: CapturedOutput::default(),
                stderr: CapturedOutput::default(),
            })
        }
    }
    struct ReleaseOnDrop(Arc<AtomicBool>);
    impl Drop for ReleaseOnDrop {
        fn drop(&mut self) {
            self.0.store(true, Ordering::SeqCst);
        }
    }

    #[tokio::test]
    async fn permanent_owned_observation_error_exits_and_quarantines() {
        struct Broken(usize);
        impl OwnedProcess for Broken {
            fn observe(&mut self, _: Duration) -> io::Result<Snapshot> {
                self.0 += 1;
                Err(io::Error::other("fixture query failed"))
            }
            fn stop(&mut self, _: bool) -> io::Result<()> {
                Ok(())
            }
        }
        let returned = Arc::new(AtomicBool::new(false));
        let signal = returned.clone();
        let mut executor = Executor(Some(Box::new(move |cancel, mut publisher| {
            let mut process = Broken(0);
            run_owned(
                &mut process,
                &cancel,
                &mut publisher,
                ExecutionOptions::default(),
                Instant::now(),
            );
            assert_eq!(process.0, OBSERVATION_RETRY_LIMIT);
            signal.store(true, Ordering::Release);
        })));
        let runtime = ToolExecutionRuntime::new(1);
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            runtime
                .start(
                    &mut executor,
                    "owner",
                    "fixture",
                    "{}",
                    ToolConcurrency::Exclusive,
                    TurnCancellation::new(),
                )
                .unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(result.content().contains("ObservationUnconfirmed"));
        let deadline = Instant::now() + Duration::from_secs(2);
        while runtime.snapshot().quarantined == 0 {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(returned.load(Ordering::Acquire));
        assert_eq!(runtime.snapshot().quarantined, 1);
    }

    #[test]
    fn truncated_output_omits_only_incomplete_utf8_suffix() {
        let mut cases = vec![
            ("é中😀".as_bytes().to_vec(), true, "é中😀".to_owned()),
            (vec![b'a', 0xff, b'b', 0xe4, 0xb8], true, "a�b".to_owned()),
            (vec![b'a', 0xff], true, "a�".to_owned()),
            (vec![b'a', 0xe4, 0xb8], false, "a�".to_owned()),
            (Vec::new(), true, String::new()),
        ];
        for character in ["é", "中", "😀"] {
            for retained in 1..character.len() {
                let mut bytes = b"prefix".to_vec();
                bytes.extend_from_slice(&character.as_bytes()[..retained]);
                cases.push((bytes, true, "prefix".to_owned()));
            }
        }
        for (bytes, truncated, expected) in cases {
            let snapshot = Snapshot {
                fact: ExecutionFact::RootExited(0),
                stop_reason: Some(StopReason::Completed),
                resources_reclaimed: true,
                stdout: CapturedOutput {
                    bytes: bytes.clone(),
                    truncated,
                    read_failed: false,
                },
                stderr: CapturedOutput {
                    bytes: bytes.clone(),
                    truncated,
                    read_failed: false,
                },
            };
            let result = outcome(&snapshot);
            let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
            assert_eq!(
                value["stdout"], expected,
                "bytes={bytes:?}, truncated={truncated}"
            );
            assert_eq!(value["stderr"], expected);
            assert_eq!(value["stdout_truncated"], truncated);
            assert_eq!(value["stderr_truncated"], truncated);
            assert_eq!(snapshot.stdout.bytes, bytes);
            assert!(!result.is_error());
        }
    }

    #[test]
    fn outcome_diagnostic_explains_facts_without_guessing_sandbox_denial() {
        let mut snapshot = Snapshot {
            fact: ExecutionFact::RootExited(1),
            stop_reason: Some(StopReason::Completed),
            resources_reclaimed: true,
            stdout: CapturedOutput::default(),
            stderr: CapturedOutput::default(),
        };
        snapshot.stderr.bytes = b"Access denied".to_vec();
        let result = outcome(&snapshot);
        assert!(result.is_error());
        let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(value["exit_code"], 1);
        assert!(value["rejection"].is_null());
        let diagnostic = value["diagnostic"].as_str().unwrap();
        assert!(diagnostic.contains("exit code 1"));
        assert!(
            diagnostic
                .contains("does not establish whether sandbox restrictions blocked an operation")
        );

        for reason in [
            StopReason::Cancelled,
            StopReason::TimedOut,
            StopReason::HelperLost,
        ] {
            snapshot.fact = ExecutionFact::RootExited(0);
            snapshot.stop_reason = Some(reason);
            snapshot.resources_reclaimed = false;
            let result = outcome(&snapshot);
            assert!(result.is_error());
            let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
            let diagnostic = value["diagnostic"].as_str().unwrap();
            assert!(diagnostic.contains("Resource reclamation is unconfirmed"));
            assert!(!diagnostic.contains("Command succeeded"));
        }
    }

    #[test]
    fn failure_messages_distinguish_prelaunch_and_uncertain_cleanup() {
        for (code, expected) in [
            (
                "RestrictedExecutionHelperUnavailable",
                "helper is unavailable",
            ),
            ("RestrictedExecutionInvalidRequest", "invalid"),
            ("RestrictedExecutionStartFailedUnconfirmed", "unconfirmed"),
            ("RestrictedExecutionObservationUnconfirmed", "unconfirmed"),
        ] {
            let result = failure(code, false);
            let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
            assert_eq!(value["error"]["code"], code);
            assert!(
                value["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains(expected)
            );
        }
    }

    #[test]
    fn capability_rejection_preserves_reason_without_business_exit() {
        for (reason, expected) in [
            (Rejection::BackendUnavailable, "backend_unavailable"),
            (Rejection::UnsupportedPolicy, "unsupported_policy"),
        ] {
            let result = outcome(&Snapshot {
                fact: ExecutionFact::NotStarted(reason),
                stop_reason: Some(StopReason::Completed),
                resources_reclaimed: true,
                stdout: CapturedOutput::default(),
                stderr: CapturedOutput::default(),
            });
            assert!(result.is_error());
            let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
            assert_eq!(value["fact"], "not_started");
            assert_eq!(value["rejection"], expected);
            assert_eq!(value["started_observed"], false);
            assert!(value["exit_code"].is_null());
            assert_eq!(value["resources_reclaimed"], true);
        }
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn prelaunch_failures_report_once_without_quarantine() {
        let executable = std::env::current_exe().unwrap();
        // A child path under an existing file cannot name a helper. No process
        // or fixture file is created, even if another test runs concurrently.
        let helper = executable.join("missing-mxc-helper.exe");
        assert!(!helper.is_file());
        let request = ExecutionRequest {
            argv: vec![executable.to_str().unwrap().to_owned()],
            cwd: executable.parent().unwrap().to_str().unwrap().to_owned(),
            environment: Environment::ProfileDefault,
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Deny,
        };
        request.validate().unwrap();
        let mut invalid = request.clone();
        invalid.argv.clear();
        let mut oversized = request.clone();
        oversized.argv.push("x".repeat(2 * 1024 * 1024));
        for (helper, request, expected) in [
            (
                helper.clone(),
                request.clone(),
                "RestrictedExecutionHelperUnavailable",
            ),
            (helper.clone(), invalid, "RestrictedExecutionInvalidRequest"),
            (helper, oversized, "RestrictedExecutionInvalidRequest"),
            (
                PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"),
                request,
                "RestrictedExecutionStartFailed",
            ),
        ] {
            let job = ExecutionAdapter::from_helper(helper)
                .unwrap()
                .job(request, ExecutionOptions::default());
            let runtime = ToolExecutionRuntime::new(1);
            let mut agent = Agent::with_tool_executor(
                model(),
                Executor(Some(job)),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("missing", "helper").unwrap(),
            )
            .with_tool_execution_runtime(runtime.clone());
            tokio::time::timeout(Duration::from_secs(2), agent.run_turn("fixture"))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(runtime.snapshot().running, 0);
            assert_eq!(runtime.snapshot().quarantined, 0);
            let (_, _, history) = agent.into_parts();
            let outputs: Vec<_> = history
                .entries()
                .iter()
                .filter_map(|entry| match entry {
                    crate::HistoryEntry::FunctionCallOutput(output) => Some(output),
                    _ => None,
                })
                .collect();
            assert_eq!(outputs.len(), 1);
            assert!(outputs[0].is_error());
            let value: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
            assert_eq!(value["error"]["code"], expected);
            assert_eq!(value["resources_reclaimed"], true);
            assert!(value.get("exit_code").is_none());
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn uncertain_start_reports_once_and_quarantines_admission() {
        let runtime = ToolExecutionRuntime::new(1);
        let job: ManagedToolJob = Box::new(|_, mut publisher| {
            publish_start_error(StartError::Unconfirmed, &mut publisher)
        });
        let mut agent = Agent::with_tool_executor(
            model(),
            Executor(Some(job)),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("start", "uncertain").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        tokio::time::timeout(Duration::from_secs(2), agent.run_turn("fixture"))
            .await
            .unwrap()
            .unwrap();
        tokio::time::timeout(Duration::from_secs(2), async {
            while runtime.snapshot().quarantined != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(runtime.snapshot().running, 1);
        let (_, _, history) = agent.into_parts();
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                crate::HistoryEntry::FunctionCallOutput(output) => Some(output.content()),
                _ => None,
            })
            .collect();
        assert_eq!(outputs.len(), 1);
        assert!(outputs[0].contains("StartFailedUnconfirmed"));
        assert!(outputs[0].contains("\"resources_reclaimed\":false"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn timeout_and_query_error_report_before_cleanup_without_releasing_capacity() {
        for error_once in [false, true] {
            let release = Arc::new(AtomicBool::new(false));
            let guard = ReleaseOnDrop(release.clone());
            let observed = Arc::new(AtomicBool::new(false));
            let mut process = FakeProcess {
                release,
                observed,
                error_once,
                stop: None,
            };
            let job: ManagedToolJob = Box::new(move |token, mut publisher| {
                run_owned(
                    &mut process,
                    &token,
                    &mut publisher,
                    ExecutionOptions {
                        execution_timeout: Duration::from_millis(10),
                        cleanup_grace: Duration::ZERO,
                    },
                    Instant::now(),
                );
            });
            let runtime = ToolExecutionRuntime::new(2);
            let mut agent = Agent::with_tool_executor(
                model(),
                Executor(Some(job)),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("held", "held").unwrap(),
            )
            .with_tool_execution_runtime(runtime.clone());
            tokio::time::timeout(Duration::from_secs(2), agent.run_turn("fixture"))
                .await
                .unwrap()
                .unwrap();
            assert_eq!(
                runtime.snapshot().running,
                1,
                "early result must retain execution permit"
            );
            let (_, _, history) = agent.into_parts();
            let output = history
                .entries()
                .iter()
                .find_map(|entry| match entry {
                    crate::HistoryEntry::FunctionCallOutput(output) => Some(output.content()),
                    _ => None,
                })
                .unwrap();
            assert!(output.contains("\"resources_reclaimed\":false"));
            assert!(
                output.contains("timed_out"),
                "one observer hiccup must not replace the timeout result"
            );

            let mut conflicting = Agent::with_tool_executor(
                model(),
                Executor(None),
                AgentLimits::new(1, 1_000_000).unwrap(),
                SessionIdentity::new("next", "next").unwrap(),
            )
            .with_tool_execution_runtime(runtime.clone());
            conflicting.run_turn("conflict").await.unwrap();
            let (_, _, history) = conflicting.into_parts();
            assert!(history.entries().iter().any(|entry| matches!(entry,
                crate::HistoryEntry::FunctionCallOutput(output) if output.content().contains("ToolExecutionConflict"))));
            drop(guard);
            tokio::time::timeout(Duration::from_secs(2), async {
                while runtime.snapshot().running != 0 {
                    tokio::task::yield_now().await;
                }
            })
            .await
            .unwrap();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelled_turn_preserves_unconfirmed_history_while_owned_process_cleans_up() {
        let release = Arc::new(AtomicBool::new(false));
        let guard = ReleaseOnDrop(release.clone());
        let observed = Arc::new(AtomicBool::new(false));
        let mut process = FakeProcess {
            release,
            observed: observed.clone(),
            error_once: false,
            stop: None,
        };
        let job: ManagedToolJob = Box::new(move |token, mut publisher| {
            run_owned(
                &mut process,
                &token,
                &mut publisher,
                ExecutionOptions::default(),
                Instant::now(),
            );
        });
        let runtime = ToolExecutionRuntime::new(1);
        let mut agent = Agent::with_tool_executor(
            model(),
            Executor(Some(job)),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("cancel", "cancel").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        let token = TurnCancellation::new();
        let signal = token.clone();
        let task = tokio::spawn(async move {
            let result = agent.run_turn_with_cancellation("fixture", &signal).await;
            (result, agent)
        });
        tokio::time::timeout(Duration::from_secs(2), async {
            while !observed.load(Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        token.cancel();
        let (result, agent) = tokio::time::timeout(Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(result, Err(crate::TurnError::Cancelled));
        assert_eq!(runtime.snapshot().running, 1);
        let (_, _, history) = agent.into_parts();
        let before = format!("{:?}", history.entries());
        assert!(before.contains("CallAbortedResultUnconfirmed"));
        drop(guard);
        tokio::time::timeout(Duration::from_secs(2), async {
            while runtime.snapshot().running != 0 || runtime.snapshot().detached_results != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(format!("{:?}", history.entries()), before);
        assert_eq!(runtime.snapshot().detached_results, 1);
    }
}
