//! Desktop peer route. Rendering is not an authority, and the route
//! never upgrades a model-supplied path or title into a registered project.
use clew::RepositoryBinding;
use clew::app_server_client::wire::PeerWorkspaceRoot;
use std::sync::{Arc, Mutex, RwLock};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use clew::{ToolCallContext, ToolExecutionKind, ToolResult, ToolSpec, TurnCancellation};
use serde::Deserialize;
use serde_json::{Value, json};

pub(crate) const NAMES: [&str; 4] = [
    "list_threads",
    "read_thread",
    "create_thread",
    "message_thread",
];

/// This is launch context, not authorization: a bound trusted workbench still
/// has to publish its launch identity and registered roots before use.
pub(crate) fn desktop_peer_host() -> bool {
    std::env::var_os("CLEW_DESKTOP_PEER_HOST").as_deref() == Some(std::ffi::OsStr::new("1"))
}

pub(crate) fn test_bridge_requested() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("CLEW_PEER_THREAD_STAGE_A").as_deref()
            == Some(std::ffi::OsStr::new("1"))
}

pub(crate) fn specifications() -> Vec<ToolSpec> {
    let id = json!({"type":"string","minLength":1,"maxLength":160});
    let message = json!({"type":"string","minLength":1,"maxLength":12000});
    let notify = json!({"type":"boolean","default":false});
    [
        ("list_threads", "List authorized, explicitly registered projects and their accessible top-level desktop Thread identities. This read does not start or resume anything. Use next_after if the result is incomplete.",
            json!({"after":id.clone(),"workspaces_after":id.clone(),"limit":{"type":"integer","minimum":1,"maximum":50}}), json!([])),
        ("read_thread", "Read a registered Thread without starting it. Omit dispatch_id for status, your latest dispatch result, and up to three recent completed assistant replies (newest first, bounded excerpts). Specify dispatch_id to inspect only your own matching dispatch. Reading your own Thread also shows passive peer messages.",
            json!({"thread_id":id.clone(),"dispatch_id":id.clone()}), json!(["thread_id"])),
        ("create_thread", "Create an independent Desktop Thread with a new history in an existing absolute directory, and request to run the supplied task. Unregistered folders require a human registration decision in Desktop. No source permissions or prior history are inherited. Returns a durable dispatch identity, not evidence the target has already started.",
            json!({"cwd":{"type":"string","minLength":1},"message":message.clone(),"notify_on_complete":notify.clone()}), json!(["cwd","message"])),
        ("message_thread", "Send to another authorized top-level Desktop Thread. wake:false leaves a message without starting work; wake:true requests a separate Turn on the target's normal history when it can run, without interrupting another Turn. A bounded chain allows follow-up questions; at the depth limit, leave a non-waking message or finish. Optional notify_on_complete is a one-time result notification, not a new task.",
            json!({"thread_id":id,"message":message,"wake":{"type":"boolean"},"notify_on_complete":notify}), json!(["thread_id","message","wake"])),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        ToolSpec::new(name, description, json!({
            "type":"object","properties":properties,"required":required,"additionalProperties":false
        })).with_execution_kind(ToolExecutionKind::Coordination)
    })
    .collect()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ListArguments {
    after: Option<String>,
    workspaces_after: Option<String>,
    limit: Option<usize>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReadArguments {
    thread_id: String,
    dispatch_id: Option<String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArguments {
    cwd: PathBuf,
    message: String,
    #[serde(default)]
    notify_on_complete: bool,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MessageArguments {
    thread_id: String,
    message: String,
    wake: bool,
    #[serde(default)]
    notify_on_complete: bool,
}

#[derive(Clone)]
pub(crate) struct CallIdentity {
    source: String,
    session: String,
    turn: u64,
    step: u64,
    call: u64,
    id: String,
    parent_dispatch: Option<String>,
}

impl CallIdentity {
    fn from_context(context: &ToolCallContext<'_>) -> Self {
        use std::fmt::Write as _;
        let source = context.identity.thread_id().as_str().to_owned();
        let identity = format!(
            "{}:{}:{}:{}",
            source,
            context.identity.session_id().as_str(),
            context.turn_id.value(),
            context.call_id.value()
        );
        let digest = ring::digest::digest(&ring::digest::SHA256, identity.as_bytes());
        let mut id = String::from("peer-");
        for byte in digest.as_ref().iter().take(20) {
            write!(&mut id, "{byte:02x}").expect("string allocation");
        }
        Self {
            source,
            session: context.identity.session_id().as_str().to_owned(),
            turn: context.turn_id.value(),
            step: context.step_id.value(),
            call: context.call_id.value(),
            id,
            parent_dispatch: context.peer_dispatch_id().map(str::to_owned),
        }
    }
}

pub(crate) fn bounded_summary(text: &str) -> String {
    let mut end = text.len().min(4096);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}

pub(crate) fn failed(code: &'static str) -> ToolResult {
    let mut body = json!({"error":{"code":code},"accepted":false});
    if code == "peer_causal_depth_exceeded" {
        body["error"]["suggestion"] =
            "Use wake:false to leave a message, or finish this Turn.".into();
    }
    ToolResult::failure(body.to_string())
}

fn output(result: Result<Value, &'static str>) -> ToolResult {
    match result {
        Ok(body) => ToolResult::success(body.to_string()),
        Err(code) => failed(code),
    }
}

const MAX_REGISTERED_ROOTS: usize = 1024;
const MAX_DIRECTORY_BYTES: usize = 8 * 1024;

#[derive(Clone, Default)]
struct WorkspaceRevision {
    revision: u64,
    roots: Option<Vec<(PathBuf, String)>>,
}

#[derive(Clone, Default)]
pub(crate) struct DesktopPeerGrants(Arc<RwLock<WorkspaceRevision>>);

impl DesktopPeerGrants {
    /// A fresh connection has no authority. Only a trusted, opted-in Desktop
    /// control bridge publishes the explicitly registered roots on that route.
    pub(crate) fn enable(
        &self,
        revision: u64,
        roots: Vec<PeerWorkspaceRoot>,
    ) -> Result<(), &'static str> {
        if roots.len() > MAX_REGISTERED_ROOTS {
            return Err("peer_workspace_limit");
        }
        let mut canonical = Vec::with_capacity(roots.len());
        for root in roots {
            if !valid_id(&root.project_id) || root.repo.len() > MAX_DIRECTORY_BYTES {
                return Err("invalid_peer_workspace");
            }
            let raw = Path::new(&root.repo);
            if !raw.is_absolute() {
                return Err("invalid_peer_workspace");
            }
            let Ok(repository) = parse_repository(raw) else {
                // A missing/offline registered directory is not a grant. It
                // does not make all the other valid projects unavailable.
                continue;
            };
            if !same_registered_path(repository.root(), raw) {
                continue; // Never republish a replaced symlink/junction as a new root.
            }
            if canonical
                .iter()
                .any(|(path, id)| path == repository.root() || id == &root.project_id)
            {
                return Err("duplicate_peer_workspace");
            }
            canonical.push((repository.root().to_owned(), root.project_id));
        }
        canonical.sort_unstable_by(|left, right| {
            right
                .0
                .components()
                .count()
                .cmp(&left.0.components().count())
                .then_with(|| left.0.cmp(&right.0))
        });
        self.set(revision, Some(canonical))
    }

    pub(crate) fn disable(&self, revision: u64) -> Result<(), &'static str> {
        self.set(revision, None)
    }

    fn set(
        &self,
        revision: u64,
        roots: Option<Vec<(PathBuf, String)>>,
    ) -> Result<(), &'static str> {
        let mut written = self.0.write().map_err(|_| "peer_authority_unavailable")?;
        if revision <= written.revision {
            return Err("stale_peer_workspace_revision");
        }
        *written = WorkspaceRevision { revision, roots };
        Ok(())
    }

    pub(crate) fn enabled(&self) -> bool {
        self.0
            .read()
            .is_ok_and(|published| published.roots.is_some())
    }

    /// Preserve the actual working directory and choose its closest registered
    /// project only for entitlement and presentation. Recheck the canonical
    /// root before returning it instead of accepting symlink or string prefixes.
    pub(crate) fn project_for(
        &self,
        path: &Path,
    ) -> Result<(RepositoryBinding, String), &'static str> {
        let published = self.0.read().map_err(|_| "peer_authority_unavailable")?;
        let roots = published.roots.as_ref().ok_or("peer_threads_disabled")?;
        let cwd = parse_repository(path)?;
        let (registered, project_id) = roots
            .iter()
            .find(|(root, _)| cwd.root().starts_with(root))
            .ok_or("peer_workspace_unregistered")?;
        if parse_repository(registered)?.root() != registered {
            return Err("peer_workspace_changed");
        }
        Ok((cwd, project_id.clone()))
    }

    pub(crate) fn revision(&self) -> Result<u64, &'static str> {
        let revision = self.0.read().map_err(|_| "peer_authority_unavailable")?;
        revision.roots.as_ref().ok_or("peer_threads_disabled")?;
        Ok(revision.revision)
    }

    pub(crate) fn roots(&self) -> Result<Vec<(PathBuf, String)>, &'static str> {
        self.0
            .read()
            .map_err(|_| "peer_authority_unavailable")?
            .roots
            .clone()
            .ok_or("peer_threads_disabled")
    }
}

