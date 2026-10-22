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
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex};
use tokio::sync::{Notify, oneshot};
use tokio::task::JoinHandle;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SubagentState {
    Creating,
    Running,
    Idle,
    Failed,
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
struct Child {
    info: SubagentInfo,
    state: Arc<Mutex<ChildState>>,
    changed: Arc<Notify>,
    inbox: CollaborationInbox,
    cancellation: TurnCancellation,
    worker: Option<JoinHandle<()>>,
}
struct ChildState {
    phase: SubagentState,
    committed: bool,
    runnable: bool,
    notification_delivered: Option<bool>,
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
        self.reap_failed_creations().await;
        let name = name.into();
        if name.trim().is_empty() {
            return Err(SubagentCreationError::InvalidName);
        }
        let id = identity.thread_id().as_str().to_owned();
        if id == self.parent_thread_id || self.children.contains_key(&id) {
            return Err(SubagentCreationError::DuplicateIdentity);
        }
        if self.children.values().any(|child| child.info.name == name) {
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
        let state = Arc::new(Mutex::new(ChildState {
            phase: SubagentState::Creating,
            committed: false,
            runnable: true,
            notification_delivered: None,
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
                input,
                sender,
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
                state.phase = SubagentState::Failed;
                state.runnable = false;
                state.notification_delivered = Some(delivered);
            }
            worker_inbox.close();
            worker_state.lock().unwrap().runnable = false;
            worker_changed.notify_waiters();
        });
        let info = SubagentInfo {
            parent_thread_id: self.parent_thread_id.clone(),
            thread_id: id.clone(),
            name,
            state: SubagentState::Creating,
            last_notification_delivered: None,
        };
        self.children.insert(
            id.clone(),
            Child {
                info,
                state,
                changed,
                inbox,
                cancellation,
                worker: Some(worker),
            },
        );
        let child = self.children.get_mut(&id).unwrap();
        let committed = tokio::select! {
            biased;
            _ = child.worker.as_mut().unwrap() => { child.worker = None; child.state.lock().unwrap().committed },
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
    async fn reap_failed_creations(&mut self) {
        let ids: Vec<_> = self
            .children
            .iter()
            .filter(|(_, child)| {
                !child.state.lock().unwrap().committed
                    && child.worker.as_ref().is_some_and(JoinHandle::is_finished)
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in ids {
            self.close(&id).await;
        }
    }
    /// Test/lifecycle quiescence, distinct from the model-visible inbox wait.
    pub async fn wait_for_turn(&mut self, id: &str) -> Option<()> {
        let child = self.children.get(id)?;
        loop {
            let notified = child.changed.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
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
        let child = self.children.get_mut(id)?;
        child.inbox.close();
        child.cancellation.cancel();
        if let Some(worker) = child.worker.take() {
            let _ = worker.await;
        }
        self.children.remove(id);
        Some(())
    }
    pub async fn shutdown(&mut self) {
        self.parent_inbox.close();
        for child in self.children.values() {
            child.inbox.close();
            child.cancellation.cancel();
        }
        let ids: Vec<_> = self.children.keys().cloned().collect();
        for id in ids {
            self.close(&id).await;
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
    initial: TurnInput,
    committed: oneshot::Sender<()>,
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
    let initial_id = initial.id().to_owned();
    let committed_state = state.clone();
    let committed_changed = changed.clone();
    let initial_turn =
        AssertUnwindSafe(
            agent.run_turn_with_initial_commit(initial, &cancellation, move |_| {
                {
                    let mut state = committed_state.lock().unwrap();
                    state.committed = true;
                    state.phase = SubagentState::Running;
                }
                committed_changed.notify_waiters();
                let _ = committed.send(());
            }),
        )
        .catch_unwind()
        .await;
    let mut panicked = initial_turn.is_err();
    let mut result =
        initial_turn.unwrap_or(Err(TurnError::SessionUnavailableAfterPersistenceFailure));
    let mut initial_trigger = Some(initial_id);
    loop {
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
        } else if result.is_err() && !sampled {
            trigger_ids.extend(inbox.fail_pending_triggers());
        }
        let turn_id = agent
            .trace_records()
            .first()
            .map(|record| record.turn_id().value());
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
                    turn_id.unwrap_or(0)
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
            state.phase = if result.is_ok() {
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
        loop {
            let activity = inbox.activity();
            if inbox.has_pending_trigger() {
                break;
            }
            tokio::select! { _ = cancellation.cancelled() => return, _ = inbox.changed(activity) => {} }
        }
        if cancellation.is_cancelled() {
            break;
        }
        state.lock().unwrap().phase = SubagentState::Running;
        changed.notify_waiters();
        let outcome = AssertUnwindSafe(agent.run_collaboration_turn(&cancellation))
            .catch_unwind()
            .await;
        panicked = outcome.is_err();
        result = outcome.unwrap_or(Err(TurnError::SessionUnavailableAfterPersistenceFailure));
    }
}
impl<M: Send + 'static, T: Send + 'static, C: Send + 'static> Drop for SubagentRuntime<M, T, C> {
    fn drop(&mut self) {
        self.parent_inbox.close();
        let mut workers = Vec::new();
        for (_, mut child) in std::mem::take(&mut self.children) {
            child.inbox.close();
            child.cancellation.cancel();
            if let Some(worker) = child.worker.take() {
                workers.push(worker);
            }
        }
        if workers.is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            handle.spawn(async move {
                for worker in workers {
                    let _ = worker.await;
                }
            });
        } else {
            for worker in workers {
                worker.abort();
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
}
