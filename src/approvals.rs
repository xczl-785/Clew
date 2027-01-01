//! Host-owned approval requests and single-use execution admission.

pub mod model_reviewer;
pub mod receipt;
pub use receipt::{ApprovalSource, Receipt};
#[cfg(test)]
mod tests;

use crate::{TurnCancellation, tools::CommandRestriction};
use futures::future::BoxFuture;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, oneshot};

const MAX_SESSION_APPROVALS: usize = 64;
const MAX_RECENT_FAILURES: usize = 32;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalMode {
    #[default]
    Ask,
    Auto,
    FullAccess,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Decision {
    Approved,
    ApprovedForSession,
    Denied,
    Abort,
    TimedOut,
    ReviewFailed,
    /// Reviewer unavailability, timeout, malformed output or input budget require human review.
    FallbackToUser,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalError {
    InvalidTargetDirectory,
    RuleWriteFailed { message: String },
    Forbidden,
    Denied,
    Abort,
    TimedOut,
    ReviewFailed,
    Cancelled,
    Stale,
    AlreadyConsumed,
    QueueFull,
    UnknownRequest,
    WrongReviewer,
    IdentityMismatch,
    SessionClosed,
}

/// Host policy admission, separate from the eventual human or model decision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionDecision {
    Allow,
    NeedsApproval,
    /// Host-owned policy requiring human approval for this exact invocation.
    /// Unlike an ordinary review, this never uses an automated or cached grant.
    ForceAsk,
    /// Human confirmation which does not itself grant tool or resource authority.
    HumanConfirmation,
    Forbidden {
        reason: String,
    },
}

impl From<bool> for AdmissionDecision {
    fn from(needs_approval: bool) -> Self {
        if needs_approval {
            Self::NeedsApproval
        } else {
            Self::Allow
        }
    }
}

impl ApprovalError {
    pub fn decision(&self) -> Option<Decision> {
        match self {
            Self::Denied => Some(Decision::Denied),
            Self::Abort => Some(Decision::Abort),
            Self::TimedOut => Some(Decision::TimedOut),
            Self::ReviewFailed => Some(Decision::ReviewFailed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub thread_id: String,
    pub session_id: String,
    pub turn: u64,
    pub step: u64,
    pub call_id: u64,
}

/// Host-computed additional resource scope for approval presentation.
/// This is not a grant; admission still uses the original action and policy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRequestScope {
    pub readwrite: Vec<std::path::PathBuf>,
    pub network: bool,
    pub unrestricted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Action {
    tool_name: String,
    arguments: Value,
    reason: Option<String>,
    additional_permissions: bool,
    context: String,
    mcp_binding: Option<String>,
    target_directory: Option<std::path::PathBuf>,
    prepared_policy_version: Option<u64>,
    command_policy_reason: Option<String>,
    command_restriction: Option<CommandRestriction>,
    permission_scope: Option<PermissionRequestScope>,
    persistent_prefix: Option<Vec<String>>,
    policy_revision: Option<String>,
}

impl Action {
    pub fn new(
        tool_name: impl Into<String>,
        arguments: Value,
        reason: Option<String>,
        additional_permissions: bool,
    ) -> Self {
        Self {
            tool_name: tool_name.into(),
            arguments,
            reason,
            additional_permissions,
            context: String::new(),
            mcp_binding: None,
            target_directory: None,
            prepared_policy_version: None,
            command_policy_reason: None,
            command_restriction: None,
            permission_scope: None,
            persistent_prefix: None,
            policy_revision: None,
        }
    }

    pub fn tool_name(&self) -> &str {
        &self.tool_name
    }
    pub fn arguments(&self) -> &Value {
        &self.arguments
    }
    pub fn reason(&self) -> Option<&str> {
        self.reason.as_deref()
    }
    pub fn additional_permissions(&self) -> bool {
        self.additional_permissions
    }

    pub fn command_policy_reason(&self) -> Option<&str> {
        self.command_restriction
            .map(CommandRestriction::description)
            .or(self.command_policy_reason.as_deref())
    }

    pub fn with_command_policy_reason(mut self, reason: impl Into<String>) -> Self {
        self.command_policy_reason = Some(reason.into());
        self
    }

    pub(crate) fn with_command_restriction(mut self, restriction: CommandRestriction) -> Self {
        self.command_restriction = Some(restriction);
        self
    }

    pub fn persistent_prefix(&self) -> Option<&[String]> {
        self.persistent_prefix.as_deref()
    }
    pub(crate) fn with_explicit_policy(
        mut self,
        revision: String,
        prefix: Option<Vec<String>>,
    ) -> Self {
        self.policy_revision = Some(revision);
        self.persistent_prefix = prefix;
        self
    }

    pub fn permission_scope(&self) -> Option<&PermissionRequestScope> {
        self.permission_scope.as_ref()
    }

    pub fn with_permission_scope(mut self, scope: PermissionRequestScope) -> Self {
        self.permission_scope = Some(scope);
        self
    }

    pub fn with_context(mut self, context: impl Into<String>) -> Self {
        self.context = context.into();
        self
    }

    pub(crate) fn with_mcp_binding(mut self, binding: String) -> Self {
        self.mcp_binding = Some(binding);
        self
    }

    pub(crate) fn mcp_binding(&self) -> Option<&str> {
        self.mcp_binding.as_deref()
    }

    pub(crate) fn with_target_directory(mut self, target: Option<std::path::PathBuf>) -> Self {
        self.target_directory = target;
        self
    }

    pub(crate) fn target_directory(&self) -> Option<&std::path::Path> {
        self.target_directory.as_deref()
    }

    pub fn with_policy_version(mut self, version: u64) -> Self {
        self.prepared_policy_version = Some(version);
        self
    }

    pub fn context(&self) -> &str {
        &self.context
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApprovalRequest {
    pub request_id: u64,
    pub identity: Identity,
    pub action: Action,
    pub mode: ApprovalMode,
    pub version: u64,
    /// Host-owned; the UI must not offer a persistent grant for this request.
    pub forced_ask: bool,
}

pub trait ApprovalReviewer: Send + Sync {
    fn review<'a>(
        &'a self,
        request: &'a ApprovalRequest,
        cancellation: &'a TurnCancellation,
    ) -> BoxFuture<'a, Decision>;

    fn receipt(&self, _request_id: u64) -> Option<Receipt> {
        None
    }
}

#[derive(Clone)]
pub struct ApprovalBroker {
    shared: Arc<Shared>,
}

struct Shared {
    // Serializes policy management and final command admission, never status,
    // cancellation, unrelated approvals or the global state during disk IO.
    policy_io: Mutex<()>,
    state: Mutex<State>,
    changed: Notify,
}

struct State {
    mode: ApprovalMode,
    mode_store: Option<crate::ThreadPermissionStore>,
    policy_store: Option<crate::execpolicy::PolicyStore>,
    persistent_revisions: BTreeMap<u64, String>,
    version: u64,
    pending_limit: usize,
    next_request: u64,
    next_session: u64,
    pending: BTreeMap<u64, Pending>,
    sessions: BTreeMap<u64, SessionState>,
    reviewer: Option<Arc<dyn ApprovalReviewer>>,
}

struct Pending {
    request: ApprovalRequest,
    session_key: u64,
    response: oneshot::Sender<Result<Decision, ApprovalError>>,
    cancellation: TurnCancellation,
}

struct SessionState {
    cache: HashSet<[u8; 32]>,
    failures: VecDeque<(Identity, RejectedApproval)>,
    turn_reviewer: Option<Arc<dyn ApprovalReviewer>>,
}

/// Same action-local observation as the display receipt, plus the trusted
/// policy facts the model may receive. Never copies reviewer rationale into model output.
#[derive(Clone)]
pub(crate) struct RejectedApproval {
    pub(crate) receipt: Receipt,
    pub(crate) command_restriction: Option<CommandRestriction>,
    pub(crate) requires_human: bool,
}

#[derive(Clone)]
pub struct ApprovalSession {
    inner: Arc<SessionInner>,
}

struct SessionInner {
    broker: ApprovalBroker,
    key: u64,
    thread_id: String,
    session_id: String,
}

pub struct Authorization {
    session: ApprovalSession,
    identity: Identity,
    action: Action,
    mode: ApprovalMode,
    version: u64,
    decision: Decision,
    cancellation: TurnCancellation,
    consumed: bool,
    forced_ask: bool,
    cache_key: [u8; 32],
    receipt: Receipt,
}

struct PendingGuard {
    broker: ApprovalBroker,
    request_id: u64,
    review_cancellation: TurnCancellation,
}

impl Drop for PendingGuard {
    fn drop(&mut self) {
        self.review_cancellation.cancel();
        let mut state = self
            .broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.pending.remove(&self.request_id);
        state.persistent_revisions.remove(&self.request_id);
        drop(state);
        self.broker.shared.changed.notify_waiters();
    }
}

impl ApprovalBroker {
    pub fn new(mode: ApprovalMode, pending_limit: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                policy_io: Mutex::new(()),
                state: Mutex::new(State {
                    mode,
                    mode_store: None,
                    policy_store: None,
                    persistent_revisions: BTreeMap::new(),
                    version: 0,
                    pending_limit,
                    next_request: 0,
                    next_session: 0,
                    pending: BTreeMap::new(),
                    sessions: BTreeMap::new(),
                    reviewer: None,
                }),
                changed: Notify::new(),
            }),
        }
    }

    pub fn bind_policy_store(&self, store: crate::execpolicy::PolicyStore) {
        let _io = self
            .shared
            .policy_io
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.policy_store = Some(store);
        Self::update_state_policy(&mut state, None, None);
    }
    fn policy_store(&self) -> Option<crate::execpolicy::PolicyStore> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .policy_store
            .clone()
    }

    pub fn policy_snapshot(&self) -> Option<crate::execpolicy::PolicySnapshot> {
        let store = self.policy_store()?;
        Some(store.snapshot())
    }
    pub fn read_policy_file(&self, name: &str) -> Result<crate::execpolicy::PolicyFile, String> {
        self.policy_store()
            .ok_or("rule store is unavailable")?
            .read_file(name)
    }
    fn edit_policy(
        &self,
        edit: impl FnOnce(&crate::execpolicy::PolicyStore) -> Result<(), String>,
    ) -> Result<(), String> {
        let _io = self
            .shared
            .policy_io
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let store = self.policy_store().ok_or("rule store is unavailable")?;
        edit(&store)?;
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::invalidate_command_rules(&mut state);
        drop(state);
        self.shared.changed.notify_waiters();
        Ok(())
    }
    pub fn save_policy_file(
        &self,
        name: &str,
        revision: &str,
        content: &str,
    ) -> Result<(), String> {
        self.edit_policy(|store| store.save_file(name, revision, content))
    }
    pub fn set_rule_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.edit_policy(|store| store.set_enabled(id, enabled))
    }
    pub fn remove_rule(&self, id: &str) -> Result<(), String> {
        self.edit_policy(|store| store.remove(id))
    }
    fn invalidate_command_rules(state: &mut State) {
        let ids = state
            .pending
            .iter()
            .filter(|(_, p)| p.request.action.policy_revision.is_some())
            .map(|(id, _)| *id)
            .collect::<Vec<_>>();
        for id in ids {
            state.persistent_revisions.remove(&id);
            if let Some(pending) = state.pending.remove(&id) {
                let _ = pending.response.send(Err(ApprovalError::Stale));
            }
        }
        // Command cache keys include their rule revision; unrelated tool cache
        // entries and pending patch/MCP approvals keep their existing lifetime.
    }

    /// This host UI endpoint is intentionally not an ApprovalReviewer decision.
    pub fn respond_persistent(&self, request_id: u64) -> Result<(), ApprovalError> {
        self.respond_persistent_with_save(request_id, crate::execpolicy::PolicyStore::save_prefix)
    }

    fn respond_persistent_with_save(
        &self,
        request_id: u64,
        save: impl FnOnce(&crate::execpolicy::PolicyStore, &[String]) -> Result<(), String>,
    ) -> Result<(), ApprovalError> {
        let _io = self
            .shared
            .policy_io
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (request, store, version) = {
            let state = self
                .shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let pending = state
                .pending
                .get(&request_id)
                .ok_or(ApprovalError::UnknownRequest)?;
            if pending.cancellation.is_cancelled() {
                return Err(ApprovalError::Cancelled);
            }
            if pending.request.mode != ApprovalMode::Ask {
                return Err(ApprovalError::WrongReviewer);
            }
            (
                pending.request.clone(),
                state.policy_store.clone().ok_or(ApprovalError::Denied)?,
                state.version,
            )
        };
        let action = &request.action;
        let prefix = action.persistent_prefix().ok_or(ApprovalError::Denied)?;
        let command = action
            .arguments()
            .get("command")
            .and_then(Value::as_str)
            .ok_or(ApprovalError::Denied)?;
        if crate::execpolicy::suggested_prefix(command, cfg!(windows)).as_deref() != Some(prefix) {
            return Err(ApprovalError::Denied);
        }
        // A human may repair a malformed rule file while this dialog remains open.
        // Re-check the concrete action rather than requiring a process restart;
        // a newly forbidden command can never be approved by this endpoint.
        if crate::execpolicy::check_shell(&store.snapshot(), command, cfg!(windows), |_, _, _| {
            crate::execpolicy::Decision::Allow
        })
        .decision
            == crate::execpolicy::Decision::Forbidden
        {
            return Err(ApprovalError::Forbidden);
        }
        save(&store, prefix).map_err(|message| ApprovalError::RuleWriteFailed { message })?;
        // Another instance may add a forbidden rule after the write lock is
        // released. Only issue a receipt for the very snapshot we checked.
        let snapshot = store.snapshot();
        if crate::execpolicy::check_shell(&snapshot, command, cfg!(windows), |_, _, _| {
            crate::execpolicy::Decision::Allow
        })
        .decision
            == crate::execpolicy::Decision::Forbidden
        {
            return Err(ApprovalError::Forbidden);
        }
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.version != version {
            return Err(ApprovalError::Stale);
        }
        let pending = state.pending.get(&request_id).ok_or(ApprovalError::Stale)?;
        if pending.cancellation.is_cancelled() {
            return Err(ApprovalError::Cancelled);
        }
        if pending.request.version != request.version
            || pending.request.identity != request.identity
        {
            return Err(ApprovalError::Stale);
        }
        state
            .persistent_revisions
            .insert(request_id, snapshot.revision);
        let pending = state
            .pending
            .remove(&request_id)
            .ok_or(ApprovalError::UnknownRequest)?;
        pending
            .response
            .send(Ok(Decision::Approved))
            .map_err(|_| ApprovalError::UnknownRequest)?;
        drop(state);
        self.shared.changed.notify_waiters();
        Ok(())
    }

    pub fn mode_snapshot(&self) -> (ApprovalMode, u64) {
        let state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.mode, state.version)
    }

    pub fn mode_status(&self) -> (ApprovalMode, u64, bool) {
        let state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        (state.mode, state.version, state.reviewer.is_some())
    }

    pub fn bind_mode_store(&self, store: crate::ThreadPermissionStore) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(state.mode, store.mode());
        state.mode_store = Some(store);
    }

    pub fn mode_store_thread_id(&self) -> Option<String> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .mode_store
            .as_ref()
            .map(|store| store.thread_id().to_owned())
    }

    pub fn set_mode(&self, mode: ApprovalMode) -> Result<(), String> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::persist_mode(&mut state, mode).map_err(|error| format!("{error:?}"))?;
        drop(state);
        self.shared.changed.notify_waiters();
        Ok(())
    }

    /// Apply a selection against the version that was presented to the user.
    pub fn set_mode_at_version(
        &self,
        mode: ApprovalMode,
        version: u64,
    ) -> Result<(ApprovalMode, u64, bool), &'static str> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.version != version {
            return Err("stale_permission_mode");
        }
        let auto_available = state.reviewer.is_some();
        if mode == ApprovalMode::Auto && !auto_available {
            return Err("permission_reviewer_unavailable");
        }
        if state.mode == mode {
            return Ok((mode, version, auto_available));
        }
        if state.pending.values().any(|pending| {
            pending.request.mode == ApprovalMode::Ask && !pending.cancellation.is_cancelled()
        }) {
            return Err("approval_pending");
        }
        Self::persist_mode(&mut state, mode).map_err(|_| "permission_save_failed")?;
        let status = (state.mode, state.version, auto_available);
        drop(state);
        self.shared.changed.notify_waiters();
        Ok(status)
    }

    fn persist_mode(state: &mut State, mode: ApprovalMode) -> Result<(), crate::ThreadStoreError> {
        if let Some(store) = &state.mode_store {
            store.set_mode(mode)?;
        }
        Self::update_state_policy(state, Some(mode), None);
        Ok(())
    }

    pub fn invalidate(&self) {
        self.update_policy(None, None);
    }

    pub fn set_reviewer(&self, reviewer: Option<Arc<dyn ApprovalReviewer>>) {
        self.update_policy(None, Some(reviewer));
    }

    pub fn has_reviewer(&self) -> bool {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .reviewer
            .is_some()
    }

    fn update_policy(
        &self,
        mode: Option<ApprovalMode>,
        reviewer: Option<Option<Arc<dyn ApprovalReviewer>>>,
    ) {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Self::update_state_policy(&mut state, mode, reviewer);
        drop(state);
        self.shared.changed.notify_waiters();
    }

    fn update_state_policy(
        state: &mut State,
        mode: Option<ApprovalMode>,
        reviewer: Option<Option<Arc<dyn ApprovalReviewer>>>,
    ) {
        if let Some(mode) = mode {
            state.mode = mode;
        }
        if let Some(reviewer) = reviewer {
            state.reviewer = reviewer;
        }
        state.version += 1;
        state.persistent_revisions.clear();
        for session in state.sessions.values_mut() {
            session.cache.clear();
        }
        for pending in std::mem::take(&mut state.pending).into_values() {
            let _ = pending.response.send(Err(ApprovalError::Stale));
        }
    }

    pub fn session(
        &self,
        thread_id: impl Into<String>,
        session_id: impl Into<String>,
    ) -> ApprovalSession {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let key = state.next_session;
        state.next_session += 1;
        state.sessions.insert(
            key,
            SessionState {
                cache: HashSet::new(),
                failures: VecDeque::new(),
                turn_reviewer: None,
            },
        );
        ApprovalSession {
            inner: Arc::new(SessionInner {
                broker: self.clone(),
                key,
                thread_id: thread_id.into(),
                session_id: session_id.into(),
            }),
        }
    }

    pub fn pending(&self) -> Vec<ApprovalRequest> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            .values()
            .filter(|p| !p.cancellation.is_cancelled())
            .map(|p| p.request.clone())
            .collect()
    }

    pub async fn changed(&self) {
        self.shared.changed.notified().await;
    }

    pub(crate) async fn policy_changed_since(&self, version: u64) {
        loop {
            let changed = self.shared.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            if self.mode_snapshot().1 != version {
                return;
            }
            changed.await;
        }
    }

    pub fn respond(&self, request_id: u64, decision: Decision) -> Result<(), ApprovalError> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pending = state
            .pending
            .get(&request_id)
            .ok_or(ApprovalError::UnknownRequest)?;
        if pending.cancellation.is_cancelled() {
            state.pending.remove(&request_id);
            return Err(ApprovalError::Cancelled);
        }
        if pending.request.mode != ApprovalMode::Ask {
            return Err(ApprovalError::WrongReviewer);
        }
        let pending = state
            .pending
            .remove(&request_id)
            .ok_or(ApprovalError::UnknownRequest)?;
        let result = pending
            .response
            .send(Ok(decision))
            .map_err(|_| ApprovalError::UnknownRequest);
        drop(state);
        self.shared.changed.notify_waiters();
        result
    }

    /// Cancels the issuing turn, including a model-reviewed request. This never grants authority.
    pub fn cancel_request(&self, request_id: u64) -> Result<(), ApprovalError> {
        let mut state = self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let pending = state
            .pending
            .remove(&request_id)
            .ok_or(ApprovalError::UnknownRequest)?;
        pending.cancellation.cancel();
        let _ = pending.response.send(Err(ApprovalError::Cancelled));
        drop(state);
        self.shared.changed.notify_waiters();
        Ok(())
    }
}

