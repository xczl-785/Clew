//! Restricted subprocess transport for newline-delimited MCP. A single actor
//! owns the process group or Job, three pipes, active request, and retirement.

use super::{
    McpError, McpStdioConfig, config,
    transport::{CLOSE_TIMEOUT, CatalogUpdates, DispatchAdmission, Incoming, MAX_WIRE_BYTES},
};
use crate::restricted_execution::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode};
use crate::{TurnCancellation, permissions::EffectivePermissions};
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
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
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
const MAX_WRITE: usize = 4 * 1024 * 1024;
const MAX_ENV_VALUE: usize = 4096;
const TERM_GRACE: Duration = Duration::from_millis(750);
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
    admission: DispatchAdmission,
    dispatched: Arc<AtomicBool>,
    limit: usize,
    reply: oneshot::Sender<Result<(Value, usize), McpError>>,
}

pub(super) struct StdioConnection {
    stop: TurnCancellation,
    state: watch::Receiver<State>,
    requests: mpsc::Sender<Request>,
    dispatched: Arc<AtomicBool>,
    pub(super) catalog: Arc<CatalogUpdates>,
    stderr_tail: Arc<Mutex<StderrTail>>,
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
        // An explicitly saved MCP executable has its own network access.
        // The same project filesystem constraints still apply.
        let mut request = prepare_start(config, permissions, NetworkMode::Allow, true)?;
        let scratch = runner_scratch(config, permissions, &mut request)?;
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
        let stderr_tail = Arc::new(Mutex::new(StderrTail::default()));
        let stop = TurnCancellation::new();
        let catalog = Arc::new(CatalogUpdates::new(observe_resource_changes));
        let (requests, receiver) = mpsc::channel(1);
        let (state_tx, state) = watch::channel(State::Open);
        tokio::spawn(
            Actor {
                execution,
                stdin,
                stdout: FrameReader::new(stdout),
                stderr,
                stderr_tail: stderr_tail.clone(),
                stop: stop.clone(),
                state: state_tx,
                requests: receiver,
                catalog: catalog.clone(),
                _runner_scratch: scratch,
            }
            .run(),
        );
        Ok(Self {
            stop,
            state,
            requests,
            stderr_tail,
            dispatched: Arc::default(),
            catalog,
        })
    }

    pub(super) fn stderr_diagnostic(&self) -> Option<String> {
        let tail = self
            .stderr_tail
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let text = String::from_utf8_lossy(&tail.0);
        let sanitized = text
            .lines()
            .map(|line| {
                let lower = line.to_ascii_lowercase();
                if [
                    "token",
                    "secret",
                    "password",
                    "authorization",
                    "cookie",
                    "api_key",
                    "api-key",
                    "sk-",
                    "ghp_",
                    "gho_",
                    "github_pat_",
                    "xoxb-",
                    "bearer ",
                    "-----begin",
                ]
                .iter()
                .any(|key| lower.contains(key))
                {
                    "[sensitive stderr line omitted]".to_owned()
                } else {
                    line.chars()
                        .filter(|c| !c.is_control() || *c == '\t')
                        .collect()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        (!sanitized.is_empty()).then_some(sanitized)
    }

    pub(super) fn is_open(&self) -> bool {
        !self.stop.is_cancelled() && *self.state.borrow() == State::Open
    }

    pub(super) fn begin_call(&self) -> bool {
        self.dispatched.store(false, Ordering::Release);
        self.is_open() && !self.catalog.dirty()
    }

    pub(super) fn call_dispatched(&self) -> bool {
        self.dispatched.load(Ordering::Acquire)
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
        admission: DispatchAdmission,
    ) -> Result<(Value, usize), McpError> {
        if !self.is_open() {
            return Err(self.state.borrow().unavailable());
        }
        let (reply, response) = oneshot::channel();
        self.requests
            .send(Request {
                message,
                response_id,
                admission,
                dispatched: self.dispatched.clone(),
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

fn same_tree(path: &Path, root: &Path) -> bool {
    #[cfg(windows)]
    return dunce::simplified(path).starts_with(dunce::simplified(root));
    #[cfg(not(windows))]
    return path.starts_with(root);
}

pub(super) fn prepare_start(
    config: &McpStdioConfig,
    permissions: &EffectivePermissions,
    network: NetworkMode,
    inherit_user_env: bool,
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
    let within_launch_scope = |path: &Path| {
        permissions.can_read(path)
            && (same_tree(path, workspace)
                || config.managed.as_ref().is_some_and(|managed| {
                    same_tree(path, &managed.root)
                        && crate::plugins::is_direct(&managed.root)
                        && !permissions.can_write_declared(&managed.root)
                        && !permissions.can_write_declared(path)
                }))
    };
    if !within_launch_scope(&cwd) {
        return Err(McpError::LaunchDenied);
    }
    let resolved = resolve_command(&config.command)?;
    let program = resolved.as_path();
    let canonical = program.canonicalize().map_err(|_| McpError::Unavailable)?;
    #[cfg(windows)]
    let (canonical, launch_args) = resolve_windows_shim(&canonical, &config.args)?;
    #[cfg(not(windows))]
    let launch_args = config.args.clone();
    #[cfg(windows)]
    if !canonical
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err(McpError::LaunchDenied);
    }
    if !canonical.is_file()
        || config.managed.as_ref().is_some_and(|managed| {
            !crate::plugins::is_direct(program) || same_tree(&canonical, workspace)
                || same_tree(&canonical, &managed.root)
        })
        || config::is_shell_launcher(&canonical)
        || super::plugin_runner::interpreter_name(&canonical).is_some_and(|name|
            !super::plugin_runner::valid_runner_args(name, &launch_args))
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
    // node + npm entry needs a separate read-only script check; a directly
    // executable npx/shim uses its own argv and has no inserted JS argument.
    if config.managed.as_ref().and_then(|managed| managed.runtime)
        == Some(super::PackageRuntime::Npm)
        && super::plugin_runner::interpreter_name(&canonical) == Some("node")
    {
        let npm = launch_args
            .first()
            .map(Path::new)
            .ok_or(McpError::LaunchDenied)?;
        if !crate::plugins::is_direct(npm)
            || same_tree(npm, workspace)
            || config
                .managed
                .as_ref()
                .is_some_and(|managed| same_tree(npm, &managed.root))
            || !permissions.can_read(npm)
            || permissions.can_write_declared(npm)
        {
            return Err(McpError::LaunchDenied);
        }
    }
    if config.managed.as_ref().and_then(|managed| managed.runtime)
        == Some(super::PackageRuntime::Uv)
        && let Some(directory) = super::plugin_runner::uv_directory(&config.args)?
    {
        let requested = cwd.join(directory);
        if !permissions.can_read(&requested) {
            return Err(McpError::LaunchDenied);
        }
        let target = permissions
            .resolve_cwd(Some(&requested))
            .map_err(|_| McpError::LaunchDenied)?;
        if !within_launch_scope(&target) {
            return Err(McpError::LaunchDenied);
        }
    }
    let mut argv = vec![path_text(&canonical)?];
    argv.extend(launch_args);
    let mut environment = stdio_environment(
        config.managed.as_ref().and_then(|managed| managed.runtime),
        inherit_user_env,
        |key| std::env::var(key).ok(),
    )?;
    for name in &config.env_vars {
        let value = std::env::var(name).map_err(|_| McpError::EnvironmentUnavailable)?;
        if value.len() > MAX_ENV_VALUE || value.contains('\0') {
            return Err(McpError::EnvironmentUnavailable);
        }
        set_process_env(&mut environment, name, &value);
    }
    for (name, value) in &config.env_literals {
        set_process_env(&mut environment, name, value);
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
        network,
    })
}

fn set_process_env(environment: &mut Vec<String>, key: &str, value: &str) {
    environment.retain(|entry| {
        entry.split_once('=').is_none_or(|(name, _)| {
            if cfg!(windows) {
                !name.eq_ignore_ascii_case(key)
            } else {
                name != key
            }
        })
    });
    environment.push(format!("{key}={value}"));
}

fn stdio_environment(
    runtime: Option<super::PackageRuntime>,
    inherit_user_env: bool,
    lookup: impl Fn(&str) -> Option<String>,
) -> Result<Vec<String>, McpError> {
    #[cfg(target_os = "macos")]
    let (system_paths, mut environment) = (
        vec![
            PathBuf::from("/usr/bin"),
            PathBuf::from("/bin"),
            PathBuf::from("/usr/sbin"),
            PathBuf::from("/sbin"),
        ],
        vec![],
    );
    #[cfg(windows)]
    let (system_paths, mut environment) = {
        let windows = crate::windows_powershell::windows_directory()
            .map_err(|_| McpError::EnvironmentUnavailable)?;
        let root = path_text(&windows)?;
        (
            vec![windows.join("System32"), windows],
            vec![format!("SystemRoot={root}"), format!("windir={root}")],
        )
    };
    let valid = |key| lookup(key).filter(|v| v.len() <= MAX_ENV_VALUE && !v.contains('\0'));
    let mut paths = std::collections::BTreeSet::new();
    let host_path = if inherit_user_env {
        valid("PATH").unwrap_or_default()
    } else {
        String::new()
    };
    let path = std::env::join_paths(
        std::env::split_paths(&host_path)
            .chain(system_paths)
            .filter(|path| path.is_absolute() && paths.insert(path.clone())),
    )
    .map_err(|_| McpError::EnvironmentUnavailable)?;
    set_process_env(
        &mut environment,
        "PATH",
        path.to_str().ok_or(McpError::EnvironmentUnavailable)?,
    );
    if !inherit_user_env {
        return Ok(environment);
    }
    for name in [
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "NO_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
        "no_proxy",
    ] {
        // User-configured proxy values go to the process, never the preview or logs.
        if let Some(value) = valid(name) {
            set_process_env(&mut environment, name, &value);
        }
    }
    #[cfg(windows)]
    for (name, value) in crate::http_client::stdio_system_proxy_env() {
        if !environment.iter().any(|entry| {
            entry
                .split_once('=')
                .is_some_and(|(key, _)| key.eq_ignore_ascii_case(&name))
        }) {
            set_process_env(&mut environment, &name, &value);
        }
    }
    for name in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "XDG_CONFIG_HOME",
        "NODE_EXTRA_CA_CERTS",
        "SSL_CERT_FILE",
        "SSL_CERT_DIR",
    ] {
        if let Some(value) = valid(name) {
            set_process_env(&mut environment, name, &value);
        }
    }
    // Config selectors are runner-specific; arbitrary credentials and
    // unrelated runtime environments are not inherited.
    let selectors: &[&str] = match runtime {
        Some(super::PackageRuntime::Npm) => &[
            "npm_config_userconfig",
            "NPM_CONFIG_USERCONFIG",
            "npm_config_globalconfig",
            "NPM_CONFIG_GLOBALCONFIG",
            "npm_config_registry",
            "NPM_CONFIG_REGISTRY",
        ],
        Some(super::PackageRuntime::Uv) => &[
            "UV_INDEX",
            "UV_DEFAULT_INDEX",
            "UV_INDEX_URL",
            "UV_EXTRA_INDEX_URL",
            "UV_CONFIG_FILE",
            "UV_NATIVE_TLS",
        ],
        _ => &[],
    };
    for &name in selectors {
        if let Some(value) = valid(name) {
            set_process_env(&mut environment, name, &value);
        }
    }
    Ok(environment)
}

// Keep each accepted package revision's writable cache separate. The
// configured plugin store is its authority (not the launch cwd or user env).
fn managed_runner_cache(
    root: &Path,
    runtime: super::PackageRuntime,
    permissions: &EffectivePermissions,
) -> Result<PathBuf, McpError> {
    let unavailable = || McpError::EnvironmentUnavailable;
    let [installed, id, external, plugins, data] =
        <[&Path; 5]>::try_from(root.ancestors().take(5).collect::<Vec<_>>())
            .map_err(|_| unavailable())?;
    if external.file_name().and_then(|s| s.to_str()) != Some("external")
        || plugins.file_name().and_then(|s| s.to_str()) != Some("plugins")
        || !crate::plugins::is_direct(root)
    {
        return Err(unavailable());
    }
    let runtime = match runtime {
        super::PackageRuntime::Npm => "npm",
        super::PackageRuntime::Uv => "uv",
        _ => return Err(unavailable()),
    };
    let mut cache = super::plugin_runner::canonical_path(data).map_err(|_| unavailable())?;
    let parts = [
        std::ffi::OsStr::new("runner-cache"),
        std::ffi::OsStr::new(runtime),
        id.file_name().ok_or_else(unavailable)?,
        installed.file_name().ok_or_else(unavailable)?,
    ];
    for part in parts {
        cache.push(part);
        if permissions
            .denied()
            .iter()
            .any(|root| same_tree(&cache, root))
        {
            return Err(McpError::LaunchDenied);
        }
        // Do not create descendants through a pre-existing symlink/junction.
        match std::fs::create_dir(&cache) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(unavailable()),
        }
        if !cache.is_dir() || !crate::plugins::is_direct(&cache) {
            return Err(unavailable());
        }
    }
    if permissions
        .denied()
        .iter()
        .any(|root| same_tree(root, &cache))
    {
        return Err(McpError::LaunchDenied);
    }
    Ok(cache)
}

fn runner_scratch(
    config: &McpStdioConfig,
    permissions: &EffectivePermissions,
    request: &mut ExecutionRequest,
) -> Result<Option<tempfile::TempDir>, McpError> {
    let Some(managed) = &config.managed else {
        return Ok(None);
    };
    let Some(runtime @ (super::PackageRuntime::Npm | super::PackageRuntime::Uv)) = managed.runtime
    else {
        return Ok(None);
    };
    let temp = super::plugin_runner::canonical_path(std::env::temp_dir())
        .map_err(|_| McpError::EnvironmentUnavailable)?;
    if !permissions.include_temp() || !permissions.can_write_declared(&temp) {
        return Err(McpError::EnvironmentUnavailable);
    }
    let persistent = managed_runner_cache(&managed.root, runtime, permissions)?;
    // Only grant this subprocess its exact cache, never the application tree.
    let cache = path_text(&persistent)?;
    request.filesystem.readwrite.push(cache.clone());
    let scratch = tempfile::Builder::new()
        .prefix("clew-stdio-runtime-")
        .tempdir_in(temp)
        .map_err(|_| McpError::EnvironmentUnavailable)?;
    let dir = path_text(scratch.path())?;
    let Environment::Explicit(environment) = &mut request.environment else {
        return Err(McpError::EnvironmentUnavailable);
    };
    // Only this approved subprocess owns its package cache. No dependency
    // is fetched as part of plugin preview, install, or update.
    environment.push(format!("TMPDIR={dir}"));
    environment.push(format!("TMP={dir}"));
    environment.push(format!("TEMP={dir}"));
    match runtime {
        super::PackageRuntime::Npm => {
            environment.push(format!("npm_config_cache={cache}"));
            let program_dir = Path::new(&request.argv[0])
                .parent()
                .ok_or(McpError::EnvironmentUnavailable)?;
            if let Some(path) = environment.iter_mut().find(|s| s.starts_with("PATH=")) {
                let system = std::env::split_paths(std::ffi::OsStr::new(&path[5..]));
                let joined =
                    std::env::join_paths(std::iter::once(program_dir.to_owned()).chain(system))
                        .map_err(|_| McpError::EnvironmentUnavailable)?;
                *path = format!(
                    "PATH={}",
                    joined.to_str().ok_or(McpError::EnvironmentUnavailable)?
                );
            }
        }
        super::PackageRuntime::Uv => {
            environment.push(format!("UV_CACHE_DIR={cache}"));
            environment.push(format!(
                "UV_PYTHON_INSTALL_DIR={}",
                path_text(&persistent.join("python"))?
            ));
            environment.push(format!(
                "UV_TOOL_DIR={}",
                path_text(&persistent.join("tools"))?
            ));
        }
        _ => unreachable!(),
    }
    Ok(Some(scratch))
}

struct Actor {
    execution: StdioExecution,
    stdin: ProtocolPipe,
    stdout: FrameReader,
    stderr: ProtocolPipe,
    stderr_tail: Arc<Mutex<StderrTail>>,
    stop: TurnCancellation,
    state: watch::Sender<State>,
    requests: mpsc::Receiver<Request>,
    catalog: Arc<CatalogUpdates>,
    _runner_scratch: Option<tempfile::TempDir>,
}

impl Actor {
    async fn run(self) {
        let Self {
            mut execution,
            mut stdin,
            mut stdout,
            mut stderr,
            stderr_tail,
            stop,
            state,
            mut requests,
            catalog,
            _runner_scratch,
        } = self;
        let drain_stderr = async {
            let mut discard = [0; READ_CHUNK];
            while let Ok(n) = read(&mut stderr, &mut discard).await {
                if n == 0 {
                    break;
                }
                stderr_tail
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push(&discard[..n]);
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
                        let result = exchange(&mut stdin, &mut stdout, &request, &catalog).await;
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
                        let Ok(frame) = idle else { break };
                        if is_banner(&frame) { continue; }
                        match catalog.decode::<Value>(&frame, None) {
                            Ok(Incoming::Notification) => {}
                            Ok(Incoming::Pong(pong)) => {
                                if send_frame(&mut stdin, &pong).await.is_err() { break; }
                            }
                            _ => break,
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

async fn send_frame(
    stdin: &mut ProtocolPipe,
    message: &ClientJsonRpcMessage,
) -> Result<(), McpError> {
    let mut message = serde_json::to_vec(message).map_err(|_| McpError::Protocol)?;
    if message.len() >= MAX_WRITE {
        return Err(McpError::ArgumentsTooLarge);
    }
    message.push(b'\n');
    write(stdin, &message)
        .await
        .map_err(|_| McpError::Unavailable)
}

async fn exchange(
    stdin: &mut ProtocolPipe,
    stdout: &mut FrameReader,
    request: &Request,
    catalog: &CatalogUpdates,
) -> Result<(Value, usize), McpError> {
    if catalog.dirty()
        && let ClientJsonRpcMessage::Request(rpc) = &request.message
        && !matches!(rpc.request, rmcp::model::ClientRequest::ListToolsRequest(_))
    {
        return Err(McpError::CatalogChanged);
    }
    if let Some(admit) = &request.admission {
        admit()?;
    }
    if request.reply.is_closed() {
        return Err(McpError::Cancelled);
    }
    request.dispatched.store(true, Ordering::Release);
    send_frame(stdin, &request.message).await?;
    let Some(id) = request.response_id.as_ref() else {
        return Ok((Value::Null, 0));
    };
    let mut seen = 0usize;
    loop {
        let frame = stdout.frame(request.limit.saturating_sub(seen)).await?;
        seen += frame.len() + 1;
        if is_banner(&frame) {
            tokio::task::yield_now().await;
            continue;
        }
        match catalog.decode(&frame, Some(id))? {
            Incoming::Result(value) => return Ok((value, seen)),
            Incoming::Pong(pong) => send_frame(stdin, &pong).await?,
            Incoming::Notification => {}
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

#[cfg(test)]
mod runner_cache_tests {
    use super::*;
    use crate::permissions::PermissionSettings;

    #[test]
    fn approved_stdio_inherits_paths_and_proxy_without_host_credentials() {
        let root = super::super::plugin_runner::canonical_path(std::env::temp_dir()).unwrap();
        let absolute = root.join("installed-cli");
        let path = std::env::join_paths([absolute.as_path(), Path::new("relative")]).unwrap();
        let environment = stdio_environment(
            Some(super::super::PackageRuntime::Npm),
            true,
            |name| match name {
                "PATH" => path.to_str().map(str::to_owned),
                "HTTPS_PROXY" => Some("http://127.0.0.1:7890".into()),
                "NO_PROXY" => Some("localhost,example.test".into()),
                "NPM_CONFIG_USERCONFIG" => Some("fixture-npmrc".into()),
                "CLEW_TOKEN" | "OPENAI_API_KEY" | "NODE_OPTIONS" => Some("fixture-secret".into()),
                _ => None,
            },
        )
        .unwrap();
        let path = environment
            .iter()
            .find_map(|entry| entry.strip_prefix("PATH="))
            .unwrap();
        assert_eq!(std::env::split_paths(path).next(), Some(absolute));
        assert!(!std::env::split_paths(path).any(|path| path == Path::new("relative")));
        assert!(environment.contains(&"HTTPS_PROXY=http://127.0.0.1:7890".to_owned()));
        assert!(environment.contains(&"NO_PROXY=localhost,example.test".to_owned()));
        assert!(environment.contains(&"NPM_CONFIG_USERCONFIG=fixture-npmrc".to_owned()));
        assert!(
            !environment
                .iter()
                .any(|entry| entry.contains("fixture-secret"))
        );
    }

    #[test]
    fn managed_package_cache_survives_connections_with_only_exact_child_write_grant() {
        let temp = tempfile::tempdir().unwrap();
        let fixture = super::super::plugin_runner::canonical_path(temp.path()).unwrap();
        let data = fixture.join("data");
        let installed = data.join("plugins/external/plugin-id/revision");
        let workspace = fixture.join("workspace");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::create_dir(&workspace).unwrap();
        let permissions = PermissionSettings::default()
            .resolve(&workspace, &[data.clone()])
            .unwrap();
        for (runtime, namespace, env) in [
            (super::super::PackageRuntime::Npm, "npm", "npm_config_cache"),
            (super::super::PackageRuntime::Uv, "uv", "UV_CACHE_DIR"),
        ] {
            let config = McpStdioConfig {
                command: "fixture".into(),
                args: vec![],
                env_vars: vec![],
                env_literals: Default::default(),
                cwd: None,
                managed: Some(super::super::ManagedPluginLaunch {
                    root: installed.clone(),
                    runtime: Some(runtime),
                }),
            };
            let expected = data
                .join("runner-cache")
                .join(namespace)
                .join("plugin-id")
                .join("revision");
            for i in 0..2 {
                let mut request = ExecutionRequest {
                    argv: vec![workspace.join("fixture").to_str().unwrap().to_owned()],
                    cwd: workspace.to_str().unwrap().to_owned(),
                    environment: Environment::Explicit(vec![]),
                    filesystem: FileSystemPolicy::default(),
                    network: NetworkMode::Allow,
                };
                let connection = runner_scratch(&config, &permissions, &mut request)
                    .unwrap()
                    .unwrap();
                assert_eq!(request.filesystem.readwrite, [expected.to_str().unwrap()]);
                let Environment::Explicit(environment) = request.environment else {
                    unreachable!()
                };
                assert!(environment.contains(&format!("{env}={}", expected.display())));
                let fixture = expected.join("warm-cache");
                if i == 0 {
                    std::fs::write(&fixture, b"fixture").unwrap();
                } else {
                    assert_eq!(std::fs::read(&fixture).unwrap(), b"fixture");
                }
                let scratch = connection.path().to_path_buf();
                drop(connection);
                assert!(!scratch.exists());
                assert!(fixture.is_file());
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn cache_parent_may_not_be_a_symlink_outside_application_data() {
        let temp = tempfile::tempdir().unwrap();
        let base = super::super::plugin_runner::canonical_path(temp.path()).unwrap();
        let data = base.join("data");
        let installed = data.join("plugins/external/plugin-id/revision");
        let workspace = base.join("workspace");
        std::fs::create_dir_all(&installed).unwrap();
        std::fs::create_dir(&workspace).unwrap();
        std::os::unix::fs::symlink(&workspace, data.join("runner-cache")).unwrap();
        let permissions = PermissionSettings::default()
            .resolve(&workspace, &[data])
            .unwrap();
        assert!(matches!(
            managed_runner_cache(&installed, super::super::PackageRuntime::Npm, &permissions),
            Err(McpError::EnvironmentUnavailable)
        ));
        assert!(!workspace.join("npm").exists());
    }
}

fn is_banner(frame: &[u8]) -> bool {
    // Do not hide malformed JSON-RPC objects. Ordinary startup text and blank
    // lines are tolerated, bounded by the same request bytes and deadline.
    !frame
        .iter()
        .find(|b| !b.is_ascii_whitespace())
        .is_some_and(|b| *b == b'{')
}

fn resolve_command(command: &str) -> Result<PathBuf, McpError> {
    let path = Path::new(command);
    if path.is_absolute() {
        return Ok(path.to_owned());
    }
    let search = std::env::var_os("PATH").ok_or(McpError::Unavailable)?;
    #[allow(unused_mut)]
    let mut names = vec![command.to_owned()];
    #[cfg(windows)]
    if path.extension().is_none() {
        names.extend(["exe", "cmd", "bat"].map(|ext| format!("{command}.{ext}")));
    }
    for directory in std::env::split_paths(&search).filter(|p| p.is_absolute()) {
        for name in &names {
            let candidate = directory.join(name);
            if !candidate.is_file() {
                continue;
            }
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                if candidate
                    .metadata()
                    .map_or(true, |m| m.permissions().mode() & 0o111 == 0)
                {
                    continue;
                }
            }
            return Ok(candidate);
        }
    }
    Err(McpError::Unavailable)
}

#[derive(Default)]
struct StderrTail(Vec<u8>);
impl StderrTail {
    fn push(&mut self, bytes: &[u8]) {
        const LIMIT: usize = 8 * 1024;
        let bytes = &bytes[bytes.len().saturating_sub(LIMIT)..];
        let excess = self
            .0
            .len()
            .saturating_add(bytes.len())
            .saturating_sub(LIMIT);
        self.0.drain(..excess);
        self.0.extend_from_slice(bytes);
    }
}
impl Drop for StderrTail {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        self.0.zeroize();
    }
}

/// npm's Windows shims are lookup declarations, not shell programs here. Resolve
/// their quoted JavaScript entry and launch node with literal argv. Do not run
/// arbitrary batch bodies, expansion syntax, or user-supplied shell fragments.
#[cfg(any(windows, test))]
fn npm_shim_entry(shim: &Path) -> Option<PathBuf> {
    if shim.metadata().ok()?.len() > 64 * 1024 {
        return None;
    }
    let body = std::fs::read_to_string(shim).ok()?;
    for part in body.split('"') {
        let Some(relative) = part
            .strip_prefix("%dp0%\\")
            .or_else(|| part.strip_prefix("%~dp0"))
        else {
            continue;
        };
        if relative.contains(['%', '\r', '\n', '&', '|', '<', '>', '^']) {
            continue;
        }
        let relative = relative.replace('\\', "/");
        let relative = Path::new(&relative);
        if relative
            .components()
            .all(|p| matches!(p, std::path::Component::Normal(_)))
            && matches!(
                relative.extension().and_then(|s| s.to_str()),
                Some("js" | "cjs" | "mjs")
            )
        {
            let entry = shim.parent()?.join(relative);
            if entry.is_file() {
                return Some(entry);
            }
        }
    }
    None
}

#[cfg(windows)]
fn resolve_windows_shim(
    program: &Path,
    args: &[String],
) -> Result<(PathBuf, Vec<String>), McpError> {
    if !program
        .extension()
        .and_then(|s| s.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"))
    {
        return Ok((program.to_owned(), args.to_vec()));
    }
    let entry = npm_shim_entry(program).ok_or(McpError::RunnerUnavailable)?;
    let adjacent = program
        .parent()
        .ok_or(McpError::RunnerUnavailable)?
        .join("node.exe");
    let node = if adjacent.is_file() {
        adjacent
    } else {
        resolve_command("node.exe")?
    };
    let mut argv = vec![path_text(&entry)?];
    argv.extend_from_slice(args);
    Ok((
        node.canonicalize()
            .map_err(|_| McpError::RunnerUnavailable)?,
        argv,
    ))
}

#[cfg(test)]
mod block4_tests {
    use super::*;

    #[test]
    fn banners_are_ignored_but_json_rpc_corruption_is_not_hidden() {
        for line in [
            b"\n".as_slice(),
            b"Starting MCP v1",
            b"   ",
            b"[info] listening",
        ] {
            assert!(is_banner(line));
        }
        assert!(!is_banner(br#" {"jsonrpc":"2.0","broken": }"#));
    }

    #[test]
    fn stderr_tail_retains_only_bounded_recent_bytes() {
        let mut tail = StderrTail::default();
        tail.push(&vec![b'a'; 20_000]);
        tail.push(b"last error");
        assert_eq!(tail.0.len(), 8192);
        assert!(tail.0.ends_with(b"last error"));
    }

    #[test]
    fn npm_cmd_and_bat_shims_resolve_literal_noncanonical_entry_without_shell() {
        let root = tempfile::tempdir().unwrap();
        let entry = root.path().join("node_modules/fixture/custom-entry.cjs");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        std::fs::write(&entry, "// synthetic fixture").unwrap();
        for extension in ["cmd", "bat"] {
            let shim = root.path().join(format!("fixture.{extension}"));
            std::fs::write(
                &shim,
                r#"@ECHO off
"%_prog%" "%dp0%\node_modules\fixture\custom-entry.cjs" %*
"#,
            )
            .unwrap();
            assert_eq!(npm_shim_entry(&shim), Some(entry.clone()));
            std::fs::write(&shim, "@echo off\ncmd /c %1\n").unwrap();
            assert!(npm_shim_entry(&shim).is_none());
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn block4_managed_direct_npx_prepare_start_preserves_package_argv() {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let workspace = root.join("workspace");
    let installed = root.join("installed");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&installed).unwrap();
    let shim = root.join("npx");
    std::fs::write(
        &shim,
        "#!/bin/sh\n# synthetic manager shim; never executed\n",
    )
    .unwrap();
    std::fs::set_permissions(&shim, std::fs::Permissions::from_mode(0o755)).unwrap();
    let permissions = crate::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(&workspace, &[])
    .unwrap();
    let config = McpStdioConfig {
        command: shim.to_str().unwrap().into(),
        args: vec!["-y".into(), "fixture-package".into()],
        cwd: None,
        env_vars: vec![],
        env_literals: Default::default(),
        managed: Some(super::ManagedPluginLaunch {
            root: installed,
            runtime: Some(super::PackageRuntime::Npm),
        }),
    };
    let request = prepare_start(&config, &permissions, NetworkMode::Allow, false).unwrap();
    assert_eq!(&request.argv[1..], ["-y", "fixture-package"]);
}
