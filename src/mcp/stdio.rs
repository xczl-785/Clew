//! Restricted subprocess transport for newline-delimited MCP. A single actor
//! owns the process group or Job, three pipes, active request, and retirement.

use super::{
    McpError, McpStdioConfig, config,
    transport::{CLOSE_TIMEOUT, MAX_WIRE_BYTES, inspect_idle, message_result},
};
use crate::restricted_execution::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode};
use crate::{
    TurnCancellation,
    permissions::{EffectivePermissions, NetworkPermission},
};
#[cfg(windows)]
use restricted_execution_mxc::{
    execution::{StartError, StdioExecution},
    request::ReadOnlyVolumeSnapshot,
};
#[cfg(target_os = "macos")]
use restricted_execution_seatbelt::execution::{StartError, StdioExecution};
use rmcp::model::{ClientJsonRpcMessage, RequestId};
use serde_json::Value;
#[cfg(target_os = "macos")]
use std::{
    fs::File,
    io::{Read, Write},
};
use std::{
    io,
    path::{Path, PathBuf},
    time::Duration,
};
#[cfg(target_os = "macos")]
use tokio::io::unix::AsyncFd;
#[cfg(windows)]
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::NamedPipeServer,
};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::Instant,
};

#[cfg(target_os = "macos")]
type ProtocolPipe = AsyncFd<File>;
#[cfg(windows)]
type ProtocolPipe = NamedPipeServer;

const READ_CHUNK: usize = 8 * 1024;
const MAX_WRITE: usize = 64 * 1024;
const MAX_ENV_VALUE: usize = 4096;
const TERM_GRACE: Duration = Duration::from_millis(120);
const REAP_POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Retiring {
        startup_error: Option<McpError>,
    },
    Closed {
        reclaimed: bool,
        startup_error: Option<McpError>,
    },
}

impl State {
    fn unavailable(self) -> McpError {
        match self {
            Self::Retiring { startup_error } | Self::Closed { startup_error, .. } => {
                startup_error.unwrap_or(McpError::Unavailable)
            }
            Self::Open => McpError::Unavailable,
        }
    }
}

fn launch_error(error: StartError) -> McpError {
    match error {
        StartError::InvalidRequest => McpError::LaunchDenied,
        StartError::HelperUnavailable => McpError::UnsupportedPlatform,
        StartError::NotStarted => McpError::Unavailable,
        StartError::Unconfirmed => McpError::CleanupUnconfirmed,
    }
}

struct Request {
    message: ClientJsonRpcMessage,
    response_id: Option<RequestId>,
    limit: usize,
    reply: oneshot::Sender<Result<(Value, usize), McpError>>,
}

pub(super) struct StdioConnection {
    stop: TurnCancellation,
    state: watch::Receiver<State>,
    requests: mpsc::Sender<Request>,
}

impl StdioConnection {
    pub(super) fn start(
        config: &McpStdioConfig,
        permissions: &EffectivePermissions,
        cancellation: &TurnCancellation,
        observe_resource_changes: bool,
    ) -> Result<Self, McpError> {
        if cancellation.is_cancelled() {
            return Err(McpError::Cancelled);
        }
        let request = prepare_start(config, permissions)?;
        if cancellation.is_cancelled() {
            return Err(McpError::Cancelled);
        }
        #[cfg(windows)]
        let (execution, pipes) =
            crate::restricted_execution::ExecutionAdapter::start_stdio(&request)
                .map_err(launch_error)?;
        #[cfg(windows)]
        let (stdin, stdout, stderr) = (pipes.stdin, pipes.stdout, pipes.stderr);
        #[cfg(target_os = "macos")]
        let (mut execution, pipes) =
            StdioExecution::start_restricted(&request).map_err(launch_error)?;
        #[cfg(target_os = "macos")]
        let (stdin, stdout, stderr) = match (
            AsyncFd::new(pipes.stdin),
            AsyncFd::new(pipes.stdout),
            AsyncFd::new(pipes.stderr),
        ) {
            (Ok(stdin), Ok(stdout), Ok(stderr)) => (stdin, stdout, stderr),
            _ => {
                let _ = execution.signal_stop(true);
                // The owner had a real child, so Drop kills/reaps as a fallback;
                // registration failed before normal observation was possible.
                return Err(McpError::CleanupUnconfirmed);
            }
        };
        let stop = TurnCancellation::new();
        let (requests, receiver) = mpsc::channel(1);
        let (state_tx, state) = watch::channel(State::Open);
        tokio::spawn(
            Actor {
                execution,
                stdin,
                stdout: FrameReader::new(stdout),
                stderr,
                stop: stop.clone(),
                state: state_tx,
                requests: receiver,
                observe_resource_changes,
            }
            .run(),
        );
        Ok(Self {
            stop,
            state,
            requests,
        })
    }

