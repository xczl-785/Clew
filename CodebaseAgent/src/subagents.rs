//! The collaboration owner retains children across Turns; only each driver owns its Agent.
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
    InvalidName,
    DuplicateIdentity,
    DuplicateName,
    IdentityMismatch,
    Preparation(String),
    InitialInputNotCommitted,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SubagentMessageError {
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
}
/// Registration is short-lived. Drivers and inbox subscriptions do not borrow this owner.
pub struct SubagentRuntime<M: Send + 'static, T: Send + 'static, C: Send + 'static> {
    parent_thread_id: String,
    maximum: usize,
    tools: ToolExecutionRuntime,
    children: BTreeMap<String, Child>,
    parent_inbox: CollaborationInbox,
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
            parent_inbox: CollaborationInbox::default(),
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
        let child = self
            .children
            .get(id)
            .ok_or(SubagentMessageError::UnknownChild)?;
        if !child.state.lock().unwrap().runnable || child.cancellation.is_cancelled() {
            return Err(SubagentMessageError::Unavailable);
        }
        child
            .inbox
            .send(message)
            .map_err(SubagentMessageError::Inbox)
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
        let (id, receiver) = self.register(name.into(), identity, Some(input), factory)?;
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
    fn register(
        &mut self,
        name: String,
        identity: SessionIdentity,
        initial: Option<TurnInput>,
        factory: impl FnOnce(SessionIdentity, CollaborationInbox) -> Result<Agent<M, T, C>, String>,
    ) -> Result<(String, oneshot::Receiver<()>), SubagentCreationError> {
        self.reap_finished();
        if name.trim().is_empty() {
            return Err(SubagentCreationError::InvalidName);
        }
        let id = identity.thread_id().as_str().to_owned();
        if id == self.parent_thread_id || self.children.contains_key(&id) {
            return Err(SubagentCreationError::DuplicateIdentity);
        }
        if initial.is_some() && self.children.values().any(|child| child.info.name == name) {
            return Err(SubagentCreationError::DuplicateName);
        }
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
            notification_delivered: None,
            active_turn: initial_cancellation.clone(),
        }));
        let changed = Arc::new(Notify::new());
        let cancellation = TurnCancellation::new();
        let (sender, receiver) = oneshot::channel();
        let worker_state = state.clone();
        let worker_changed = changed.clone();
        let worker_inbox = inbox.clone();
        let worker_cancel = cancellation.clone();
        let parent_inbox = self.parent_inbox.clone();
        let worker = tokio::spawn(async move {
            let result = AssertUnwindSafe(drive_child(
                agent,
                identity.clone(),
                initial
                    .zip(initial_cancellation)
                    .map(|(input, cancellation)| (input, sender, cancellation)),
                worker_state.clone(),
                worker_changed.clone(),
                worker_inbox.clone(),
                parent_inbox.clone(),
                worker_cancel,
            ))
            .catch_unwind()
            .await;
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
            worker_state.lock().unwrap().runnable = false;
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

#[allow(clippy::too_many_arguments)]
async fn drive_child<M, T, C>(
    mut agent: Agent<M, T, C>,
    identity: SessionIdentity,
    initial: Option<(TurnInput, oneshot::Sender<()>, TurnCancellation)>,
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
    // A restored Agent can retain an old trace; never attribute a pre-start
    // cancellation to that previous Session/Turn.
    let mut previous_trace_turn = agent
        .trace_records()
        .first()
        .map(|record| record.turn_id().value());
    let mut initial_trigger = None;
    let initial_turn = if let Some((initial, committed, initial_cancellation)) = initial {
        initial_trigger = Some(initial.id().to_owned());
        let committed_state = state.clone();
        let committed_changed = changed.clone();
        AssertUnwindSafe(agent.run_turn_with_initial_commit(
            initial,
            &initial_cancellation,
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
        ))
        .catch_unwind()
        .await
    } else {
        let Some(token) = next_child_turn(&state, &changed, &inbox, &cancellation).await else {
            return;
        };
        AssertUnwindSafe(agent.run_collaboration_turn(&token))
            .catch_unwind()
            .await
    };
    let mut panicked = initial_turn.is_err();
    let mut result =
        initial_turn.unwrap_or(Err(TurnError::SessionUnavailableAfterPersistenceFailure));
    let mut notification_sequence = 0_u64;
    loop {
        notification_sequence += 1;
        let mut trigger_ids = inbox.take_sampled_trigger_ids();
        let sampled = !trigger_ids.is_empty()
            || (initial_trigger.is_some()
                && agent.trace_records().iter().any(|record| {
                    matches!(record.event(), crate::TraceEvent::ModelRequested { .. })
                }));
        if let Some(id) = initial_trigger.take() {
            trigger_ids.insert(0, id);
        }
        let unavailable = panicked || agent.is_unavailable();
        if unavailable {
            trigger_ids.extend(close_failed_input(&state, &inbox));
        } else if result.is_err() && !matches!(result, Err(TurnError::Cancelled)) && !sampled {
            trigger_ids.extend(inbox.fail_pending_triggers());
        }
        let trace_turn = agent
            .trace_records()
            .first()
            .map(|record| record.turn_id().value());
        // Cancellation can win before Agent opens a Turn. Its previous trace
        // then remains intact; never attribute this receipt to that older Turn.
        let turn_id = trace_turn.filter(|id| Some(*id) != previous_trace_turn);
        previous_trace_turn = trace_turn;
        let notification_key = turn_id
            .map(|id| id.to_string())
            .unwrap_or_else(|| format!("not-started-{notification_sequence}"));
        let content = match &result {
            Ok(answer) => serde_json::json!({"status":"completed","content":answer.content()}),
            Err(TurnError::Cancelled) => serde_json::json!({"status":"cancelled"}),
            Err(_) => serde_json::json!({"status":"failed","error_code":if panicked {"worker_failed"} else if unavailable {"session_unavailable"} else {"turn_failed"}}),
        }.to_string();
        let delivered = parent
            .send(CollaborationMessage {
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
                content,
                trigger_ids,
            })
            .is_ok();
        {
            let mut state = state.lock().unwrap();
            state.active_turn = None;
            state.phase = if cancellation.is_cancelled() {
                SubagentState::Closing
            } else if result.is_ok() || matches!(result, Err(TurnError::Cancelled)) {
                SubagentState::Idle
            } else {
                SubagentState::Failed
            };
            state.runnable = !unavailable && !cancellation.is_cancelled();
            state.notification_delivered = Some(delivered);
        }
        changed.notify_waiters();
        if unavailable || cancellation.is_cancelled() {
            break;
        }
        let Some(turn_cancellation) =
            next_child_turn(&state, &changed, &inbox, &cancellation).await
        else {
            break;
        };
        let outcome = AssertUnwindSafe(agent.run_collaboration_turn(&turn_cancellation))
            .catch_unwind()
            .await;
        panicked = outcome.is_err();
        result = outcome.unwrap_or(Err(TurnError::SessionUnavailableAfterPersistenceFailure));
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

    #[tokio::test]
    async fn initial_persistence_failure_joins_and_releases_capacity() {
        let root = std::env::temp_dir().join(crate::logging::new_operation_id());
        std::fs::create_dir_all(root.join("repo")).unwrap();
        let repo = RepositoryBinding::new(root.join("repo")).unwrap();
        let mut store = JsonlThreadStore::create(root.join("child.jsonl"), "child", &repo).unwrap();
        // TurnStarted succeeds; committing the initial user input fails.
        store.fail_after_successful_appends(1);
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
        assert!(
            root.join("child.jsonl").exists(),
            "failed creation retains truthful persisted facts"
        );
        drop(runtime);
        std::fs::remove_dir_all(root).unwrap();
    }
    struct AnswerModel;
    impl Model for AnswerModel {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse::FinalText("done".into()))
        }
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
}