pub(crate) fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 160
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

fn same_registered_path(actual: &Path, stored: &Path) -> bool {
    #[cfg(windows)]
    return dunce::simplified(actual) == dunce::simplified(stored);
    #[cfg(not(windows))]
    return actual == stored;
}

fn parse_repository(path: &Path) -> Result<RepositoryBinding, &'static str> {
    if !path.is_absolute() || path.as_os_str().as_encoded_bytes().len() > MAX_DIRECTORY_BYTES {
        return Err("invalid_peer_workspace");
    }
    RepositoryBinding::new(path).map_err(|_| "peer_workspace_unavailable")
}

use crate::peer_thread_desktop::DesktopRequests;
use crate::peer_thread_journal::{
    Dispatch, DispatchKind, DispatchState, Journal, Record, RouteStatus, SuspendReason, TargetTurn,
    TerminalResult, TerminalStatus,
};
use clew::app_server_client::wire::{PeerThreadLiveState, PeerThreadRouteStatus};
use clew::{
    ConversationCatalog, JsonlThreadStore, ThreadDisplayEntry, ThreadPermissionStore, ToolFuture,
    desktop_catalog, is_thread_occupied, local_data_root::LocalDataRoot,
};
use tokio::sync::mpsc;

#[derive(Clone)]
pub(crate) struct PeerThreadControl {
    data: LocalDataRoot,
    current_repository: PathBuf,
    config_path: PathBuf,
    grants: DesktopPeerGrants,
    signals: mpsc::Sender<Value>,
    desktop: DesktopRequests,
    production: bool,
    launch: Arc<Mutex<Option<String>>>,
}