    pub(super) fn is_open(&self) -> bool {
        !self.stop.is_cancelled() && *self.state.borrow() == State::Open
    }

    pub(super) fn close(&self) {
        self.stop.cancel();
    }

    pub(super) async fn wait_closed(&self) -> bool {
        let mut state = self.state.clone();
        let result = state
            .wait_for(|state| matches!(state, State::Closed { .. }))
            .await;
        matches!(
            result.as_deref(),
            Ok(State::Closed {
                reclaimed: true,
                ..
            })
        )
    }

    pub(super) async fn request(
        &self,
        message: ClientJsonRpcMessage,
        response_id: Option<RequestId>,
        limit: usize,
    ) -> Result<(Value, usize), McpError> {
        if !self.is_open() {
            return Err(self.state.borrow().unavailable());
        }
        let (reply, response) = oneshot::channel();
        self.requests
            .send(Request {
                message,
                response_id,
                limit,
                reply,
            })
            .await
            .map_err(|_| self.state.borrow().unavailable())?;
        response
            .await
            .map_err(|_| self.state.borrow().unavailable())?
    }
}

impl Drop for StdioConnection {
    fn drop(&mut self) {
        self.close();
    }
}

fn paths(paths: &[PathBuf]) -> Result<Vec<String>, McpError> {
    paths.iter().map(|path| path_text(path)).collect()
}

fn path_text(path: &Path) -> Result<String, McpError> {
    #[cfg(windows)]
    let path = dunce::simplified(path);
    path.to_str()
        .map(str::to_owned)
        .ok_or(McpError::LaunchDenied)
}

pub(super) fn prepare_start(
    config: &McpStdioConfig,
    permissions: &EffectivePermissions,
) -> Result<ExecutionRequest, McpError> {
    if permissions.is_unrestricted() {
        return Err(McpError::LaunchDenied);
    }
    let workspace = permissions.workspace();
    let requested_cwd = config.cwd.as_deref().map(|path| workspace.join(path));
    if requested_cwd
        .as_ref()
        .is_some_and(|path| !permissions.can_read(path))
    {
        return Err(McpError::LaunchDenied);
    }
    let cwd = permissions
        .resolve_cwd(config.cwd.as_deref().map(Path::new))
        .map_err(|_| McpError::LaunchDenied)?;
    if !cwd.starts_with(workspace) || !permissions.can_read(&cwd) {
        return Err(McpError::LaunchDenied);
    }
    let program = Path::new(&config.command);
    let canonical = program.canonicalize().map_err(|_| McpError::Unavailable)?;
    #[cfg(windows)]
    if !canonical
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(McpError::LaunchDenied);
    }
    if !canonical.is_file()
        || config::is_shell_launcher(&canonical)
        || !permissions.can_read(program)
        || !permissions.can_read(&canonical)
        || permissions.can_write_declared(program)
        || permissions.can_write_declared(&canonical)
        // Seatbelt also lowers these compatibility scratch roots when temp
        // is enabled, beyond the host's process-specific temp directory.
        || (cfg!(target_os = "macos") && permissions.include_temp()
            && ["/private/tmp", "/private/var/tmp"].iter().any(|root| canonical.starts_with(root)))
    {
        return Err(McpError::LaunchDenied);
    }
    let mut argv = vec![path_text(&canonical)?];
    argv.extend(config.args.iter().cloned());
    // Purposefully not a full environment inheritance. The fixed system PATH
    // is for children of the already-resolved executable, not launch selection.
    #[cfg(target_os = "macos")]
    let mut environment = vec!["PATH=/usr/bin:/bin:/usr/sbin:/sbin".to_owned()];
    #[cfg(windows)]
    let mut environment = {
        let windows = crate::windows_powershell::windows_directory()
            .map_err(|_| McpError::EnvironmentUnavailable)?;
        let root = path_text(&windows).map_err(|_| McpError::EnvironmentUnavailable)?;
        let system =
            path_text(&windows.join("System32")).map_err(|_| McpError::EnvironmentUnavailable)?;
        vec![
            format!("SystemRoot={root}"),
            format!("windir={root}"),
            format!("PATH={system};{root}"),
        ]
    };
    for name in &config.env_vars {
        let value = std::env::var(name).map_err(|_| McpError::EnvironmentUnavailable)?;
        if value.len() > MAX_ENV_VALUE || value.contains('\0') {
            return Err(McpError::EnvironmentUnavailable);
        }
        environment.push(format!("{name}={value}"));
    }
    Ok(ExecutionRequest {
        argv,
        cwd: path_text(&cwd)?,
        environment: Environment::Explicit(environment),
        filesystem: FileSystemPolicy {
            readwrite: paths(permissions.readwrite())?,
            readonly: paths(permissions.readonly())?,
            denied: paths(permissions.denied())?,
            #[cfg(windows)]
            readonly_volume_snapshot: if permissions.broad_read() {
                Some(ReadOnlyVolumeSnapshot {
                    policy_cwd: path_text(workspace)?,
                })
            } else {
                None
            },
            #[cfg(target_os = "macos")]
            broad_read: permissions.broad_read(),
            #[cfg(target_os = "macos")]
            include_platform_defaults: true,
            #[cfg(target_os = "macos")]
            include_temp: permissions.include_temp(),
        },
        network: match permissions.network() {
            NetworkPermission::Deny => NetworkMode::Deny,
            NetworkPermission::Allow => NetworkMode::Allow,
        },
    })
}

