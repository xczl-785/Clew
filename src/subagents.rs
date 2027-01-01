//! The collaboration owner retains children across Turns; only each driver owns its Agent.
use crate::agent::TurnExecutionReceipt;
use crate::collaboration_input::{
    CollaborationError, CollaborationInbox, CollaborationKind, CollaborationMessage,
    CollaborationSource,
};
use crate::{
    Agent, Compactor, Model, SessionIdentity, ToolExecutionRuntime, ToolExecutor, TurnCancellation,
    TurnError, TurnInput,
};
use futures::FutureExt;
use futures::future::{BoxFuture, Shared};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, oneshot};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubagentState {
    Creating,
    Running,
    Idle,
    Failed,
    Closing,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubagentInfo {
    pub parent_thread_id: String,
    pub thread_id: String,
    pub name: String,
    pub state: SubagentState,
    /// Admission of the latest terminal notification, not parent consumption.
    pub last_notification_delivered: Option<bool>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentCreationError {
    CapacityReached,
    ResidentsPinned,
    InvalidName,
    DuplicateIdentity,
    DuplicateName,
    IdentityMismatch,
    Preparation(String),
    InitialInputNotCommitted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentMessageError {
    CapacityReached,
    UnknownChild,
    Unavailable,
    Inbox(CollaborationError),
}
/// Acknowledges a request against the token active at the instant of the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubagentInterruptReceipt {
    pub previous_state: SubagentState,
    pub interrupted: bool,
}

/// Joining is shared with the owner, so cancelling a waiter cannot detach ownership.
#[derive(Clone)]
pub struct SubagentCloseReceipt {
    worker: Shared<BoxFuture<'static, ()>>,
}
impl SubagentCloseReceipt {
    pub async fn wait(self) {
        self.worker.await;
    }
}

struct Child {
    info: SubagentInfo,
    read_handle: Option<crate::ThreadReadHandle>,
    unload_check: Option<Arc<dyn Fn() -> bool + Send + Sync>>,
    state: Arc<Mutex<ChildState>>,
    changed: Arc<Notify>,
    inbox: CollaborationInbox,
    cancellation: TurnCancellation,
    worker: Shared<BoxFuture<'static, ()>>,
    abort: tokio::task::AbortHandle,
}
struct ChildState {
    phase: SubagentState,
    committed: bool,
    runnable: bool,
    notification_delivered: Option<bool>,
    active_turn: Option<TurnCancellation>,
    terminal_durable: bool,
    local_delivery_pending: bool,
}
/// Registration is short-lived. Drivers and inbox subscriptions do not borrow this owner.
pub struct SubagentRuntime<M: Send + 'static, T: Send + 'static, C: Send + 'static> {
    parent_thread_id: String,
    maximum: usize,
    tools: ToolExecutionRuntime,
    children: BTreeMap<String, Child>,
    unloaded_notifications: BTreeMap<String, bool>,
    parent_inbox: CollaborationInbox,
    admission: Mutex<()>,
    types: PhantomData<fn() -> (M, T, C)>,
}
impl<M, T, C> SubagentRuntime<M, T, C>
where
    M: Model + Send + 'static,
    T: ToolExecutor + Send + 'static,
    C: Compactor + Send + 'static,
{
    pub fn new(
        parent_thread_id: impl Into<String>,
        maximum: usize,
        tools: ToolExecutionRuntime,
    ) -> Self {
        Self {
            parent_thread_id: parent_thread_id.into(),
            maximum,
            tools,
            children: BTreeMap::new(),
            unloaded_notifications: BTreeMap::new(),
            parent_inbox: CollaborationInbox::default(),
            admission: Mutex::new(()),
            types: PhantomData,
        }
    }
    pub fn parent_inbox(&self) -> CollaborationInbox {
        self.parent_inbox.clone()
    }
    pub fn child_inbox(&self, id: &str) -> Option<CollaborationInbox> {
        self.children.get(id).map(|child| child.inbox.clone())
    }
    /// Viewing does not consume the inbox, acquire the writer, or start a child.
    pub fn read_handle(&self, id: &str) -> Option<crate::ThreadReadHandle> {
        self.children.get(id)?.read_handle.clone()
    }
    pub fn send(
        &self,
        id: &str,
        message: CollaborationMessage,
    ) -> Result<(), SubagentMessageError> {
        let _admission = self.admission.lock().unwrap();
        let child = self
            .children
            .get(id)
            .ok_or(SubagentMessageError::UnknownChild)?;
        let needs_seat = {
            let state = child.state.lock().unwrap();
            if !state.runnable || child.cancellation.is_cancelled() {
                return Err(SubagentMessageError::Unavailable);
            }
            message.kind == CollaborationKind::Trigger
                && state.active_turn.is_none()
                && !child.inbox.has_pending_trigger()
        };
        if needs_seat && self.execution_seats() >= self.maximum {
            return Err(SubagentMessageError::CapacityReached);
        }
        child
            .inbox
            .send(message)
            .map_err(SubagentMessageError::Inbox)
    }

    fn execution_seats(&self) -> usize {
        self.children
            .values()
            .filter(|child| {
                let state = child.state.lock().unwrap();
                state.active_turn.is_some() || child.inbox.has_pending_trigger()
            })
            .count()
    }

    /// Admit new work, then reclaim one cold-restorable resident if the existing
    /// memory ceiling is reached. Called with the owner registry exclusive:
    /// no caller can resolve a second writer while the selected worker joins.
    #[doc(hidden)]
    pub async fn make_room_for_child_turn(&mut self) -> Result<(), SubagentCreationError> {
        self.reap_finished();
        if self.execution_seats() >= self.maximum {
            return Err(SubagentCreationError::CapacityReached);
        }
        if self.children.len() < self.maximum {
            return Ok(());
        }
        let (candidate, worker, notification) = self
            .children
            .iter()
            .find_map(|(id, child)| {
                let mut state = child.state.lock().unwrap();
                if !state.terminal_durable
                    || state.local_delivery_pending
                    || !state.runnable
                    || state.active_turn.is_some()
                    || self.tools.has_retained_work_for(id)
                    || !child.unload_check.as_ref().is_some_and(|check| check())
                    || !child.inbox.close_if_empty()
                {
                    return None;
                }
                state.runnable = false;
                child.cancellation.cancel();
                Some((
                    id.clone(),
                    child.worker.clone(),
                    state.notification_delivered,
                ))
            })
            .ok_or(SubagentCreationError::ResidentsPinned)?;
        // Both the sealed resident and its cold view agree about the most
        // recent delivery result, even if this eviction waiter is cancelled.
        if let Some(notification) = notification {
            self.unloaded_notifications
                .insert(candidate.clone(), notification);
        }
        worker.await;
        self.children.remove(&candidate);
        Ok(())
    }

    /// A same-group observation only: no result replay or restart guarantee.
    #[doc(hidden)]
    pub fn unloaded_notification(&self, id: &str) -> Option<bool> {
        self.unloaded_notifications.get(id).copied()
    }

    pub fn list(&self) -> Vec<SubagentInfo> {
        self.children
            .values()
            .filter(|child| {
                !(child.cancellation.is_cancelled()
                    && child.worker.clone().now_or_never().is_some())
            })
            .map(|child| {
                let mut info = child.info.clone();
                let state = child.state.lock().unwrap();
                info.state = state.phase;
                info.last_notification_delivered = state.notification_delivered;
                info
            })
            .collect()
    }
    pub async fn create(
        &mut self,
        name: impl Into<String>,
        identity: SessionIdentity,
        input: TurnInput,
        factory: impl FnOnce(SessionIdentity) -> Result<Agent<M, T, C>, String>,
    ) -> Result<SubagentInfo, SubagentCreationError> {
        self.create_with_inbox(name, identity, input, |identity, _| factory(identity))
            .await
    }
    /// Success means initial input commit; dropping the receipt never rolls back admission.
    pub async fn create_with_inbox(
        &mut self,
        name: impl Into<String>,
        identity: SessionIdentity,
        input: TurnInput,
        factory: impl FnOnce(SessionIdentity, CollaborationInbox) -> Result<Agent<M, T, C>, String>,
    ) -> Result<SubagentInfo, SubagentCreationError> {
        // The library-only caller knows the parent Thread but not its current
        // execution scope. Preserve that absence rather than invent a session.
        let source = CollaborationSource {
            thread_id: self.parent_thread_id.clone(),
            session_id: String::new(),
            turn_id: None,
        };
        self.create_with_inbox_from_source(name, identity, input, source, factory)
            .await
    }

    pub async fn create_with_inbox_from_source(
        &mut self,
        name: impl Into<String>,
        identity: SessionIdentity,
        input: TurnInput,
        source: CollaborationSource,
        factory: impl FnOnce(SessionIdentity, CollaborationInbox) -> Result<Agent<M, T, C>, String>,
    ) -> Result<SubagentInfo, SubagentCreationError> {
        if source.thread_id != self.parent_thread_id {
            return Err(SubagentCreationError::IdentityMismatch);
        }
        let name = name.into();
        self.reap_finished();
        self.validate_registration(&name, &identity, true)?;
        self.make_room_for_child_turn().await?;
        let (id, receiver) = self.register(name, identity, Some((input, source)), factory)?;
        let child = self.children.get_mut(&id).unwrap();
        let committed = tokio::select! {
            biased;
            _ = child.worker.clone() => child.state.lock().unwrap().committed,
            result = receiver => result.is_ok(),
        };
        if !committed {
            self.close(&id).await;
            return Err(SubagentCreationError::InitialInputNotCommitted);
        }
        Ok(self
            .list()
            .into_iter()
            .find(|info| info.thread_id == id)
            .unwrap())
    }
    /// Register a restored Agent without starting a Turn or replaying old input.
    /// Success acknowledges residency only; explicit followup must supply a trigger.
    pub fn restore_with_inbox(
        &mut self,
        name: impl Into<String>,
        identity: SessionIdentity,
        factory: impl FnOnce(SessionIdentity, CollaborationInbox) -> Result<Agent<M, T, C>, String>,
    ) -> Result<SubagentInfo, SubagentCreationError> {
        let (id, _) = self.register(name.into(), identity, None, factory)?;
        Ok(self.children.get(&id).unwrap().info.clone())
    }
    fn validate_registration(
        &self,
        name: &str,
        identity: &SessionIdentity,
        fresh: bool,
    ) -> Result<(), SubagentCreationError> {
        if name.trim().is_empty() {
            return Err(SubagentCreationError::InvalidName);
        }
        let id = identity.thread_id().as_str();
        if id == self.parent_thread_id || self.children.contains_key(id) {
            return Err(SubagentCreationError::DuplicateIdentity);
        }
        if fresh && self.children.values().any(|child| child.info.name == name) {
            return Err(SubagentCreationError::DuplicateName);
        }
        Ok(())
    }

    fn register(
        &mut self,
        name: String,
        identity: SessionIdentity,
        initial: Option<(TurnInput, CollaborationSource)>,
        factory: impl FnOnce(SessionIdentity, CollaborationInbox) -> Result<Agent<M, T, C>, String>,
    ) -> Result<(String, oneshot::Receiver<()>), SubagentCreationError> {
        self.reap_finished();
        self.validate_registration(&name, &identity, initial.is_some())?;
        let id = identity.thread_id().as_str().to_owned();
        if self.children.len() >= self.maximum {
            return Err(SubagentCreationError::CapacityReached);
        }
        let inbox = CollaborationInbox::default();
        let agent =
            factory(identity.clone(), inbox.clone()).map_err(SubagentCreationError::Preparation)?;
        if agent.session_identity() != &identity {
            return Err(SubagentCreationError::IdentityMismatch);
        }
        let agent = agent
            .with_tool_execution_runtime(self.tools.clone())
            .with_collaboration_inbox(inbox.clone());
        let read_handle = agent.thread_read_handle();
        let unload_check = agent.idle_child_unload_check();
        let phase = if initial.is_some() {
            SubagentState::Creating
        } else {
            SubagentState::Idle
        };
        let initial_cancellation = initial.as_ref().map(|_| TurnCancellation::new());
        let state = Arc::new(Mutex::new(ChildState {
            phase,
            committed: initial.is_none(),
            runnable: true,
            notification_delivered: self.unloaded_notifications.remove(&id),
            active_turn: initial_cancellation.clone(),
            terminal_durable: initial.is_none() && read_handle.is_some(),
            local_delivery_pending: false,
        }));
        let changed = Arc::new(Notify::new());
        let cancellation = TurnCancellation::new();
        let (sender, receiver) = oneshot::channel();
        let worker_state = state.clone();
        let worker_changed = changed.clone();
        let worker_inbox = inbox.clone();
        let worker_cancel = cancellation.clone();
        let parent_inbox = self.parent_inbox.clone();
        // Retain the cleanup handle across drive_child, including a worker panic.
        let catalog_shutdown = agent.shutdown_tool_catalog();
        let worker = tokio::spawn(async move {
            let result = AssertUnwindSafe(drive_child(
                agent,
                identity.clone(),
                initial
                    .zip(initial_cancellation)
                    .map(|((input, source), cancellation)| (input, source, sender, cancellation)),
                worker_state.clone(),
                worker_changed.clone(),
                worker_inbox.clone(),
                parent_inbox.clone(),
                worker_cancel,
            ))
            .catch_unwind()
            .await;
            if let Some(shutdown) = catalog_shutdown {
                shutdown.await;
            }
            if result.is_err() {
                let trigger_ids = close_failed_input(&worker_state, &worker_inbox);
                let delivered = parent_inbox
                    .send(CollaborationMessage {
                        id: format!(
                            "{}:{}:worker-failed",
                            identity.thread_id().as_str(),
                            identity.session_id().as_str()
                        ),
                        source: CollaborationSource {
                            thread_id: identity.thread_id().as_str().into(),
                            session_id: identity.session_id().as_str().into(),
                            turn_id: None,
                        },
                        kind: CollaborationKind::Result,
                        content:
                            serde_json::json!({"status":"failed","error_code":"worker_failed"})
                                .to_string(),
                        trigger_ids,
                    })
                    .is_ok();
                let mut state = worker_state.lock().unwrap();
                if state.phase != SubagentState::Closing {
                    state.phase = SubagentState::Failed;
                }
                state.runnable = false;
                state.notification_delivered = Some(delivered);
            }
            worker_inbox.close();
            let mut state = worker_state.lock().unwrap();
            state.runnable = false;
            state.active_turn = None;
            drop(state);
            worker_changed.notify_waiters();
        });
        let abort = worker.abort_handle();
        let worker = async move {
            let _ = worker.await;
        }
        .boxed()
        .shared();
        let info = SubagentInfo {
            parent_thread_id: self.parent_thread_id.clone(),
            thread_id: id.clone(),
            name,
            state: phase,
            last_notification_delivered: None,
        };
        self.children.insert(
            id.clone(),
            Child {
                read_handle,
                unload_check,
                info,
                state,
                changed,
                inbox,
                cancellation,
                worker,
                abort,
            },
        );
        Ok((id, receiver))
    }
    fn reap_finished(&mut self) {
        self.children.retain(|_, child| {
            let state = child.state.lock().unwrap();
            let removable = !state.committed || child.cancellation.is_cancelled();
            !(removable && child.worker.clone().now_or_never().is_some())
        });
    }
    pub fn interrupt(&self, id: &str) -> Result<SubagentInterruptReceipt, SubagentMessageError> {
        let child = self
            .children
            .get(id)
            .ok_or(SubagentMessageError::UnknownChild)?;
        let state = child.state.lock().unwrap();
        if !state.runnable || child.cancellation.is_cancelled() {
            return Err(SubagentMessageError::Unavailable);
        }
        if let Some(active) = &state.active_turn {
            active.cancel();
            Ok(SubagentInterruptReceipt {
                previous_state: state.phase,
                interrupted: true,
            })
        } else {
            Ok(SubagentInterruptReceipt {
                previous_state: state.phase,
                interrupted: false,
            })
        }
    }
    /// Seal admission synchronously; wait outside the registry lock, then reap.
    pub fn request_close(&self, id: &str) -> Option<SubagentCloseReceipt> {
        let child = self.children.get(id)?;
        let mut state = child.state.lock().unwrap();
        state.runnable = false;
        state.phase = SubagentState::Closing;
        child.inbox.close();
        child.cancellation.cancel();
        if let Some(active) = &state.active_turn {
            active.cancel();
        }
        child.changed.notify_waiters();
        Some(SubagentCloseReceipt {
            worker: child.worker.clone(),
        })
    }
    /// Only a joined closed driver can relinquish its resident slot.
    pub fn finish_close(&mut self, id: &str) -> bool {
        let finished = self.children.get(id).is_some_and(|child| {
            child.cancellation.is_cancelled() && child.worker.clone().now_or_never().is_some()
        });
        if finished {
            self.children.remove(id);
        }
        finished
    }
    /// Test/lifecycle quiescence, distinct from the model-visible inbox wait.
    pub async fn wait_for_turn(&mut self, id: &str) -> Option<()> {
        let child = self.children.get(id)?;
        loop {
            let notified = child.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if child.cancellation.is_cancelled() {
                child.worker.clone().await;
                return Some(());
            }
            let state = child.state.lock().unwrap();
            let finished = matches!(state.phase, SubagentState::Idle | SubagentState::Failed)
                && (!state.runnable || !child.inbox.has_pending_trigger());
            drop(state);
            if finished {
                return Some(());
            }
            notified.await;
        }
    }
    pub async fn close(&mut self, id: &str) -> Option<()> {
        self.request_close(id)?.wait().await;
        self.finish_close(id);
        Some(())
    }
    pub async fn shutdown(&mut self) {
        self.parent_inbox.close();
        let ids: Vec<_> = self.children.keys().cloned().collect();
        let receipts: Vec<_> = ids.iter().filter_map(|id| self.request_close(id)).collect();
        for receipt in receipts {
            receipt.wait().await;
        }
        for id in ids {
            self.finish_close(&id);
        }
    }
}
fn close_failed_input(state: &Mutex<ChildState>, inbox: &CollaborationInbox) -> Vec<String> {
    state.lock().unwrap().runnable = false;
    // send may already have passed the runnable check. Closing the mailbox
    // linearizes against its admission under the mailbox's own lock: earlier
    // accepted triggers are drained below, later admissions are rejected.
    inbox.close();
    inbox.fail_pending_triggers()
}

// Preserve safe typed outcomes, never the request, provider body or diagnosis text.
fn child_failure_code(error: &TurnError) -> &'static str {
    use crate::{GeminiFailureReason, ModelErrorKind, ModelErrorReason, ModelFailureFacts};
    match error {
        TurnError::Model {
            facts:
                Some(ModelFailureFacts::Gemini {
                    reason: GeminiFailureReason::ProjectOrBilling | GeminiFailureReason::ApiDisabled,
                    ..
                }),
            ..
        } => "model_service_failed",
        TurnError::Model {
            facts:
                Some(ModelFailureFacts::Gemini {
                    reason:
                        GeminiFailureReason::InvalidCredential
                        | GeminiFailureReason::CredentialPermission,
                    ..
                }),
            ..
        } => "model_authentication_failed",
        TurnError::Model {
            reason: Some(ModelErrorReason::ProviderQuotaExhausted),
            ..
        }
        | TurnError::Model {
            facts: Some(ModelFailureFacts::SiwcUsageLimitExceeded),
            ..
        } => "model_quota_exhausted",
        TurnError::Model {
            kind: ModelErrorKind::RateLimited,
            ..
        } => "model_rate_limited",
        TurnError::Model {
            kind: ModelErrorKind::Authentication,
            ..
        } => "model_authentication_failed",
        TurnError::Model {
            kind: ModelErrorKind::DeadlineExceeded,
            ..
        } => "model_deadline_exceeded",
        TurnError::Model {
            kind: ModelErrorKind::InvalidResponse,
            ..
        } => "model_invalid_response",
        TurnError::Model {
            reason: Some(ModelErrorReason::OutputLimitReached),
            ..
        } => "model_output_limit_reached",
        TurnError::Model {
            reason: Some(ModelErrorReason::ContextWindowExceeded),
            ..
        } => "model_context_window_exceeded",
        TurnError::Model {
            reason: Some(ModelErrorReason::ModelRefusal),
            ..
        } => "model_refusal",
        TurnError::Model {
            reason: Some(ModelErrorReason::ProviderPaused),
            ..
        } => "model_provider_paused",
        TurnError::Model {
            reason: Some(ModelErrorReason::MalformedFunctionCall),
            ..
        } => "model_malformed_function_call",
        TurnError::Model {
            reason: Some(ModelErrorReason::ResponsesServiceFailure),
            ..
        } => "model_service_failed",
        _ => "turn_failed",
    }
}