impl PeerThreadControl {
    pub(crate) fn is_desktop_host(&self) -> bool {
        self.production
    }

    pub(crate) fn new(
        data: LocalDataRoot,
        repository: PathBuf,
        config_path: PathBuf,
        production: bool,
    ) -> (Self, mpsc::Receiver<Value>) {
        let (signals, received) = mpsc::channel(64);
        (
            Self {
                data,
                current_repository: repository,
                config_path,
                grants: DesktopPeerGrants::default(),
                desktop: DesktopRequests::new(signals.clone()),
                signals,
                production,
                launch: Arc::default(),
            },
            received,
        )
    }

    fn journal(&self) -> Result<Journal, &'static str> {
        Journal::open(self.data.path()).map_err(|error| error.code())
    }

    pub(crate) fn enable(
        &self,
        revision: u64,
        roots: Vec<PeerWorkspaceRoot>,
        launch_id: Option<String>,
    ) -> Result<(), &'static str> {
        if self.production {
            let launch_id = launch_id
                .filter(|id| valid_id(id))
                .ok_or("invalid_peer_desktop_launch")?;
            let mut bound = self
                .launch
                .lock()
                .map_err(|_| "peer_authority_unavailable")?;
            if let Some(bound) = bound.as_ref() {
                if bound != &launch_id {
                    return Err("peer_desktop_launch_mismatch");
                }
            } else {
                repeat_if_journal_busy(|| {
                    self.journal()?
                        .activate_launch(&launch_id)
                        .map_err(|e| e.code())
                })?;
                *bound = Some(launch_id);
            }
        }
        self.grants.enable(revision, roots)
    }

    fn launch_id(&self) -> Result<Option<String>, &'static str> {
        self.launch
            .lock()
            .map(|id| id.clone())
            .map_err(|_| "peer_authority_unavailable")
    }

    pub(crate) fn disable(&self, revision: u64) -> Result<(), &'static str> {
        let was_enabled = self.enabled();
        self.grants.disable(revision)?;
        self.desktop.clear();
        // Stop publishing/reclaiming work; accepted data remains readable after a
        // deliberate re-enable without treating old accepts as fresh activation.
        if was_enabled {
            repeat_if_journal_busy(|| {
                self.journal()?
                    .suspend_all(SuspendReason::Disabled)
                    .map_err(|e| e.code())
            })?;
        }
        Ok(())
    }

    pub(crate) fn enabled(&self) -> bool {
        self.grants.enabled()
    }

    fn authorized_workspace(
        &self,
        path: &Path,
    ) -> Result<(RepositoryBinding, String), &'static str> {
        let (workspace, id) = self.grants.project_for(path)?;
        let data = self
            .data
            .path()
            .canonicalize()
            .map_err(|_| "peer_workspace_unavailable")?;
        if workspace.root().starts_with(&data) || data.starts_with(workspace.root()) {
            return Err("peer_workspace_owns_application_data");
        }
        Ok((workspace, id))
    }

    pub(crate) fn current_project_is_registered(&self) -> bool {
        self.authorized_workspace(&self.current_repository).is_ok()
    }

    fn root_thread(&self, id: &str) -> Result<(PathBuf, RepositoryBinding), &'static str> {
        if !valid_id(id) {
            return Err("invalid_peer_thread_id");
        }
        let thread = desktop_catalog::resolve_peer_thread(&self.data, id)
            .map_err(|_| "peer_thread_unavailable")?;
        self.authorized_workspace(thread.1.root())?;
        Ok(thread)
    }

    fn signal_wake(&self, id: &str, thread: &str, repo: &Path) -> bool {
        self.signals.try_send(json!({
            "type":"peer_thread_wake", "dispatch_id":id, "target_thread_id":thread, "target_repo":repo
        })).is_ok()
    }

    pub(crate) fn statuses_reply(
        &self,
        id: &str,
        states: Vec<PeerThreadLiveState>,
    ) -> Result<Value, &'static str> {
        self.grants.revision()?;
        self.desktop.reply_statuses(id, states)
    }

    pub(crate) fn workspace_decision(
        &self,
        source: &str,
        id: &str,
        approve: bool,
    ) -> Result<Value, &'static str> {
        if !self.production {
            return Err("desktop_peer_bridge_unavailable");
        }
        if approve && self.root_thread(source)?.1.root() != self.current_repository {
            return Err("peer_source_unavailable");
        }
        self.desktop
            .decide_workspace(source, id, approve, self.grants.revision()?, |path| {
                parse_repository(path).is_ok_and(|binding| binding.root() == path)
            })
    }

    pub(crate) fn workspace_registered(
        &self,
        source: &str,
        id: &str,
        revision: u64,
    ) -> Result<Value, &'static str> {
        if !self.production || self.grants.revision()? != revision {
            return Err("peer_workspace_approval_stale");
        }
        self.desktop
            .confirm_workspace(source, id, revision, |path| {
                self.grants
                    .roots()
                    .is_ok_and(|roots| roots.iter().any(|(root, _)| root == path))
                    && self
                        .authorized_workspace(path)
                        .is_ok_and(|(binding, _)| binding.root() == path)
            })
    }

    /// A routed event is a hint, not proof of eligibility. Offer only the
    /// current resumable FIFO head of this exact target.
    pub(crate) fn offer(
        &self,
        target: &str,
        signal: Option<&str>,
    ) -> Result<Option<String>, &'static str> {
        let bound = self.root_thread(target)?;
        if bound.1.root() != self.current_repository {
            return Err("peer_target_unavailable");
        }
        let journal = self.journal()?;
        if let Some(launch) = self.launch_id()?
            && !journal.is_current_launch(&launch).map_err(|e| e.code())?
        {
            return Err("peer_desktop_launch_mismatch");
        }
        if let Some(id) = signal {
            if !valid_id(id) {
                return Err("invalid_peer_arguments");
            }
            journal
                .get_for_target(target, id)
                .map_err(|error| error.code())?;
        }
        let head = journal
            .pending_for_target(target)
            .map_err(|error| error.code())?
            .into_iter()
            .find(|record| {
                record.target_ready
                    && record.dispatch.wake
                    && record.suspended.is_none()
                    && matches!(record.state, DispatchState::Queued)
            });
        let Some(head) = head else {
            return Ok(None);
        };
        if head.dispatch.target_repo != self.current_repository {
            return Err("peer_target_unavailable");
        }
        Ok(Some(head.dispatch.id))
    }

    pub(crate) fn record_route(
        &self,
        source: &str,
        dispatch_id: &str,
        status: PeerThreadRouteStatus,
    ) -> Result<Value, &'static str> {
        if !valid_id(dispatch_id) {
            return Err("invalid_peer_arguments");
        }
        self.root_thread(source)?;
        let journal = self.journal()?;
        let result = journal
            .read_authorized(source, dispatch_id)
            .map_err(|error| error.code())?;
        let level = match status {
            PeerThreadRouteStatus::Offered => RouteStatus::Offered,
            PeerThreadRouteStatus::InUseElsewhere => RouteStatus::InUseElsewhere,
            PeerThreadRouteStatus::Capacity => RouteStatus::Capacity,
            PeerThreadRouteStatus::TargetUnavailable => RouteStatus::TargetUnavailable,
            PeerThreadRouteStatus::AuthorityRevoked => RouteStatus::AuthorityRevoked,
        };
        journal
            .record_route_status(&result.dispatch.target_thread_id, dispatch_id, level)
            .map_err(|e| e.code())?;
        Ok(json!({"recorded":true}))
    }

    pub(crate) fn claim(
        &self,
        id: &str,
        target: &str,
        session: &str,
        turn: u64,
    ) -> Result<(clew::collaboration_input::PeerThreadInput, TargetTurn), &'static str> {
        let head = self.offer(target, Some(id))?;
        if head.as_deref() != Some(id) {
            return Err("peer_dispatch_not_next");
        }
        let journal = self.journal()?;
        repeat_if_journal_busy(|| {
            journal
                .reconcile_writer(target, session)
                .map_err(|error| error.code())
        })?;
        let target = TargetTurn {
            thread_id: target.to_owned(),
            session_id: session.to_owned(),
            turn_id: turn,
        };
        let available = journal
            .get_for_target(&target.thread_id, id)
            .map_err(|error| error.code())?;
        let dispatch = available.dispatch;
        self.authorized_workspace(&dispatch.source_workspace)?;
        self.authorized_workspace(&dispatch.target_repo)?;
        let input = clew::collaboration_input::PeerThreadInput::new(
            dispatch.id,
            dispatch.source_thread_id,
            dispatch.source_title,
            dispatch.source_workspace.to_string_lossy().into_owned(),
            dispatch.body,
            dispatch.kind == DispatchKind::Result,
        )
        .map_err(|_| "peer_input_invalid")?;
        repeat_if_journal_busy(|| {
            journal
                .claim_exact_next(&target, id)
                .map_err(|error| error.code())
        })?;
        Ok((input, target))
    }

    pub(crate) fn complete(
        &self,
        id: &str,
        target: &TargetTurn,
        result: TerminalResult,
    ) -> Result<(), &'static str> {
        let completed = repeat_if_journal_busy(|| {
            self.journal()?
                .finish(id, target, result.clone())
                .map_err(|error| error.code())
        })?;
        if completed.dispatch.notify_on_complete && self.enabled() {
            let result_id = format!("peer-result-{id}");
            let origin = &completed.dispatch.source_thread_id;
            if let Ok(record) = repeat_if_journal_busy(|| {
                self.journal()?
                    .get_for_target(origin, &result_id)
                    .map_err(|e| e.code())
            }) && record.suspended.is_none()
                && matches!(record.state, DispatchState::Queued)
                && self
                    .authorized_workspace(&record.dispatch.target_repo)
                    .is_ok()
            {
                self.signal_wake(&result_id, origin, &record.dispatch.target_repo);
            }
        }
        Ok(())
    }

    pub(crate) fn suspend(&self, thread: &str, reason: SuspendReason) -> Result<(), &'static str> {
        if self.enabled() {
            repeat_if_journal_busy(|| {
                self.journal()?
                    .suspend_thread(thread, reason)
                    .map_err(|e| e.code())
            })?;
        }
        Ok(())
    }

    pub(crate) fn prepare_tool(
        &self,
        name: &str,
        args: &str,
        context: &ToolCallContext<'_>,
        cancellation: TurnCancellation,
    ) -> ToolFuture {
        let identity = CallIdentity::from_context(context);
        let route = self.clone();
        let arguments = args.to_owned();
        let name = name.to_owned();
        Box::pin(async move {
            if cancellation.is_cancelled() {
                return failed("peer_dispatch_cancelled");
            }
            let approved = if route.production && name == "create_thread" {
                match route
                    .approve_workspace_if_needed(&identity, &arguments, &cancellation)
                    .await
                {
                    Ok(binding) => binding,
                    Err(code) => return failed(code),
                }
            } else {
                None
            };
            let states = if route.production
                && route.enabled()
                && matches!(name.as_str(), "list_threads" | "read_thread")
            {
                let target = (name == "read_thread")
                    .then(|| serde_json::from_str::<ReadArguments>(&arguments).ok())
                    .flatten()
                    .filter(|args| args.dispatch_id.is_none() && valid_id(&args.thread_id))
                    .filter(|args| route.root_thread(&args.thread_id).is_ok())
                    .map(|args| args.thread_id);
                tokio::select! {
                    _ = cancellation.cancelled() => return failed("peer_dispatch_cancelled"),
                    value = route.desktop.query_statuses(target.as_deref()) => value,
                }
            } else {
                BTreeMap::new()
            };
            match tokio::task::spawn_blocking(move || {
                output(route.perform_tool(
                    &name,
                    &arguments,
                    &identity,
                    &cancellation,
                    &states,
                    approved.as_deref(),
                ))
            })
            .await
            {
                Ok(result) => result,
                Err(_) => failed("peer_control_unavailable"),
            }
        })
    }

    async fn approve_workspace_if_needed(
        &self,
        identity: &CallIdentity,
        args: &str,
        cancellation: &TurnCancellation,
    ) -> Result<Option<PathBuf>, &'static str> {
        if args.len() > 48 * 1024 {
            return Err("invalid_peer_arguments");
        }
        let args: CreateArguments =
            serde_json::from_str(args).map_err(|_| "invalid_peer_arguments")?;
        validate_dispatch_body(&args.message)?;
        match self.authorized_workspace(&args.cwd) {
            Ok((binding, _)) => return Ok(Some(binding.root().to_owned())),
            Err("peer_workspace_unregistered") => {}
            Err(error) => return Err(error),
        }
        // Check genuine source first; an unbound client cannot trigger a card.
        let source = self.root_thread(&identity.source)?;
        if source.1.root() != self.current_repository {
            return Err("peer_source_unavailable");
        }
        let destination = parse_repository(&args.cwd)?;
        let host_data = self
            .data
            .path()
            .canonicalize()
            .map_err(|_| "peer_workspace_unavailable")?;
        if host_data.starts_with(destination.root()) || destination.root().starts_with(&host_data) {
            return Err("peer_workspace_unavailable");
        }
        self.desktop
            .workspace(
                &identity.id,
                &identity.source,
                destination.root(),
                cancellation,
            )
            .await?;
        let (current, _) = self.authorized_workspace(&args.cwd)?;
        if current.root() != destination.root() {
            return Err("peer_workspace_changed");
        }
        Ok(Some(destination.root().to_owned()))
    }

    fn perform_tool(
        &self,
        name: &str,
        args: &str,
        identity: &CallIdentity,
        cancellation: &TurnCancellation,
        states: &BTreeMap<String, PeerThreadLiveState>,
        approved: Option<&Path>,
    ) -> Result<Value, &'static str> {
        if args.len() > 48 * 1024 {
            return Err("invalid_peer_arguments");
        }
        if cancellation.is_cancelled() {
            return Err("peer_dispatch_cancelled");
        }
        self.authorized_workspace(&self.current_repository)?;
        let source = self.root_thread(&identity.source)?;
        if source.1.root() != self.current_repository {
            return Err("peer_source_unavailable");
        }
        let parse = |_| "invalid_peer_arguments";
        match name {
            "list_threads" => {
                let args: ListArguments = serde_json::from_str(args).map_err(parse)?;
                let limit = args.limit.unwrap_or(20);
                if !(1..=50).contains(&limit)
                    || args.after.as_ref().is_some_and(|id| !valid_id(id))
                    || args
                        .workspaces_after
                        .as_ref()
                        .is_some_and(|id| !valid_id(id))
                {
                    return Err("invalid_peer_arguments");
                }
                let mut roots = self.grants.roots()?;
                let (mut threads, more) = desktop_catalog::list_peer_threads(
                    &self.data,
                    &roots
                        .iter()
                        .map(|(repo, _)| repo.clone())
                        .collect::<Vec<_>>(),
                    args.after.as_deref(),
                    limit,
                )
                .map_err(|_| "peer_catalog_unavailable")?;
                for thread in &mut threads {
                    if let Some(status) = states.get(&thread.thread_id) {
                        thread.status = status.state.as_str();
                    }
                }
                let next = if more {
                    threads.last().map(|entry| entry.thread_id.clone())
                } else {
                    None
                };
                roots.sort_unstable_by(|a, b| a.1.cmp(&b.1));
                if let Some(cursor) = args.workspaces_after {
                    roots.retain(|(_, id)| id > &cursor);
                }
                let next_workspace = (roots.len() > limit).then(|| roots[limit - 1].1.clone());
                Ok(
                    json!({"threads":threads,"next_after":next,"next_workspaces_after":next_workspace,
                    "registered_workspaces":roots.into_iter().take(limit)
                        .map(|(repo,id)| json!({"repo":repo,"project_id":id})).collect::<Vec<_>>() }),
                )
            }
            "read_thread" => {
                let args: ReadArguments = serde_json::from_str(args).map_err(parse)?;
                let target = self.root_thread(&args.thread_id)?;
                let journal = self.journal()?;
                let record = if let Some(id) = args.dispatch_id.as_deref() {
                    if !valid_id(id) {
                        return Err("invalid_peer_arguments");
                    }
                    let read = journal
                        .read_authorized(&identity.source, id)
                        .map_err(|error| error.code())?;
                    if read.dispatch.target_thread_id != args.thread_id {
                        return Err("peer_dispatch_unavailable");
                    }
                    Some(read)
                } else {
                    journal
                        .latest_for_source(&identity.source, &args.thread_id)
                        .map_err(|error| error.code())?
                };
                let status = if let Some(status) = states.get(&args.thread_id) {
                    status.state.as_str()
                } else if is_thread_occupied(&target.0) {
                    "writer_attached"
                } else {
                    "not_loaded"
                };
                let receipts = if identity.source == args.thread_id {
                    journal.list_inbox(&identity.source).map_err(|error| error.code())?
                        .into_iter().filter(|record| !record.dispatch.wake)
                        .take(12)
                        .map(|record| json!({"dispatch_id":record.dispatch.id,"source_thread_id":record.dispatch.source_thread_id,
                            "message":record.dispatch.body})).collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                let (recent_replies, recent_replies_state) = if args.dispatch_id.is_some() {
                    (Vec::new(), "not_requested")
                } else if let Some(replies) = recent_completed_replies(
                    &args.thread_id,
                    &target,
                    states
                        .get(&args.thread_id)
                        .and_then(|state| state.committed_bytes),
                ) {
                    (replies, "available")
                } else {
                    (Vec::new(), "unavailable")
                };
                // A lengthy read can overlap with Stop, toggle-off or a change
                // in registration. Do not publish data under stale approval.
                if cancellation.is_cancelled() {
                    return Err("peer_dispatch_cancelled");
                }
                self.authorized_workspace(&self.current_repository)?;
                self.authorized_workspace(target.1.root())?;
                Ok(
                    json!({"thread_id":args.thread_id,"status":status,"title":desktop_catalog::peer_title(&target.0),
                    "dispatch":record.as_ref().map(public_dispatch),"passive_inbox":receipts,
                    "recent_replies":recent_replies,"recent_replies_state":recent_replies_state}),
                )
            }
            "create_thread" => {
                let args: CreateArguments = serde_json::from_str(args).map_err(parse)?;
                let (destination, _) = self.authorized_workspace(&args.cwd)?;
                if approved.is_some_and(|path| destination.root() != path) {
                    return Err("peer_workspace_changed");
                }
                let target = format!("thread-{}", identity.id);
                self.dispatch(
                    identity,
                    &source.0,
                    target,
                    destination,
                    args.message,
                    true,
                    args.notify_on_complete,
                    DispatchKind::Create,
                    cancellation,
                )
            }
            "message_thread" => {
                let args: MessageArguments = serde_json::from_str(args).map_err(parse)?;
                let destination = self.root_thread(&args.thread_id)?;
                self.dispatch(
                    identity,
                    &source.0,
                    args.thread_id,
                    destination.1,
                    args.message,
                    args.wake,
                    args.notify_on_complete,
                    DispatchKind::Message,
                    cancellation,
                )
            }
            _ => Err("unknown_peer_tool"),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch(
        &self,
        identity: &CallIdentity,
        source_path: &Path,
        target: String,
        repo: RepositoryBinding,
        body: String,
        wake: bool,
        notify: bool,
        kind: DispatchKind,
        cancellation: &TurnCancellation,
    ) -> Result<Value, &'static str> {
        validate_dispatch_body(&body)?;
        if notify && !wake {
            return Err("peer_notify_requires_wake");
        }
        if cancellation.is_cancelled() {
            return Err("peer_dispatch_cancelled");
        }
        self.authorized_workspace(repo.root())?;
        let journal = self.journal()?;
        let launch = self.launch_id()?;
        let revision = self.grants.revision()?;
        let live = || !cancellation.is_cancelled() && self.grants.revision() == Ok(revision);
        let new = kind == DispatchKind::Create;
        let mut record = journal
            .enqueue_live(
                Dispatch {
                    id: identity.id.clone(),
                    source_thread_id: identity.source.clone(),
                    source_session_id: identity.session.clone(),
                    source_turn_id: identity.turn,
                    source_call_id: identity.call,
                    source_title: desktop_catalog::peer_title(source_path).unwrap_or_default(),
                    source_workspace: self.current_repository.clone(),
                    target_thread_id: target.clone(),
                    target_repo: repo.root().to_owned(),
                    body,
                    wake,
                    notify_on_complete: notify,
                    parent_id: identity.parent_dispatch.clone(),
                    kind,
                },
                launch.as_deref(),
                live,
            )
            .map_err(|error| error.code())?;
        if new && !record.target_ready && record.suspended.is_none() {
            self.authorized_workspace(repo.root())?;
            if !live() {
                return Ok(public_dispatch(&record));
            }
            let catalog = ConversationCatalog::with_data_root(&self.data, repo.clone())
                .map_err(|_| "peer_catalog_unavailable")?;
            match catalog.create(&target) {
                Ok(store) => {
                    crate::model_runtime::initialize_new_root_permission_mode(
                        &store,
                        &self.data,
                        &self.config_path,
                    )
                    .map_err(|_| "peer_creation_permission_unavailable")?;
                }
                Err(_) => {
                    // A response lost after creation may be retried with its
                    // exact identity. Never open a second writer to repair an
                    // ambiguous or partially created Thread.
                    let path = desktop_catalog::selected_path(&self.data, &repo, &target)
                        .map_err(|_| "peer_creation_outcome_unknown")?;
                    if ThreadPermissionStore::observe_saved(&path, &repo, &target).is_err() {
                        return Err("peer_creation_outcome_unknown");
                    }
                }
            }
            record = journal
                .mark_target_ready_live(&identity.id, &target, repo.root(), launch.as_deref(), live)
                .map_err(|error| error.code())?;
        }
        let mut receipt = public_dispatch(&record);
        if record.target_ready {
            let _ = self.signals.try_send(json!({
                "type":"peer_thread_dispatched","dispatch_id":identity.id,"call_id":identity.call.to_string(),
                "thread":identity.source,"session":identity.session,"turn":identity.turn,"step":identity.step,
                "target_thread_id":target,"target_repo":repo.root(),"created":new,
            }));
        }
        if !wake && record.suspended.is_none() && live() {
            let _ = self.signals.try_send(json!({
                "type":"peer_thread_passive","target_thread_id":target,"target_repo":repo.root(),
            }));
        }
        if wake
            && record.target_ready
            && record.suspended.is_none()
            && matches!(record.state, DispatchState::Queued)
            && live()
        {
            receipt["wake_signaled"] = self.signal_wake(&identity.id, &target, repo.root()).into();
        }
        Ok(receipt)
    }
}