impl ApprovalSession {
    /// Install the next Turn's reviewer without changing another live session's policy.
    pub fn set_turn_reviewer(&self, reviewer: Arc<dyn ApprovalReviewer>) {
        let mut state = self
            .inner
            .broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(session) = state.sessions.get_mut(&self.inner.key) {
            session.turn_reviewer = Some(reviewer);
            session.cache.clear();
        }
    }
    pub fn receipt_for(&self, identity: &Identity) -> Option<Receipt> {
        self.rejection_for(identity)
            .map(|rejection| rejection.receipt)
    }

    pub(crate) fn rejection_for(&self, identity: &Identity) -> Option<RejectedApproval> {
        let state = self
            .inner
            .broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state
            .sessions
            .get(&self.inner.key)?
            .failures
            .iter()
            .rev()
            .find(|(saved, _)| saved == identity)
            .map(|(_, rejection)| rejection.clone())
    }

    fn record_failure(
        &self,
        identity: &Identity,
        receipt: Receipt,
        action: &Action,
        requires_human: bool,
    ) {
        let mut state = self
            .inner
            .broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(session) = state.sessions.get_mut(&self.inner.key) {
            if session.failures.len() == MAX_RECENT_FAILURES {
                session.failures.pop_front();
            }
            session.failures.push_back((
                identity.clone(),
                RejectedApproval {
                    receipt,
                    command_restriction: action.command_restriction,
                    requires_human,
                },
            ));
        }
    }