#[test]
fn execution_notice_uses_gemini_failure_facts_instead_of_diagnostics() {
    use crate::{GeminiFailureReason, ModelErrorKind, ModelFailureFacts};
    for (reason, code) in [
        (
            GeminiFailureReason::ProjectOrBilling,
            "model_service_failed",
        ),
        (
            GeminiFailureReason::CredentialPermission,
            "model_authentication_failed",
        ),
    ] {
        let error = TurnError::Model {
            kind: ModelErrorKind::Authentication,
            reason: None,
            diagnostic: "rate limit".into(),
            facts: Some(ModelFailureFacts::Gemini {
                status: Some(403),
                reason,
            }),
        };
        assert_eq!(child_failure_code(&error), code);
    }
}

#[allow(clippy::too_many_arguments)]
async fn drive_child<M, T, C>(
    mut agent: Agent<M, T, C>,
    identity: SessionIdentity,
    initial: Option<(
        TurnInput,
        CollaborationSource,
        oneshot::Sender<()>,
        TurnCancellation,
    )>,
    state: Arc<Mutex<ChildState>>,
    changed: Arc<Notify>,
    inbox: CollaborationInbox,
    parent: CollaborationInbox,
    cancellation: TurnCancellation,
) where
    M: Model + Send + 'static,
    T: ToolExecutor + Send + 'static,
    C: Compactor + Send + 'static,
{
    let mut initial = initial;
    let mut notification_sequence = 0_u64;
    loop {
        let mut receipt = TurnExecutionReceipt::default();
        let (initial_trigger, outcome) = if let Some((input, source, committed, token)) =
            initial.take()
        {
            let trigger = input.id().to_owned();
            let committed_state = state.clone();
            let committed_changed = changed.clone();
            let result = AssertUnwindSafe(agent.run_turn_with_initial_commit(
                input,
                &token,
                &mut receipt,
                move |_| {
                    {
                        let mut state = committed_state.lock().unwrap();
                        state.committed = true;
                        if state.phase != SubagentState::Closing {
                            state.phase = SubagentState::Running;
                        }
                    }
                    committed_changed.notify_waiters();
                    let _ = committed.send(());
                },
                Some(source),
            ))
            .catch_unwind()
            .await;
            (Some(trigger), result)
        } else {
            let Some(token) = next_child_turn(&state, &changed, &inbox, &cancellation).await else {
                break;
            };
            let result =
                AssertUnwindSafe(agent.run_collaboration_turn_with_receipt(&token, &mut receipt))
                    .catch_unwind()
                    .await;
            (None, result)
        };
        let panicked = outcome.is_err();
        let result = outcome.unwrap_or(Err(TurnError::SessionUnavailableAfterPersistenceFailure));
        notification_sequence += 1;
        let mut sampled_ids = inbox.take_sampled_trigger_ids();
        let request_covered = !sampled_ids.is_empty()
            || (initial_trigger.is_some() && receipt.model_sampling_started());
        let mut recorded_ids = sampled_ids.clone();
        let mut trigger_ids = sampled_ids.clone();
        if let Some(id) = initial_trigger {
            if state.lock().unwrap().committed {
                recorded_ids.insert(0, id.clone());
            }
            if receipt.model_sampling_started() {
                sampled_ids.insert(0, id.clone());
            }
            trigger_ids.insert(0, id);
        }
        let unavailable = panicked || agent.is_unavailable();
        let recorded_unsampled = || {
            inbox
                .recorded_unsampled_positions()
                .into_iter()
                .filter(|(_, msg)| msg.kind == CollaborationKind::Trigger)
                .map(|(_, msg)| msg.id)
        };
        if unavailable {
            recorded_ids.extend(recorded_unsampled());
            trigger_ids.extend(close_failed_input(&state, &inbox));
        } else if result.is_err()
            && !matches!(result, Err(TurnError::Cancelled))
            && !request_covered
        {
            recorded_ids.extend(recorded_unsampled());
            trigger_ids.extend(inbox.fail_pending_triggers());
        }
        let turn_id = receipt.started_turn().map(crate::TurnId::value);
        let notification_key = turn_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| format!("not-started-{notification_sequence}"));
        let mut content = match &result {
            Ok(answer) => serde_json::json!({"status":"completed","content":answer.content()}),
            Err(TurnError::Cancelled) => serde_json::json!({"status":"cancelled"}),
            Err(error) => {
                let code = if panicked {
                    "worker_failed"
                } else if unavailable {
                    "session_unavailable"
                } else {
                    child_failure_code(error)
                };
                let mut result = serde_json::json!({"status": "failed", "error_code": code});
                if let Some(step) = receipt.last_persisted_tool_step() {
                    result["last_persisted_tool_step"] = serde_json::json!(step.value());
                }
                receipt.attach_execution(&mut result);
                result
            }
        };
        if let Some(worktree) = agent.finish_worktree() {
            content["worktree"] = worktree;
        }
        if !recorded_ids.is_empty() {
            content["recorded_trigger_ids"] = serde_json::json!(recorded_ids);
        }
        if !sampled_ids.is_empty() {
            content["sampled_trigger_ids"] = serde_json::json!(sampled_ids);
        }
        let notification = CollaborationMessage {
            id: format!(
                "{}:{}:turn:{}",
                identity.thread_id().as_str(),
                identity.session_id().as_str(),
                notification_key
            ),
            source: CollaborationSource {
                thread_id: identity.thread_id().as_str().into(),
                session_id: identity.session_id().as_str().into(),
                turn_id,
            },
            kind: CollaborationKind::Result,
            content: content.to_string(),
            trigger_ids,
        };
        {
            let mut state = state.lock().unwrap();
            state.active_turn = None;
            // Failure before Start does not invalidate a previous durable boundary.
            state.terminal_durable = !unavailable && (turn_id.is_some() || state.terminal_durable);
            state.local_delivery_pending = agent.has_pending_child_command_delivery();
            state.phase = if cancellation.is_cancelled() {
                SubagentState::Closing
            } else if result.is_ok() || matches!(result, Err(TurnError::Cancelled)) {
                SubagentState::Idle
            } else {
                SubagentState::Failed
            };
            state.runnable = !unavailable && !cancellation.is_cancelled();
            // A parent awakened by the terminal notice must see the seat
            // already released (or the legitimately reserved successor).
            state.notification_delivered = Some(parent.send(notification).is_ok());
        }
        changed.notify_waiters();
        if unavailable || cancellation.is_cancelled() {
            break;
        }
    }
    if cancellation.is_cancelled() {
        let recorded_ids: Vec<_> = inbox
            .recorded_unsampled_positions()
            .into_iter()
            .filter(|(_, msg)| msg.kind == CollaborationKind::Trigger)
            .map(|(_, msg)| msg.id)
            .collect();
        let trigger_ids = inbox.fail_pending_triggers();
        if !trigger_ids.is_empty() {
            let mut detail =
                serde_json::json!({"status":"failed","error_code":"child_closed_before_sampling"});
            if !recorded_ids.is_empty() {
                detail["recorded_trigger_ids"] = serde_json::json!(recorded_ids);
            }
            let _ = parent.send(CollaborationMessage {
                id: format!(
                    "{}:{}:closed-pending",
                    identity.thread_id().as_str(),
                    identity.session_id().as_str()
                ),
                source: CollaborationSource {
                    thread_id: identity.thread_id().as_str().to_owned(),
                    session_id: identity.session_id().as_str().to_owned(),
                    turn_id: None,
                },
                kind: CollaborationKind::Result,
                content: detail.to_string(),
                trigger_ids,
            });
        }
    }
}
/// Shared admission boundary for initial restored work and all later Turns.
async fn next_child_turn(
    state: &Mutex<ChildState>,
    changed: &Notify,
    inbox: &CollaborationInbox,
    cancellation: &TurnCancellation,
) -> Option<TurnCancellation> {
    loop {
        let activity = inbox.activity();
        if cancellation.is_cancelled() {
            return None;
        }
        if inbox.has_pending_trigger() {
            break;
        }
        tokio::select! { _ = cancellation.cancelled() => return None, _ = inbox.changed(activity) => {} }
    }
    let token = {
        let mut state = state.lock().unwrap();
        if cancellation.is_cancelled() {
            return None;
        }
        let token = TurnCancellation::new();
        state.active_turn = Some(token.clone());
        state.phase = SubagentState::Running;
        token
    };
    changed.notify_waiters();
    Some(token)
}
impl<M: Send + 'static, T: Send + 'static, C: Send + 'static> Drop for SubagentRuntime<M, T, C> {
    fn drop(&mut self) {
        self.parent_inbox.close();
        let mut workers = Vec::new();
        for (_, child) in std::mem::take(&mut self.children) {
            child.inbox.close();
            child.cancellation.cancel();
            if let Some(active) = &child.state.lock().unwrap().active_turn {
                active.cancel();
            }
            workers.push((child.worker, child.abort));
        }
        if workers.is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for (worker, _) in workers {
                    worker.await;
                }
            });
        } else {
            for (_, abort) in workers {
                abort.abort();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        AgentLimits, JsonlThreadStore, ModelError, ModelRequest, ModelResponse, NoCompactor,
        NoTools, RepositoryBinding,
    };

    struct MustNotSample;
    impl Model for MustNotSample {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            panic!("failed initial commit must prevent sampling")
        }
    }

    async fn initial_persistence_failure(append_limit: usize, expected_turn: Option<u64>) {
        let root = std::env::temp_dir().join(crate::logging::new_operation_id());
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let repo = RepositoryBinding::new(root.join("repo")).unwrap();
        let mut store = JsonlThreadStore::create(root.join("child.jsonl"), "child", &repo).unwrap();
        store.fail_after_successful_appends(append_limit);
        let mut runtime = SubagentRuntime::<MustNotSample, NoTools, NoCompactor>::new(
            "parent",
            1,
            ToolExecutionRuntime::new(2),
        );
        let result = runtime
            .create(
                "research",
                SessionIdentity::new("child", "session").unwrap(),
                TurnInput::new("initial", "investigate").unwrap(),
                |identity| {
                    Ok(Agent::new(
                        MustNotSample,
                        AgentLimits::new(2, 100000).unwrap(),
                        identity,
                    )
                    .with_thread_store(store)
                    .unwrap())
                },
            )
            .await;
        assert_eq!(result, Err(SubagentCreationError::InitialInputNotCommitted));
        assert!(runtime.list().is_empty());
        let notices = runtime.parent_inbox.unrecorded();
        assert_eq!(notices.len(), 1);
        let notice = &notices[0];
        assert_eq!(notice.source.turn_id, expected_turn);
        assert_eq!(notice.trigger_ids, ["initial"]);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&notice.content).unwrap(),
            serde_json::json!({"status":"failed","error_code":"session_unavailable"})
        );
        let facts = persisted_turn_facts(&root.join("child.jsonl"));
        let starts: Vec<_> = facts
            .iter()
            .filter(|(_, kind)| kind == "turn_started")
            .map(|(id, _)| *id)
            .collect();
        assert_eq!(starts, expected_turn.into_iter().collect::<Vec<_>>());
        assert!(
            !facts
                .iter()
                .any(|(_, kind)| kind == "user_message_submitted")
        );
        drop(runtime);
        std::fs::remove_dir_all(root).unwrap();
    }
    fn persisted_turn_facts(path: &std::path::Path) -> Vec<(u64, String)> {
        std::fs::read_to_string(path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .filter_map(|record| {
                Some((
                    record["turn_id"].as_u64()?,
                    record["event"].as_str()?.to_owned(),
                ))
            })
            .collect()
    }

    #[tokio::test]
    async fn initial_persistence_failure_joins_and_releases_capacity() {
        // TurnStarted is durable; the subsequent initial input append fails.
        initial_persistence_failure(1, Some(1)).await;
    }

    #[tokio::test]
    async fn start_persistence_failure_does_not_report_an_allocated_turn() {
        initial_persistence_failure(0, None).await;
    }

    struct PanicOnSample {
        current: u64,
        fail_at: u64,
    }
    impl Model for PanicOnSample {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.current += 1;
            assert_ne!(self.current, self.fail_at, "injected sampling panic");
            Ok(ModelResponse::FinalText("done".into()))
        }
    }

    #[tokio::test]
    async fn sampling_panic_keeps_durable_turn_and_trigger_for_initial_and_followup() {
        for failed_turn in [1, 2] {
            let root = std::env::temp_dir().join(crate::logging::new_operation_id());
            std::fs::create_dir_all(root.join("repo")).unwrap();
            let repo = RepositoryBinding::new(root.join("repo")).unwrap();
            let path = root.join("child.jsonl");
            let store = JsonlThreadStore::create(&path, "child", &repo).unwrap();
            let mut runtime = SubagentRuntime::<PanicOnSample, NoTools, NoCompactor>::new(
                "parent",
                1,
                ToolExecutionRuntime::new(1),
            );
            runtime
                .create(
                    "child",
                    SessionIdentity::new("child", "session").unwrap(),
                    TurnInput::new("initial", "work").unwrap(),
                    |identity| {
                        Ok(Agent::new(
                            PanicOnSample {
                                current: 0,
                                fail_at: failed_turn,
                            },
                            AgentLimits::new(2, 100000).unwrap(),
                            identity,
                        )
                        .with_thread_store(store)
                        .unwrap())
                    },
                )
                .await
                .unwrap();
            runtime.wait_for_turn("child").await.unwrap();
            let followup = CollaborationMessage {
                id: "followup".into(),
                source: CollaborationSource {
                    thread_id: "parent".into(),
                    session_id: "parent-session".into(),
                    turn_id: Some(1),
                },
                kind: CollaborationKind::Trigger,
                content: "continue".into(),
                trigger_ids: vec![],
            };
            if failed_turn == 2 {
                runtime.send("child", followup.clone()).unwrap();
                runtime.wait_for_turn("child").await.unwrap();
            }

            let notices = runtime.parent_inbox.unrecorded();
            assert_eq!(notices.len() as u64, failed_turn);
            let notice = notices.last().unwrap();
            assert_eq!(notice.source.turn_id, Some(failed_turn));
            assert_eq!(notice.id, format!("child:session:turn:{failed_turn}"));
            assert_eq!(
                notice.trigger_ids,
                [if failed_turn == 1 {
                    "initial"
                } else {
                    "followup"
                }]
            );
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&notice.content).unwrap(),
                serde_json::json!({"status":"failed","error_code":"worker_failed",
                    "recorded_trigger_ids":notice.trigger_ids,"sampled_trigger_ids":notice.trigger_ids})
            );
            assert_eq!(runtime.list()[0].state, SubagentState::Failed);
            assert_eq!(
                runtime.send("child", followup),
                Err(SubagentMessageError::Unavailable)
            );
            runtime.shutdown().await;
            let facts = persisted_turn_facts(&path);
            assert!(facts.contains(&(failed_turn, "turn_started".into())));
            assert!(facts.contains(&(1, "collaboration_message".into())));
            assert!(!facts.contains(&(1, "user_message_submitted".into())));

            assert!(!facts.iter().any(|(id, kind)| {
                *id == failed_turn
                    && matches!(
                        kind.as_str(),
                        "turn_completed" | "turn_failed" | "turn_cancelled"
                    )
            }));
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    struct AnswerModel;
    impl Model for AnswerModel {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse::FinalText("done".into()))
        }
    }

    #[tokio::test]
    async fn cancelled_before_start_does_not_reuse_the_previous_turn() {
        let root = std::env::temp_dir().join(crate::logging::new_operation_id());
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let repo = RepositoryBinding::new(root.join("repo")).unwrap();
        let path = root.join("child.jsonl");
        let store = JsonlThreadStore::create(&path, "child", &repo).unwrap();
        let limits = AgentLimits::new(2, 100000).unwrap();
        let old_identity = SessionIdentity::new("child", "old-session").unwrap();
        let mut previous = Agent::new(AnswerModel, limits, old_identity.clone())
            .with_thread_store(store)
            .unwrap();
        previous.run_turn("previous completed work").await.unwrap();
        let before = std::fs::read(&path).unwrap();
        assert_pre_start_cancellation(previous, old_identity).await;

        let restored_identity = SessionIdentity::new("child", "restored-session").unwrap();
        let restored = Agent::new(AnswerModel, limits, restored_identity.clone())
            .with_thread_store(JsonlThreadStore::open(&path).unwrap())
            .unwrap();
        assert_pre_start_cancellation(restored, restored_identity).await;
        assert_eq!(std::fs::read(&path).unwrap(), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    async fn assert_pre_start_cancellation(
        agent: Agent<AnswerModel, NoTools, NoCompactor>,
        identity: SessionIdentity,
    ) {
        let session = identity.session_id().as_str().to_owned();
        let parent = CollaborationInbox::default();
        let (commit, acknowledged) = oneshot::channel();
        let attempt = TurnCancellation::new();
        attempt.cancel();
        let driver = TurnCancellation::new();
        driver.cancel(); // the child only needs to close this one already accepted attempt
        let state = Arc::new(Mutex::new(ChildState {
            phase: SubagentState::Creating,
            committed: false,
            runnable: true,
            notification_delivered: None,
            active_turn: Some(attempt.clone()),
            terminal_durable: false,
            local_delivery_pending: false,
        }));
        drive_child(
            agent,
            identity,
            Some((
                TurnInput::new("new", "new work").unwrap(),
                CollaborationSource {
                    thread_id: "parent".into(),
                    session_id: "parent-session".into(),
                    turn_id: Some(1),
                },
                commit,
                attempt,
            )),
            state,
            Arc::new(Notify::new()),
            CollaborationInbox::default(),
            parent.clone(),
            driver,
        )
        .await;
        assert!(acknowledged.await.is_err());
        let notices = parent.unrecorded();
        assert_eq!(notices.len(), 1);
        let notice = &notices[0];
        assert_eq!(notice.source.turn_id, None);
        assert_eq!(notice.source.session_id, session);
        assert_eq!(notice.id, format!("child:{session}:turn:not-started-1"));
        assert_eq!(notice.trigger_ids, ["new"]);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&notice.content).unwrap(),
            serde_json::json!({"status":"cancelled"})
        );
    }

    #[tokio::test]
    async fn persistence_fail_stop_retains_identity_and_rejects_more_work() {
        let root = std::env::temp_dir().join(crate::logging::new_operation_id());
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let repo = RepositoryBinding::new(root.join("repo")).unwrap();
        let mut store = JsonlThreadStore::create(root.join("child.jsonl"), "child", &repo).unwrap();
        store.fail_after_successful_appends(2);
        let mut runtime = SubagentRuntime::<AnswerModel, NoTools, NoCompactor>::new(
            "parent",
            1,
            ToolExecutionRuntime::new(2),
        );
        runtime
            .create(
                "child",
                SessionIdentity::new("child", "session").unwrap(),
                TurnInput::new("initial", "work").unwrap(),
                |identity| {
                    Ok(
                        Agent::new(AnswerModel, AgentLimits::new(2, 100000).unwrap(), identity)
                            .with_thread_store(store)
                            .unwrap(),
                    )
                },
            )
            .await
            .unwrap();
        runtime.wait_for_turn("child").await.unwrap();
        assert_eq!(runtime.list()[0].state, SubagentState::Failed);
        let followup = CollaborationMessage {
            id: "later".into(),
            source: CollaborationSource {
                thread_id: "parent".into(),
                session_id: "parent-session".into(),
                turn_id: Some(1),
            },
            kind: CollaborationKind::Trigger,
            content: "continue".into(),
            trigger_ids: vec![],
        };
        assert_eq!(
            runtime.send("child", followup),
            Err(SubagentMessageError::Unavailable)
        );
        assert_eq!(runtime.list().len(), 1);
        runtime.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn failed_driver_seals_admission_before_collecting_unfulfilled_triggers() {
        let state = Mutex::new(ChildState {
            phase: SubagentState::Running,
            committed: true,
            runnable: true,
            notification_delivered: None,
            active_turn: None,
            terminal_durable: false,
            local_delivery_pending: false,
        });
        let inbox = CollaborationInbox::default();
        let trigger = |id: &str| CollaborationMessage {
            id: id.into(),
            source: CollaborationSource {
                thread_id: "parent".into(),
                session_id: "parent-session".into(),
                turn_id: Some(1),
            },
            kind: CollaborationKind::Trigger,
            content: "work".into(),
            trigger_ids: vec![],
        };
        inbox.send(trigger("before-stop")).unwrap();
        // Simulate send's runnable check occurring before fail-stop. It may only
        // resume its inbox admission after the driver's pending collection.
        assert!(state.lock().unwrap().runnable);
        let failed_ids = close_failed_input(&state, &inbox);
        assert_eq!(failed_ids, ["before-stop"]);
        assert_eq!(
            inbox.send(trigger("racing-send")),
            Err(CollaborationError::Closed)
        );
        assert!(!state.lock().unwrap().runnable);
        assert!(!inbox.has_pending_trigger());
    }
    struct InterruptBeforeRequest {
        state: Arc<Mutex<Option<Arc<Mutex<ChildState>>>>>,
        inbox: CollaborationInbox,
    }
    impl crate::RunObserver for InterruptBeforeRequest {
        fn observe(
            &mut self,
            observation: &crate::RunObservation,
        ) -> Result<(), crate::ObservationDeliveryError> {
            if let crate::RunObservation::Trace(record) = observation {
                if record.turn_id().value() == 2
                    && matches!(record.event(), crate::TraceEvent::ModelRequested { .. })
                {
                    self.state
                        .lock()
                        .unwrap()
                        .as_ref()
                        .unwrap()
                        .lock()
                        .unwrap()
                        .active_turn
                        .as_ref()
                        .unwrap()
                        .cancel();
                    self.inbox
                        .send(CollaborationMessage {
                            id: "after-interrupt".into(),
                            source: CollaborationSource {
                                thread_id: "parent".into(),
                                session_id: "p-session".into(),
                                turn_id: Some(1),
                            },
                            kind: CollaborationKind::Trigger,
                            content: "new work".into(),
                            trigger_ids: vec![],
                        })
                        .unwrap();
                }
            }
            Ok(())
        }
    }
    #[tokio::test]
    async fn pre_sampling_interrupt_does_not_fail_new_unsampled_trigger() {
        let state = Arc::new(Mutex::new(None));
        let mut runtime = SubagentRuntime::<AnswerModel, NoTools, NoCompactor>::new(
            "parent",
            1,
            ToolExecutionRuntime::new(1),
        );
        runtime
            .create_with_inbox(
                "child",
                SessionIdentity::new("child", "session").unwrap(),
                TurnInput::new("initial", "work").unwrap(),
                |identity, inbox| {
                    Ok(
                        Agent::new(AnswerModel, AgentLimits::new(3, 100000).unwrap(), identity)
                            .with_run_observer(InterruptBeforeRequest {
                                state: state.clone(),
                                inbox,
                            }),
                    )
                },
            )
            .await
            .unwrap();
        runtime.wait_for_turn("child").await.unwrap();
        *state.lock().unwrap() = Some(runtime.children.get("child").unwrap().state.clone());
        runtime
            .send(
                "child",
                CollaborationMessage {
                    id: "second-turn".into(),
                    source: CollaborationSource {
                        thread_id: "parent".into(),
                        session_id: "p-session".into(),
                        turn_id: Some(1),
                    },
                    kind: CollaborationKind::Trigger,
                    content: "work two".into(),
                    trigger_ids: vec![],
                },
            )
            .unwrap();
        runtime.wait_for_turn("child").await.unwrap();
        let messages = runtime.parent_inbox.unrecorded();
        assert!(
            messages
                .iter()
                .any(|message| message.source.turn_id == Some(3)
                    && message.trigger_ids.iter().any(|id| id == "after-interrupt")),
            "new work must complete in a fresh Turn after cancellation"
        );
        runtime.shutdown().await;
    }
    #[tokio::test]
    async fn rejected_preparation_does_not_pin_a_prior_durable_child() {
        use std::sync::atomic::{AtomicBool, Ordering};
        struct PreparationGate(Arc<AtomicBool>);
        impl ToolExecutor for PreparationGate {
            fn refresh_project_instructions(
                &mut self,
            ) -> Result<(), crate::project_instructions::InstructionLoadError> {
                if self.0.load(Ordering::SeqCst) {
                    return Err(crate::project_instructions::InstructionLoadError {
                        path: "AGENTS.md".into(),
                        cause: crate::repository::RepositoryError::AccessDenied,
                    });
                }
                Ok(())
            }
            fn idle_child_unload_check(&self) -> Option<Arc<dyn Fn() -> bool + Send + Sync>> {
                Some(Arc::new(|| true))
            }
            fn prepare(&mut self, _: &str, _: &str) -> crate::ToolJob {
                panic!("this fixture uses no tools")
            }
        }
        let root = std::env::temp_dir().join(crate::logging::new_operation_id());
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let repo = RepositoryBinding::new(root.join("repo")).unwrap();
        let mut runtime = SubagentRuntime::<AnswerModel, PreparationGate, NoCompactor>::new(
            "parent",
            1,
            ToolExecutionRuntime::new(1),
        );
        let failure = Arc::new(AtomicBool::new(false));
        for id in ["a", "b"] {
            let path = root.join(format!("{id}.jsonl"));
            let gate = if id == "a" {
                failure.clone()
            } else {
                Arc::new(AtomicBool::new(false))
            };
            runtime
                .create(
                    id,
                    SessionIdentity::new(id, format!("{id}-session")).unwrap(),
                    TurnInput::new("initial", "test").unwrap(),
                    |identity| {
                        let store = JsonlThreadStore::create(&path, id, &repo).unwrap();
                        Ok(Agent::with_tool_executor(
                            AnswerModel,
                            PreparationGate(gate),
                            AgentLimits::new(2, 100_000).unwrap(),
                            identity,
                        )
                        .with_thread_store(store)
                        .unwrap())
                    },
                )
                .await
                .unwrap();
            runtime.wait_for_turn(id).await.unwrap();
            if id == "a" {
                failure.store(true, Ordering::SeqCst);
                runtime
                    .send(
                        "a",
                        CollaborationMessage {
                            id: "fails-before-start".into(),
                            source: CollaborationSource {
                                thread_id: "parent".into(),
                                session_id: "p-session".into(),
                                turn_id: Some(1),
                            },
                            kind: CollaborationKind::Trigger,
                            content: "second task".into(),
                            trigger_ids: vec![],
                        },
                    )
                    .unwrap();
                runtime.wait_for_turn("a").await.unwrap();
                let messages = runtime.parent_inbox().unrecorded();
                let rejected = messages
                    .iter()
                    .find(|m| m.trigger_ids == ["fails-before-start"])
                    .unwrap();
                assert_eq!(rejected.source.turn_id, None);
                let content: serde_json::Value = serde_json::from_str(&rejected.content).unwrap();
                assert_eq!(content["status"], "failed");
                assert!(
                    content.get("sampled_trigger_ids").is_none()
                        && content.get("recorded_trigger_ids").is_none()
                );
            }
        }
        assert!(runtime.read_handle("a").is_none());
        assert_eq!(
            persisted_turn_facts(&root.join("a.jsonl"))
                .iter()
                .filter(|(_, kind)| kind == "turn_started")
                .count(),
            1
        );
        assert!(
            JsonlThreadStore::open(root.join("a.jsonl")).is_ok(),
            "old writer joined"
        );
        runtime.shutdown().await;
        std::fs::remove_dir_all(root).unwrap();
    }
}