fn recent_completed_replies(
    id: &str,
    target: &(PathBuf, RepositoryBinding),
    writer_boundary: Option<u64>,
) -> Option<Vec<Value>> {
    let (path, repository) = target;
    // Use the same no-writer, non-repairing effective history as the Desktop.
    // The final-answer anchor excludes interrupted turns, intermediate assistant
    // text, and superseded history, rather than guessing from rendered text.
    let snapshot = JsonlThreadStore::read_committed_display_snapshot(path, writer_boundary).ok()?;
    if snapshot.thread_id != id
        || &snapshot.repository != repository
        || snapshot.subagent_origin.is_some()
    {
        return None;
    }
    Some(
        snapshot
            .actions
            .iter()
            .rev()
            .filter(|action| action.fork_cutoff.is_some())
            .filter_map(|action| {
                let ThreadDisplayEntry::AssistantMessage {
                    content,
                    delivered: true,
                } = snapshot.entries.get(action.entry_index)?
                else {
                    return None;
                };
                if content.is_empty() {
                    return None;
                }
                let text = bounded_summary(content);
                Some(json!({"truncated": text.len() < content.len(), "text":text}))
            })
            .take(3)
            .collect(),
    )
}

// Short contention around one local durable write must not be silently
// converted into a definitive Stop/disable receipt.
fn repeat_if_journal_busy<T>(
    mut run: impl FnMut() -> Result<T, &'static str>,
) -> Result<T, &'static str> {
    for _ in 0..5 {
        match run() {
            Err("peer_journal_busy") => std::thread::sleep(std::time::Duration::from_millis(8)),
            other => return other,
        }
    }
    run()
}

