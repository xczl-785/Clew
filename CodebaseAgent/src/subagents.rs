//! A collaboration owner outlives parent Turns; each child still runs the ordinary Agent loop.
use crate::{
    Agent, Compactor, Model, SessionIdentity, ToolExecutionRuntime, ToolExecutor, TurnCancellation,
    TurnInput,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use tokio::sync::oneshot;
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

struct Child<M, T, C> {
    info: SubagentInfo,
    state: Arc<Mutex<ChildState>>,
    cancellation: TurnCancellation,
    worker: Option<JoinHandle<Agent<M, T, C>>>,
    idle_agent: Option<Agent<M, T, C>>,
}

impl<M, T, C> Child<M, T, C> {
    fn accept_join(&mut self, result: Result<Agent<M, T, C>, tokio::task::JoinError>) {
        self.worker = None;
        self.idle_agent = result.ok();
        if self.idle_agent.is_none() {
            self.state.lock().unwrap().phase = SubagentState::Failed;
        }
    }
}

struct ChildState {
    phase: SubagentState,
    committed: bool,
}

/// One owner serializes admission. Application adapters must dispatch creation to
/// this owner rather than make a new runtime for each parent Turn or tool call.
pub struct SubagentRuntime<M: Send + 'static, T: Send + 'static, C: Send + 'static> {
    parent_thread_id: String,
    maximum: usize,
    tools: ToolExecutionRuntime,
    children: BTreeMap<String, Child<M, T, C>>,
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
        }
    }

    pub fn list(&self) -> Vec<SubagentInfo> {
        self.children
            .values()
            .map(|child| {
                let mut info = child.info.clone();
                info.state = child.state.lock().unwrap().phase;
                if child.worker.as_ref().is_some_and(JoinHandle::is_finished)
                    && matches!(info.state, SubagentState::Creating | SubagentState::Running)
                {
                    info.state = SubagentState::Failed;
                }
                info
            })
            .collect()
    }

    /// Returns after initial input commit, never after the child business result.
    /// Dropping this future does not roll back an admitted creation: the owner
    /// keeps its worker, identity and capacity, even if the caller misses the ACK.
    pub async fn create(
        &mut self,
        name: impl Into<String>,
        identity: SessionIdentity,
        input: TurnInput,
        factory: impl FnOnce(SessionIdentity) -> Result<Agent<M, T, C>, String>,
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
        // No await occurs between admission and registration: the exclusive owner
        // reserves this slot across preparation and rejects before invoking factory.
        let agent = factory(identity.clone()).map_err(SubagentCreationError::Preparation)?;
        if agent.session_identity() != &identity {
            return Err(SubagentCreationError::IdentityMismatch);
        }
        let state = Arc::new(Mutex::new(ChildState {
            phase: SubagentState::Creating,
            committed: false,
        }));
        let (sender, receiver) = oneshot::channel();
        let mut agent = agent.with_tool_execution_runtime(self.tools.clone());
        let cancellation = TurnCancellation::new();
        let worker_cancellation = cancellation.clone();
        let worker_state = state.clone();
        let committed_state = state.clone();
        let worker = tokio::spawn(async move {
            let result = agent
                .run_turn_with_initial_commit(input, &worker_cancellation, move |_| {
                    let mut state = committed_state.lock().unwrap();
                    state.committed = true;
                    state.phase = SubagentState::Running;
                    // Caller disappearance cannot undo a successfully committed input.
                    let _ = sender.send(());
                })
                .await;
            worker_state.lock().unwrap().phase = if result.is_ok() {
                SubagentState::Idle
            } else {
                SubagentState::Failed
            };
            agent
        });
        let info = SubagentInfo {
            parent_thread_id: self.parent_thread_id.clone(),
            thread_id: id.clone(),
            name,
            state: SubagentState::Creating,
        };
        self.children.insert(
            id.clone(),
            Child {
                info,
                state,
                cancellation,
                worker: Some(worker),
                idle_agent: None,
            },
        );
        // Also observe worker exit, including an unwind before acknowledgement.
        let child = self.children.get_mut(&id).unwrap();
        let committed = tokio::select! {
            // If both are ready, retain the already known terminal state before
            // returning the successful creation acknowledgement.
            biased;
            result = child.worker.as_mut().unwrap() => {
                child.accept_join(result);
                child.state.lock().unwrap().committed
            },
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

    /// Internal lifecycle join, not the model-visible M2 wait-for-activity API.
    pub async fn wait_for_turn(&mut self, id: &str) -> Option<()> {
        let child = self.children.get_mut(id)?;
        if let Some(worker) = child.worker.as_mut() {
            let result = worker.await;
            child.accept_join(result);
        }
        Some(())
    }

    /// Cancellation requests do not release capacity: join completes first.
    pub async fn close(&mut self, id: &str) -> Option<()> {
        self.children.get(id)?.cancellation.cancel();
        self.wait_for_turn(id).await;
        self.children.remove(id);
        Some(())
    }

    pub async fn shutdown(&mut self) {
        for child in self.children.values() {
            child.cancellation.cancel();
        }
        let ids: Vec<_> = self.children.keys().cloned().collect();
        for id in ids {
            self.close(&id).await;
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
}

impl<M: Send + 'static, T: Send + 'static, C: Send + 'static> Drop for SubagentRuntime<M, T, C> {
    fn drop(&mut self) {
        let mut workers = Vec::new();
        for (_, mut child) in std::mem::take(&mut self.children) {
            child.cancellation.cancel();
            if let Some(worker) = child.worker.take() {
                workers.push(worker);
            }
        }
        if workers.is_empty() {
            return;
        }
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            // Transfer ownership to a reaper rather than detach child workers.
            handle.spawn(async move {
                for worker in workers {
                    let _ = worker.await;
                }
            });
        } else {
            // Outside a running executor no graceful async drain can be driven.
            // Explicit shutdown is the application's normal exit path.
            for worker in workers {
                worker.abort();
            }
        }
    }
}