    fn rejected(
        &self,
        identity: &Identity,
        request: &ApprovalRequest,
        source: ApprovalSource,
        review: Option<Receipt>,
        error: ApprovalError,
    ) -> ApprovalError {
        let mut receipt = review
            .unwrap_or_else(|| Receipt::from_error(request.mode, request.version, error.clone()));
        receipt.mode = request.mode;
        receipt.version = request.version;
        receipt.source = source;
        receipt.decision = error.decision();
        receipt.start_admitted = false;
        receipt.failure = Some(error.clone());
        self.record_failure(identity, receipt, &request.action, request.forced_ask);
        error
    }
    pub fn broker(&self) -> ApprovalBroker {
        self.inner.broker.clone()
    }
    pub fn thread_id(&self) -> &str {
        &self.inner.thread_id
    }
    pub fn session_id(&self) -> &str {
        &self.inner.session_id
    }

    pub(crate) fn has_pending(&self) -> bool {
        self.inner
            .broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .pending
            .values()
            .any(|entry| entry.session_key == self.inner.key && !entry.cancellation.is_cancelled())
    }

    pub fn close(&self) {
        let broker = &self.inner.broker;
        let mut state = broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.sessions.remove(&self.inner.key);
        let ids: Vec<_> = state
            .pending
            .iter()
            .filter(|(_, p)| p.session_key == self.inner.key)
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            if let Some(pending) = state.pending.remove(&id) {
                let _ = pending.response.send(Err(ApprovalError::SessionClosed));
            }
        }
        drop(state);
        broker.shared.changed.notify_waiters();
    }

    pub async fn authorize(
        &self,
        identity: Identity,
        action: Action,
        admission: impl Into<AdmissionDecision>,
        cancellation: &TurnCancellation,
    ) -> Result<Authorization, ApprovalError> {
        let admission = admission.into();
        let needs_approval = !matches!(admission, AdmissionDecision::Allow);
        let forced_ask = matches!(
            admission,
            AdmissionDecision::ForceAsk | AdmissionDecision::HumanConfirmation
        );
        if identity.thread_id != self.inner.thread_id
            || identity.session_id != self.inner.session_id
        {
            return Err(ApprovalError::IdentityMismatch);
        }
        if cancellation.is_cancelled() {
            return Err(ApprovalError::Cancelled);
        }
        // Store only a canonical action digest, never large command or patch bodies.
        // Conversation evidence and explanation text do not widen the approved scope.
        let mut key_data = json!({
            "tool": action.tool_name,
            "arguments": action.arguments,
            "additional_permissions": action.additional_permissions,
            "mcp_binding": action.mcp_binding,
            "target_directory": action.target_directory,
            "policy_revision": action.policy_revision,
        });
        key_data.sort_all_objects();
        let encoded = serde_json::to_vec(&key_data).expect("JSON action is serializable");
        let cache_key: [u8; 32] = ring::digest::digest(&ring::digest::SHA256, &encoded)
            .as_ref()
            .try_into()
            .expect("SHA-256 digest length");
        let broker = &self.inner.broker;
        let (request, receiver, reviewer, immediate) = {
            let mut state = broker
                .shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let session = state
                .sessions
                .get(&self.inner.key)
                .ok_or(ApprovalError::SessionClosed)?;
            let turn_reviewer = session.turn_reviewer.clone();
            let version = state.version;
            let actual_mode = state.mode;
            let mode = if forced_ask {
                ApprovalMode::Ask
            } else {
                actual_mode
            };
            if action
                .prepared_policy_version
                .is_some_and(|prepared| prepared != version)
            {
                return Err(ApprovalError::Stale);
            }
            let forbidden = match &admission {
                AdmissionDecision::Forbidden { reason } => Some(reason.as_str()),
                _ if matches!(admission, AdmissionDecision::ForceAsk)
                    && actual_mode == ApprovalMode::FullAccess =>
                {
                    Some("This action requires explicit human approval; Full Access is not allowed")
                }
                _ => None,
            };
            if let Some(reason) = forbidden {
                let mut receipt =
                    Receipt::from_error(actual_mode, version, ApprovalError::Forbidden)
                        .with_rationale(reason);
                receipt.source = ApprovalSource::PolicyDeny;
                drop(state);
                self.record_failure(&identity, receipt, &action, forced_ask);
                return Err(ApprovalError::Forbidden);
            }
            let immediate = if mode == ApprovalMode::FullAccess || !needs_approval {
                Some(Decision::Approved)
            } else if !forced_ask && session.cache.contains(&cache_key) {
                Some(Decision::ApprovedForSession)
            } else {
                None
            };
            let request = ApprovalRequest {
                request_id: state.next_request,
                identity: identity.clone(),
                action: action.clone(),
                mode,
                version,
                forced_ask,
            };
            if immediate.is_some() {
                (request, None, None, immediate)
            } else {
                state
                    .pending
                    .retain(|_, pending| !pending.cancellation.is_cancelled());
                if state.pending.len() >= state.pending_limit {
                    return Err(ApprovalError::QueueFull);
                }
                let reviewer = turn_reviewer.or_else(|| state.reviewer.clone());
                if mode == ApprovalMode::Auto && reviewer.is_none() {
                    return Err(ApprovalError::ReviewFailed);
                }
                state.next_request += 1;
                let (sender, receiver) = oneshot::channel();
                state.pending.insert(
                    request.request_id,
                    Pending {
                        request: request.clone(),
                        session_key: self.inner.key,
                        response: sender,
                        cancellation: cancellation.clone(),
                    },
                );
                (request, Some(receiver), reviewer, None)
            }
        };
        let mut source = if request.mode == ApprovalMode::FullAccess {
            ApprovalSource::FullAccess
        } else if immediate == Some(Decision::ApprovedForSession) {
            ApprovalSource::SessionCache
        } else if immediate.is_some() {
            ApprovalSource::PolicyAllow
        } else if request.mode == ApprovalMode::Auto {
            ApprovalSource::Automatic
        } else {
            ApprovalSource::User
        };
        let mut review_receipt = None;
        let mut saved_revision = None;
        let decision = if let Some(decision) = immediate {
            decision
        } else {
            let guard = PendingGuard {
                broker: broker.clone(),
                request_id: request.request_id,
                review_cancellation: TurnCancellation::new(),
            };
            broker.shared.changed.notify_waiters();
            let mut receiver = receiver.expect("pending request has a response channel");
            let decision = if request.mode == ApprovalMode::Auto {
                let reviewer = reviewer
                    .as_ref()
                    .expect("automatic review requires an installed reviewer");
                let decision = tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => Err(ApprovalError::Cancelled),
                    result = &mut receiver => result.unwrap_or(Err(ApprovalError::SessionClosed)),
                    decision = reviewer.review(&request, &guard.review_cancellation) => Ok(decision),
                };
                review_receipt = reviewer.receipt(request.request_id);
                match decision {
                    Ok(Decision::TimedOut | Decision::ReviewFailed) => Ok(Decision::FallbackToUser),
                    other => other,
                }
            } else {
                tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => Err(ApprovalError::Cancelled),
                    result = &mut receiver => result.unwrap_or(Err(ApprovalError::SessionClosed)),
                }
            };
            let decision = if decision == Ok(Decision::FallbackToUser) {
                source = ApprovalSource::User;
                {
                    let mut state = broker
                        .shared
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    let pending = state
                        .pending
                        .get_mut(&request.request_id)
                        .ok_or(ApprovalError::Stale)?;
                    pending.request.mode = ApprovalMode::Ask;
                }
                broker.shared.changed.notify_waiters();
                tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => Err(ApprovalError::Cancelled),
                    result = &mut receiver => result.unwrap_or(Err(ApprovalError::SessionClosed)),
                }
            } else {
                decision
            };
            saved_revision = broker
                .shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .persistent_revisions
                .remove(&request.request_id);
            drop(guard);
            match decision {
                Ok(decision) => decision,
                Err(error) => {
                    return Err(self.rejected(&identity, &request, source, review_receipt, error));
                }
            }
        };
        // The interactive UI may offer its normal session-grant decision.
        // For forced Ask it approves only this invocation and is never cached.
        let decision = if forced_ask && decision == Decision::ApprovedForSession {
            Decision::Approved
        } else {
            decision
        };
        let error = match decision {
            Decision::Approved | Decision::ApprovedForSession => None,
            Decision::Denied => Some(ApprovalError::Denied),
            Decision::Abort => Some(ApprovalError::Abort),
            Decision::TimedOut => Some(ApprovalError::TimedOut),
            Decision::ReviewFailed | Decision::FallbackToUser => Some(ApprovalError::ReviewFailed),
        };
        if let Some(error) = error {
            return Err(self.rejected(&identity, &request, source, review_receipt, error));
        }
        if cancellation.is_cancelled() {
            return Err(ApprovalError::Cancelled);
        }
        let state = broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut action = action;
        if let Some(revision) = saved_revision {
            action.policy_revision = Some(revision);
        }
        if state.version != request.version {
            return Err(ApprovalError::Stale);
        }
        if !state.sessions.contains_key(&self.inner.key) {
            return Err(ApprovalError::SessionClosed);
        }
        let mut receipt = review_receipt
            .unwrap_or_else(|| Receipt::new(request.mode, request.version, decision.clone()));
        receipt.mode = request.mode;
        receipt.version = request.version;
        receipt.decision = Some(decision.clone());
        receipt.source = source;
        receipt.failure = None;
        receipt.start_admitted = false;
        Ok(Authorization {
            session: self.clone(),
            identity,
            action,
            mode: request.mode,
            version: request.version,
            decision,
            cancellation: cancellation.clone(),
            consumed: false,
            forced_ask,
            cache_key,
            receipt,
        })
    }
}