struct Actor {
    execution: StdioExecution,
    stdin: ProtocolPipe,
    stdout: FrameReader,
    stderr: ProtocolPipe,
    stop: TurnCancellation,
    state: watch::Sender<State>,
    requests: mpsc::Receiver<Request>,
    observe_resource_changes: bool,
}

impl Actor {
    async fn run(self) {
        let Self {
            mut execution,
            mut stdin,
            mut stdout,
            mut stderr,
            stop,
            state,
            mut requests,
            observe_resource_changes,
        } = self;
        let drain_stderr = async {
            let mut discard = [0; READ_CHUNK];
            while let Ok(n) = read(&mut stderr, &mut discard).await {
                if n == 0 {
                    break;
                }
                // An endless stderr stream must not monopolize the actor.
                tokio::task::yield_now().await;
            }
            std::future::pending::<()>().await;
        };
        let serve = async {
            #[cfg(windows)]
            if let Err(error) = execution.ready().await {
                // An uncertain startup frame is separate from the Job's
                // actual cleanup result, which is observed below.
                return Some(match error {
                    StartError::Unconfirmed => McpError::Unavailable,
                    error => launch_error(error),
                });
            }
            let mut pulse = tokio::time::interval(Duration::from_millis(50));
            pulse.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    request = requests.recv() => {
                        let Some(request) = request else { break };
                        let result = exchange(&mut stdin, &mut stdout, request.message, request.response_id, request.limit, observe_resource_changes).await;
                        let fatal = result.as_ref().err().is_some_and(|error| *error != McpError::RemoteError);
                        if fatal {
                            state.send_replace(State::Retiring { startup_error: None });
                        }
                        let _ = request.reply.send(result);
                        if fatal {
                            break;
                        }
                    }
                    idle = stdout.frame(MAX_WIRE_BYTES) => {
                        if idle.as_deref().map_or(true, |frame| inspect_idle(frame, observe_resource_changes).is_err()) {
                            break;
                        }
                        tokio::task::yield_now().await;
                    }
                    // Child leader exit can leave open inherited stdout and an
                    // otherwise silent grandchild; don't wait for pipe EOF in
                    // that case. Group ownership stays with the same backend.
                    _ = pulse.tick() => {
                        if execution.try_reclaim().unwrap_or(true) {
                            break;
                        }
                    }
                }
            }
            None
        };
        let startup_error = tokio::select! {
            biased;
            _ = stop.cancelled() => None,
            _ = drain_stderr => None,
            error = serve => error,
        };
        state.send_replace(State::Retiring { startup_error });
        drop(requests);
        drop(stdin); // close channel before terminating the same owned group.
        drop(stdout);
        drop(stderr);
        let reclaimed = reclaim(&mut execution).await;
        state.send_replace(State::Closed {
            reclaimed,
            startup_error,
        });
    }
}