fn validate_dispatch_body(body: &str) -> Result<(), &'static str> {
    if body.trim().is_empty() || body.len() > 12000 || body.contains('\0') {
        return Err("invalid_peer_arguments");
    }
    Ok(())
}

pub(crate) fn tool_navigation(output: &str) -> Option<Value> {
    let output: Value = serde_json::from_str(output).ok()?;
    match output["status"].as_str()? {
        "queued" | "stored_no_wake" | "suspended" | "admitted_to_writer" | "outcome_unknown"
        | "terminal" => {}
        _ => return None,
    }
    let dispatch = output["dispatch_id"].as_str()?;
    let target = output["thread_id"].as_str()?;
    let repo = output["target_repo"].as_str()?;
    if !dispatch.starts_with("peer-")
        || !valid_id(dispatch)
        || !valid_id(target)
        || repo.len() > MAX_DIRECTORY_BYTES
        || !Path::new(repo).is_absolute()
    {
        return None;
    }
    Some(json!({"threadId":target,"repo":repo,"dispatchId":dispatch}))
}

fn public_dispatch(record: &Record) -> Value {
    let (status, result) = match &record.state {
        DispatchState::Queued => (
            if !record.target_ready {
                "creation_pending"
            } else if record.suspended.is_some() {
                "suspended"
            } else if record.dispatch.wake {
                "queued"
            } else {
                "stored_no_wake"
            },
            None,
        ),
        DispatchState::Claimed { .. } => ("admitted_to_writer", None),
        DispatchState::Unknown { .. } => ("outcome_unknown", None),
        DispatchState::Terminal { result, .. } => (
            "terminal",
            Some(json!({
                "status":match result.status {
                    TerminalStatus::Completed => "completed", TerminalStatus::Failed => "failed", TerminalStatus::Cancelled => "cancelled",
                },
                "summary":result.summary,
            })),
        ),
    };
    json!({"thread_id":record.dispatch.target_thread_id,"dispatch_id":record.dispatch.id,
        "target_repo":record.dispatch.target_repo,
        "status":status,"route_status":record.route_status,"result":result})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_workspace_grants_do_not_promote_discovery_and_resist_stale_enable() {
        let tmp = tempfile::tempdir().unwrap();
        let canonical = tmp.path().canonicalize().unwrap();
        let main = canonical.join("project");
        let inner = main.join("nested");
        let unregistered = canonical.join("project-similar");
        for directory in [&inner, &unregistered] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let grant = DesktopPeerGrants::default();
        assert!(!grant.enabled());
        let registered = |id: &str, repo: &Path| PeerWorkspaceRoot {
            project_id: id.into(),
            repo: repo.to_str().unwrap().into(),
        };
        grant
            .enable(
                2,
                vec![registered("base", &main), registered("nested", &inner)],
            )
            .unwrap();
        let (path, project) = grant.project_for(&inner).unwrap();
        assert_eq!(project, "nested");
        assert_eq!(path.root(), inner.canonicalize().unwrap());
        assert_eq!(
            grant.project_for(&unregistered).err(),
            Some("peer_workspace_unregistered")
        );
        grant.disable(3).unwrap();
        assert_eq!(
            grant.enable(2, vec![registered("base", &main)]),
            Err("stale_peer_workspace_revision")
        );
        assert_eq!(
            grant.project_for(&inner).err(),
            Some("peer_threads_disabled")
        );
    }

    #[test]
    fn broad_registration_never_makes_the_application_data_a_peer_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let parent = tmp.path().canonicalize().unwrap();
        let data = parent.join(".clew");
        let repository = parent.join("workspace");
        std::fs::create_dir_all(data.join("nested")).unwrap();
        std::fs::create_dir_all(&repository).unwrap();
        let (control, _) = PeerThreadControl::new(
            LocalDataRoot::new(data.clone()),
            repository.clone(),
            data.join("config.json"),
            false,
        );
        control
            .enable(
                1,
                vec![PeerWorkspaceRoot {
                    project_id: "parent".into(),
                    repo: parent.to_str().unwrap().into(),
                }],
                None,
            )
            .unwrap();
        assert!(control.authorized_workspace(&repository).is_ok());
        for path in [&parent, &data, &data.join("nested")] {
            assert_eq!(
                control.authorized_workspace(path).err(),
                Some("peer_workspace_owns_application_data")
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn registered_directory_alias_cannot_escape_its_root() {
        let tmp = tempfile::tempdir().unwrap();
        let canonical = tmp.path().canonicalize().unwrap();
        let root = canonical.join("root");
        let outside = canonical.join("outside");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        let alias = root.join("alias");
        std::os::unix::fs::symlink(&outside, &alias).unwrap();
        let grant = DesktopPeerGrants::default();
        grant
            .enable(
                1,
                vec![PeerWorkspaceRoot {
                    project_id: "project".into(),
                    repo: root.to_str().unwrap().into(),
                }],
            )
            .unwrap();
        assert_eq!(
            grant.project_for(&alias).err(),
            Some("peer_workspace_unregistered")
        );
    }
}