impl Authorization {
    pub fn receipt(&self) -> Receipt {
        let mut receipt = self.receipt.clone();
        receipt.start_admitted = self.consumed;
        receipt
    }
    pub fn identity(&self) -> &Identity {
        &self.identity
    }
    pub fn action(&self) -> &Action {
        &self.action
    }
    pub fn mode(&self) -> ApprovalMode {
        self.mode
    }
    pub fn version(&self) -> u64 {
        self.version
    }
    pub fn decision(&self) -> &Decision {
        &self.decision
    }
    pub(crate) fn is_forced_ask(&self) -> bool {
        self.forced_ask
    }
    pub fn commit_start(&mut self) -> Result<(), ApprovalError> {
        let broker = &self.session.inner.broker;
        let _io = self.action.policy_revision.as_ref().map(|_| {
            broker
                .shared
                .policy_io
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
        });
        if self.consumed {
            return Err(ApprovalError::AlreadyConsumed);
        }
        if self.cancellation.is_cancelled() {
            return Err(ApprovalError::Cancelled);
        }
        // Disk reads and Starlark parsing happen without the global state lock.
        // The IO gate excludes in-process management writes through consumption.
        if let Some(revision) = &self.action.policy_revision {
            let snapshot = broker.policy_snapshot().ok_or(ApprovalError::Stale)?;
            if &snapshot.revision != revision {
                return Err(ApprovalError::Stale);
            }
            if let Some(command) = self.action.arguments.get("command").and_then(Value::as_str) {
                if crate::execpolicy::check_shell(&snapshot, command, cfg!(windows), |_, _, _| {
                    crate::execpolicy::Decision::Allow
                })
                .decision
                    == crate::execpolicy::Decision::Forbidden
                {
                    return Err(ApprovalError::Forbidden);
                }
            }
        }
        let mut state = broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if self.cancellation.is_cancelled() {
            return Err(ApprovalError::Cancelled);
        }
        if state.version != self.version {
            return Err(ApprovalError::Stale);
        }
        let session = state
            .sessions
            .get_mut(&self.session.inner.key)
            .ok_or(ApprovalError::SessionClosed)?;
        if self.decision == Decision::ApprovedForSession {
            if session.cache.len() < MAX_SESSION_APPROVALS
                || session.cache.contains(&self.cache_key)
            {
                session.cache.insert(self.cache_key);
            } else {
                // This action is approved once; existing session grants remain intact.
                self.decision = Decision::Approved;
                self.receipt.decision = Some(Decision::Approved);
            }
        }
        self.consumed = true;
        Ok(())
    }
}