async fn reclaim(execution: &mut StdioExecution) -> bool {
    let now = Instant::now();
    let force_after = now + TERM_GRACE;
    let deadline = now + CLOSE_TIMEOUT - Duration::from_millis(150);
    if matches!(execution.try_reclaim(), Ok(true)) {
        return true;
    }
    if execution.signal_stop(false).is_err() {
        return false;
    }
    let mut forced = false;
    loop {
        match execution.try_reclaim() {
            Ok(true) => return true,
            Ok(false) => {}
            Err(_) => return false,
        }
        let now = Instant::now();
        if now >= deadline {
            return false;
        }
        if !forced && now >= force_after {
            if execution.signal_stop(true).is_err() {
                return false;
            }
            forced = true;
        }
        tokio::time::sleep(REAP_POLL).await;
    }
}

async fn exchange(
    stdin: &mut ProtocolPipe,
    stdout: &mut FrameReader,
    message: ClientJsonRpcMessage,
    id: Option<RequestId>,
    limit: usize,
    observe_resource_changes: bool,
) -> Result<(Value, usize), McpError> {
    let mut message = serde_json::to_vec(&message).map_err(|_| McpError::Protocol)?;
    if message.len() >= MAX_WRITE {
        return Err(McpError::ArgumentsTooLarge);
    }
    message.push(b'\n');
    write(stdin, &message)
        .await
        .map_err(|_| McpError::Unavailable)?;
    let Some(id) = id else {
        return Ok((Value::Null, 0));
    };
    let mut seen = 0usize;
    loop {
        let frame = stdout.frame(limit.saturating_sub(seen)).await?;
        seen += frame.len() + 1;
        if let Some(value) = message_result(&frame, &id, observe_resource_changes)? {
            return Ok((value, seen));
        }
        tokio::task::yield_now().await;
    }
}

#[cfg(target_os = "macos")]
async fn write(fd: &mut ProtocolPipe, mut bytes: &[u8]) -> io::Result<()> {
    while !bytes.is_empty() {
        let mut ready = fd.writable().await?;
        match ready.try_io(|inner| inner.get_ref().write(bytes)) {
            Ok(Ok(0)) => return Err(io::ErrorKind::WriteZero.into()),
            Ok(Ok(n)) => bytes = &bytes[n..],
            Ok(Err(error)) => return Err(error),
            Err(_) => continue,
        }
    }
    Ok(())
}

#[cfg(windows)]
async fn write(fd: &mut ProtocolPipe, bytes: &[u8]) -> io::Result<()> {
    fd.write_all(bytes).await
}

#[cfg(target_os = "macos")]
async fn read(fd: &mut ProtocolPipe, bytes: &mut [u8]) -> io::Result<usize> {
    loop {
        let mut ready = fd.readable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().read(bytes)) {
            return result;
        }
    }
}

#[cfg(windows)]
async fn read(fd: &mut ProtocolPipe, bytes: &mut [u8]) -> io::Result<usize> {
    fd.read(bytes).await
}

struct FrameReader {
    fd: ProtocolPipe,
    buffer: Vec<u8>,
}

impl FrameReader {
    fn new(fd: ProtocolPipe) -> Self {
        Self {
            fd,
            buffer: Vec::new(),
        }
    }

    async fn frame(&mut self, limit: usize) -> Result<Vec<u8>, McpError> {
        let limit = limit.min(MAX_WIRE_BYTES);
        let mut cursor = 0;
        loop {
            if let Some(pos) = self.buffer[cursor..].iter().position(|&byte| byte == b'\n') {
                let end = cursor + pos;
                if end >= limit {
                    return Err(McpError::ResponseTooLarge);
                }
                let mut trailing = self.buffer.split_off(end + 1);
                std::mem::swap(&mut self.buffer, &mut trailing);
                trailing.pop();
                return Ok(trailing);
            }
            if self.buffer.len() >= limit {
                return Err(McpError::ResponseTooLarge);
            }
            cursor = self.buffer.len();
            let mut bytes = [0; READ_CHUNK];
            let n = read(&mut self.fd, &mut bytes)
                .await
                .map_err(|_| McpError::Unavailable)?;
            if n == 0 {
                return Err(McpError::Unavailable);
            }
            self.buffer.extend_from_slice(&bytes[..n]);
        }
    }
}
