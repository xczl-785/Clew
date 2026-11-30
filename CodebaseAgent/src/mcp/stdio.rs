//! Restricted Mac subprocess transport for newline-delimited MCP. A single
//! actor owns the original group, three pipes, active request, and retirement.

use super::{
    McpError, McpStdioConfig, config,
    transport::{CLOSE_TIMEOUT, MAX_WIRE_BYTES, inspect_idle, message_result},
};
use crate::{
    TurnCancellation,
    permissions::{EffectivePermissions, NetworkPermission},
};
use restricted_execution_seatbelt::{
    execution::{StartError, StdioExecution},
    request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode},
};
use rmcp::model::{ClientJsonRpcMessage, RequestId};
use serde_json::Value;
use std::{
    fs::File,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{
    io::unix::AsyncFd,
    sync::{mpsc, oneshot, watch},
    time::Instant,
};

const READ_CHUNK: usize = 8 * 1024;
const MAX_WRITE: usize = 64 * 1024;
const MAX_ENV_VALUE: usize = 4096;
const TERM_GRACE: Duration = Duration::from_millis(120);
const REAP_POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Retiring,
    Closed { reclaimed: bool },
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
        let (mut execution, pipes) =
            StdioExecution::start_restricted(&request).map_err(|e| match e {
                StartError::InvalidRequest => McpError::LaunchDenied,
                StartError::HelperUnavailable => McpError::UnsupportedPlatform,
                StartError::NotStarted => McpError::Unavailable,
                StartError::Unconfirmed => McpError::CleanupUnconfirmed,
            })?;
        let stdin = AsyncFd::new(pipes.stdin);
        let stdout = AsyncFd::new(pipes.stdout);
        let stderr = AsyncFd::new(pipes.stderr);
        let (stdin, stdout, stderr) = match (stdin, stdout, stderr) {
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
        matches!(result.as_deref(), Ok(State::Closed { reclaimed: true }))
    }

    pub(super) async fn request(
        &self,
        message: ClientJsonRpcMessage,
        response_id: Option<RequestId>,
        limit: usize,
    ) -> Result<(Value, usize), McpError> {
        if !self.is_open() {
            return Err(McpError::Unavailable);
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
            .map_err(|_| McpError::Unavailable)?;
        response.await.map_err(|_| McpError::Unavailable)?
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
    path.to_str()
        .map(str::to_owned)
        .ok_or(McpError::LaunchDenied)
}

fn prepare_start(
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
    if !canonical.is_file()
        || config::is_shell_launcher(&canonical)
        || !permissions.can_read(program)
        || !permissions.can_read(&canonical)
        || permissions.can_write_declared(program)
        || permissions.can_write_declared(&canonical)
        // Seatbelt also lowers these compatibility scratch roots when temp
        // is enabled, beyond the host's process-specific temp directory.
        || (permissions.include_temp()
            && ["/private/tmp", "/private/var/tmp"].iter().any(|root| canonical.starts_with(root)))
    {
        return Err(McpError::LaunchDenied);
    }
    let mut argv = vec![path_text(&canonical)?];
    argv.extend(config.args.iter().cloned());
    // Purposefully not a full environment inheritance. The fixed system PATH
    // is for children of the already-resolved executable, not launch selection.
    let mut environment = vec!["PATH=/usr/bin:/bin:/usr/sbin:/sbin".to_owned()];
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
            broad_read: permissions.broad_read(),
            include_platform_defaults: true,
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
    stdin: AsyncFd<File>,
    stdout: FrameReader,
    stderr: AsyncFd<File>,
    stop: TurnCancellation,
    state: watch::Sender<State>,
    requests: mpsc::Receiver<Request>,
    observe_resource_changes: bool,
}

impl Actor {
    async fn run(self) {
        let Self {
            mut execution,
            stdin,
            mut stdout,
            stderr,
            stop,
            state,
            mut requests,
            observe_resource_changes,
        } = self;
        let drain_stderr = async {
            let mut discard = [0; READ_CHUNK];
            while let Ok(n) = read(&stderr, &mut discard).await {
                if n == 0 {
                    break;
                }
                // An endless stderr stream must not monopolize the actor.
                tokio::task::yield_now().await;
            }
            std::future::pending::<()>().await;
        };
        let serve = async {
            let mut pulse = tokio::time::interval(Duration::from_millis(50));
            pulse.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
            loop {
                tokio::select! {
                    biased;
                    request = requests.recv() => {
                        let Some(request) = request else { break };
                        let result = exchange(&stdin, &mut stdout, request.message, request.response_id, request.limit, observe_resource_changes).await;
                        let fatal = result.as_ref().err().is_some_and(|error| *error != McpError::RemoteError);
                        if fatal {
                            state.send_replace(State::Retiring);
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
        };
        tokio::select! {
            biased;
            _ = stop.cancelled() => {},
            _ = drain_stderr => {},
            _ = serve => {},
        }
        state.send_replace(State::Retiring);
        drop(requests);
        drop(stdin); // close channel before terminating the same owned group.
        drop(stdout);
        drop(stderr);
        let reclaimed = reclaim(&mut execution).await;
        state.send_replace(State::Closed { reclaimed });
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
    stdin: &AsyncFd<File>,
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
    let mut remaining = message.as_slice();
    while !remaining.is_empty() {
        let mut ready = stdin.writable().await.map_err(|_| McpError::Unavailable)?;
        match ready.try_io(|inner| inner.get_ref().write(remaining)) {
            Ok(Ok(n)) if n > 0 => remaining = &remaining[n..],
            Ok(_) => return Err(McpError::Unavailable),
            Err(_) => continue,
        }
    }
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

async fn read(fd: &AsyncFd<File>, bytes: &mut [u8]) -> io::Result<usize> {
    loop {
        let mut ready = fd.readable().await?;
        if let Ok(result) = ready.try_io(|inner| inner.get_ref().read(bytes)) {
            return result;
        }
    }
}

struct FrameReader {
    fd: AsyncFd<File>,
    buffer: Vec<u8>,
}

impl FrameReader {
    fn new(fd: AsyncFd<File>) -> Self {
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
            let n = read(&self.fd, &mut bytes)
                .await
                .map_err(|_| McpError::Unavailable)?;
            if n == 0 {
                return Err(McpError::Unavailable);
            }
            self.buffer.extend_from_slice(&bytes[..n]);
        }
    }
}