impl Drop for SessionInner {
    fn drop(&mut self) {
        self.broker
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .sessions
            .remove(&self.key);
    }
}

#[cfg(test)]
mod turn_reviewer_tests {
    use super::*;
    use futures::FutureExt;
    use std::sync::atomic::{AtomicUsize, Ordering};

    struct DefaultReviewer(Arc<AtomicUsize>);
    impl ApprovalReviewer for DefaultReviewer {
        fn review<'a>(
            &'a self,
            request: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> BoxFuture<'a, Decision> {
            self.0.fetch_add(1, Ordering::SeqCst);
            let decision = if request.action.arguments["command"] == "pending" {
                Decision::FallbackToUser
            } else {
                Decision::Denied
            };
            Box::pin(async move { decision })
        }
    }

    struct TurnReviewer(Arc<AtomicUsize>);
    impl ApprovalReviewer for TurnReviewer {
        fn review<'a>(
            &'a self,
            _: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> BoxFuture<'a, Decision> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Decision::Approved })
        }
    }

    fn identity(session: &str, call_id: u64) -> Identity {
        Identity {
            thread_id: "thread".into(),
            session_id: session.into(),
            turn: 1,
            step: 1,
            call_id,
        }
    }

    fn action(command: &str) -> Action {
        Action::new(
            "run_command",
            serde_json::json!({"command": command, "cwd": "/repo"}),
            Some("review isolation test".into()),
            true,
        )
    }

    #[tokio::test]
    async fn versioned_mode_changes_preserve_manual_ask_priority() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 3);
        let (_, version, _) = broker.mode_status();
        assert_eq!(
            broker.set_mode_at_version(ApprovalMode::Auto, version),
            Err("permission_reviewer_unavailable")
        );

        let session = broker.session("thread", "session");
        let cancellation = TurnCancellation::new();
        let mut waiting = Box::pin(session.authorize(
            identity("session", 1),
            action("pending"),
            AdmissionDecision::NeedsApproval,
            &cancellation,
        ));
        assert!(waiting.as_mut().now_or_never().is_none());
        assert_eq!(
            broker.set_mode_at_version(ApprovalMode::FullAccess, version),
            Err("approval_pending")
        );
        assert_eq!(broker.mode_status(), (ApprovalMode::Ask, version, false));
        let request_id = broker.pending()[0].request_id;
        broker.respond(request_id, Decision::Approved).unwrap();
        waiting.await.unwrap().commit_start().unwrap();

        let (mode, next_version, _) = broker
            .set_mode_at_version(ApprovalMode::FullAccess, version)
            .unwrap();
        assert_eq!(mode, ApprovalMode::FullAccess);
        assert_ne!(next_version, version);
        assert_eq!(
            broker.set_mode_at_version(ApprovalMode::Ask, version),
            Err("stale_permission_mode")
        );
    }

    #[tokio::test]
    async fn turn_reviewer_is_session_local_and_preserves_other_pending_and_policy_version() {
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 3);
        let default_calls = Arc::new(AtomicUsize::new(0));
        let turn_calls = Arc::new(AtomicUsize::new(0));
        broker.set_reviewer(Some(Arc::new(DefaultReviewer(default_calls.clone()))));
        let first = broker.session("thread", "first");
        let second = broker.session("thread", "second");
        let cancellation = TurnCancellation::new();

        // The second session already has a review which fell back to user input.
        let mut waiting = Box::pin(second.authorize(
            identity("second", 1),
            action("pending"),
            AdmissionDecision::NeedsApproval,
            &cancellation,
        ));
        assert!(waiting.as_mut().now_or_never().is_none());
        let request_id = broker.pending()[0].request_id;
        assert_eq!(default_calls.load(Ordering::SeqCst), 1);
        let policy = broker.mode_snapshot();

        first.set_turn_reviewer(Arc::new(TurnReviewer(turn_calls.clone())));
        assert_eq!(broker.mode_snapshot(), policy);
        assert_eq!(broker.pending()[0].request_id, request_id);
        assert!(waiting.as_mut().now_or_never().is_none());

        let mut approved = first
            .authorize(
                identity("first", 2),
                action("first session command"),
                AdmissionDecision::NeedsApproval,
                &cancellation,
            )
            .now_or_never()
            .expect("the first session's Turn reviewer approves immediately")
            .unwrap();
        assert_eq!(approved.receipt().source, ApprovalSource::Automatic);
        approved.commit_start().unwrap();
        assert_eq!(turn_calls.load(Ordering::SeqCst), 1);
        assert_eq!(default_calls.load(Ordering::SeqCst), 1);

        let denied = second
            .authorize(
                identity("second", 3),
                action("second session command"),
                AdmissionDecision::NeedsApproval,
                &cancellation,
            )
            .now_or_never();
        assert!(matches!(denied, Some(Err(ApprovalError::Denied))));
        assert_eq!(default_calls.load(Ordering::SeqCst), 2);
        assert_eq!(turn_calls.load(Ordering::SeqCst), 1);
        assert_eq!(broker.mode_snapshot(), policy);
        assert_eq!(broker.pending().len(), 1);
        assert_eq!(broker.pending()[0].request_id, request_id);
        assert!(waiting.as_mut().now_or_never().is_none());

        broker.respond(request_id, Decision::Approved).unwrap();
        waiting.await.unwrap().commit_start().unwrap();
        assert!(broker.pending().is_empty());
    }
}
