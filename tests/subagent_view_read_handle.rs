use codebase_agent::subagents::{SubagentRuntime, SubagentState};
use codebase_agent::{
    Agent, AgentLimits, JsonlThreadStore, Model, ModelError, ModelRequest, ModelResponse,
    NoCompactor, NoTools, RepositoryBinding, SessionIdentity, ThreadDisplayEntry, ThreadStoreError,
    ToolExecutionRuntime, TurnInput,
};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Semaphore;

struct GatedModel {
    gate: Arc<Semaphore>,
    requests: Arc<AtomicUsize>,
}
impl Model for GatedModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        self.gate.acquire().await.unwrap().forget();
        Ok(ModelResponse::final_text("verified child result"))
    }
}

#[tokio::test]
async fn runtime_view_tracks_commits_without_owning_the_writer_or_starting_work() {
    let root = std::env::temp_dir().join(format!(
        "cba-child-view-{}",
        codebase_agent::logging::new_operation_id()
    ));
    std::fs::create_dir_all(root.join("repo")).unwrap();
    let repository = RepositoryBinding::new(root.join("repo")).unwrap();
    let path = root.join("child.jsonl");
    let store = JsonlThreadStore::create(&path, "child", &repository).unwrap();
    let gate = Arc::new(Semaphore::new(0));
    let requests = Arc::new(AtomicUsize::new(0));
    let mut runtime = SubagentRuntime::<GatedModel, NoTools, NoCompactor>::new(
        "parent",
        1,
        ToolExecutionRuntime::new(2),
    );
    runtime
        .create(
            "research",
            SessionIdentity::new("child", "session").unwrap(),
            TurnInput::new("initial", "inspect the boundary").unwrap(),
            |identity| {
                Ok(Agent::new(
                    GatedModel {
                        gate: gate.clone(),
                        requests: requests.clone(),
                    },
                    AgentLimits::new(2, 100_000).unwrap(),
                    identity,
                )
                .with_thread_store(store)
                .unwrap())
            },
        )
        .await
        .unwrap();
    let handle = runtime
        .read_handle("child")
        .expect("store read capability follows the child");
    assert!(runtime.read_handle("other").is_none());
    let before = std::fs::read(&path).unwrap();
    let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
    let first = handle.snapshot().unwrap();
    assert!(first.active_turn);
    assert_eq!(first.initial_task.as_deref(), Some("inspect the boundary"));
    assert!(first.entries.iter().all(|entry| !matches!(
        entry,
        ThreadDisplayEntry::Interrupted | ThreadDisplayEntry::CallOutcomeUnknown
    )));
    assert_eq!(runtime.list()[0].state, SubagentState::Running);
    assert_eq!(runtime.list().len(), 1);
    assert!(matches!(
        JsonlThreadStore::open(&path),
        Err(ThreadStoreError::ThreadAlreadyActive)
    ));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&path).unwrap().modified().unwrap(),
        modified
    );
    assert!(requests.load(Ordering::SeqCst) <= 1);

    gate.add_permits(1);
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        runtime.wait_for_turn("child"),
    )
    .await
    .unwrap()
    .unwrap();
    let completed = handle.snapshot().unwrap();
    assert!(completed.sequence > first.sequence);
    assert!(!completed.active_turn);
    assert!(completed.entries.iter().any(|entry| matches!(entry,
        ThreadDisplayEntry::AssistantMessage { content, .. } if content == "verified child result"
    )));
    assert_eq!(requests.load(Ordering::SeqCst), 1);
    runtime.close("child").await.unwrap();
    // Keeping a read capability does not keep the execution file lock alive.
    drop(JsonlThreadStore::open(&path).unwrap());
    assert_eq!(handle.snapshot().unwrap().sequence, completed.sequence);
    std::fs::remove_dir_all(root).unwrap();
}
