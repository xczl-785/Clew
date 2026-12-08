use std::sync::{Arc, Mutex};
use std::time::Duration;

use codebase_agent::world_state::{WorldStateSectionId, WorldStateUpdate};
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelErrorKind,
    ModelRequest, ModelRequestTiming, ModelResponse, ModelRetryPolicy, RepositoryBinding,
    RestoredConversationEntry, SessionIdentity, ToolExecutor, TurnError,
};

mod support;
use support::ScriptedModel;

struct MutableHost(Arc<Mutex<Option<String>>>);
impl ToolExecutor for MutableHost {
    fn prepare(&mut self, _: &str, _: &str) -> codebase_agent::ToolJob {
        panic!("no tools in this scenario")
    }
    fn permission_context(&self) -> Option<String> {
        self.0.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn changing_host_state_preserves_fixed_instructions_and_prior_history() {
    let state = Arc::new(Mutex::new(Some("NETWORK_DENIED_TEST".to_owned())));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            codebase_agent::ModelResponse::final_text("first"),
            codebase_agent::ModelResponse::final_text("second"),
            codebase_agent::ModelResponse::final_text("third"),
        ]),
        MutableHost(state.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("world-state", "session").unwrap(),
    );
    agent.run_turn("one").await.unwrap();
    agent.run_turn("two").await.unwrap();
    *state.lock().unwrap() = Some("NETWORK_ALLOWED_TEST".to_owned());
    agent.run_turn("three").await.unwrap();
    let (model, _, _) = agent.into_parts();
    let requests = model.received_requests();
    assert_eq!(
        requests[0].instructions(),
        include_str!("../src/prompts/coding.md")
    );
    assert_eq!(requests[0].instructions(), requests[2].instructions());
    assert!(format!("{:?}", requests[0].history()).contains("NETWORK_DENIED_TEST"));
    assert!(format!("{:?}", requests[2].history()).contains("NETWORK_ALLOWED_TEST"));
    assert!(requests[1].history().starts_with(requests[0].history()));
    assert!(requests[2].history().starts_with(requests[1].history()));
    assert_eq!(updates(requests[0].history()).len(), 1);
    assert_eq!(updates(requests[1].history()).len(), 1);
    assert_eq!(updates(requests[2].history()).len(), 2);
}

fn updates(history: &[HistoryEntry]) -> Vec<&WorldStateUpdate> {
    history
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::WorldState(update) => Some(update),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn removal_is_an_explicit_retraction_and_does_not_repeat() {
    let state = Arc::new(Mutex::new(Some("CONFIRMED_PRESENT".into())));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses((0..3).map(|_| ModelResponse::final_text("ok"))),
        MutableHost(state.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("world-state", "removal").unwrap(),
    );
    agent.run_turn("first").await.unwrap();
    // This source reports a confirmed removal, not an observation failure.
    *state.lock().unwrap() = None;
    agent.run_turn("remove").await.unwrap();
    agent.run_turn("still absent").await.unwrap();
    let (model, _, history) = agent.into_parts();
    let removed = updates(model.received_requests()[1].history());
    assert_eq!(removed.len(), 2);
    assert_eq!(removed[1].changed, vec![WorldStateSectionId::Permissions]);
    assert!(removed[1].snapshot.sections.is_empty());
    assert!(removed[1].render().contains("\"permissions\":null"));
    assert_eq!(updates(model.received_requests()[2].history()).len(), 2);
    assert_eq!(updates(history.entries()).len(), 2);
}

struct MutatingRetryModel {
    state: Arc<Mutex<Option<String>>>,
    requests: Vec<ModelRequest>,
}

impl Model for MutatingRetryModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.push(request);
        if self.requests.len() == 1 {
            *self.state.lock().unwrap() = Some("AFTER_FAILURE".into());
            Err(ModelError::transient(
                ModelErrorKind::Unavailable,
                "temporary offline",
            ))
        } else {
            Ok(ModelResponse::final_text("ok"))
        }
    }
}

#[tokio::test]
async fn ordinary_retry_uses_frozen_state_and_next_turn_observes_change() {
    let state = Arc::new(Mutex::new(Some("BEFORE_FAILURE".into())));
    let mut agent = Agent::with_tool_executor(
        MutatingRetryModel {
            state: state.clone(),
            requests: vec![],
        },
        MutableHost(state),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("world-state", "retry").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_millis(1), Duration::from_secs(5)).unwrap(),
    )
    .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
    .unwrap();
    agent.run_turn("retry this request").await.unwrap();
    agent.run_turn("observe next state").await.unwrap();
    let (model, _, _) = agent.into_parts();
    assert_eq!(model.requests.len(), 3);
    assert_eq!(model.requests[0].history(), model.requests[1].history());
    assert_eq!(
        model.requests[0].instructions(),
        model.requests[1].instructions()
    );
    let retry = updates(model.requests[1].history());
    assert_eq!(retry.len(), 1);
    assert_eq!(
        retry[0].snapshot.sections[&WorldStateSectionId::Permissions],
        "BEFORE_FAILURE"
    );
    let next = updates(model.requests[2].history());
    assert_eq!(next.len(), 2);
    assert_eq!(
        next[1].snapshot.sections[&WorldStateSectionId::Permissions],
        "AFTER_FAILURE"
    );
}

#[tokio::test]
async fn capacity_rejection_does_not_accept_candidate_or_advance_baseline() {
    let state = Arc::new(Mutex::new(Some("SMALL_ACCEPTED".into())));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::final_text("first"),
            ModelResponse::final_text("second"),
        ]),
        MutableHost(state.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("world-state", "capacity").unwrap(),
    );
    agent.run_turn("first").await.unwrap();
    *state.lock().unwrap() = Some("REJECTED_LARGE".repeat(100_000));
    assert!(matches!(
        agent.run_turn("too large").await,
        Err(TurnError::ContextLimitExceeded { .. })
    ));
    *state.lock().unwrap() = Some("SMALL_ACCEPTED".into());
    agent.run_turn("retry with original state").await.unwrap();
    let (model, _, history) = agent.into_parts();
    assert_eq!(
        model.received_requests().len(),
        2,
        "capacity failure never calls the provider"
    );
    assert_eq!(
        updates(history.entries()).len(),
        1,
        "rejected state never becomes the comparison baseline"
    );
    assert_eq!(updates(model.received_requests()[1].history()).len(), 1);
    assert!(!format!("{history:?}").contains("REJECTED_LARGE"));
}

#[tokio::test]
async fn accepted_state_survives_failed_turn_recovery_without_becoming_user_content() {
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root =
        std::env::temp_dir().join(format!("cba-world-state-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    struct Cleanup(std::path::PathBuf);
    impl Drop for Cleanup {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    let _cleanup = Cleanup(root.clone());
    std::fs::create_dir_all(root.join("repository")).unwrap();
    let repository = RepositoryBinding::new(root.join("repository")).unwrap();
    let log = root.join("thread.jsonl");
    let state = Arc::new(Mutex::new(Some("HOST_ONLY_MARKER".into())));
    let mut first = Agent::with_tool_executor(
        ScriptedModel::fail_with(ModelError::new(ModelErrorKind::Unavailable, "offline")),
        MutableHost(state.clone()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("world-state-recovery", "first").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::create(&log, "world-state-recovery", &repository).unwrap())
    .unwrap();
    assert!(first.run_turn("original user question").await.is_err());
    assert!(
        !format!("{:?}", first.restored_session_view().conversation).contains("HOST_ONLY_MARKER")
    );
    drop(first);
    let mut restored = Agent::with_tool_executor(
        ScriptedModel::respond_with("recovered"),
        MutableHost(state),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("world-state-recovery", "second").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::open(&log).unwrap())
    .unwrap();
    let view = restored.restored_session_view();
    assert!(!format!("{:?}", view.conversation).contains("HOST_ONLY_MARKER"));
    assert!(view.conversation.iter().all(|entry| !matches!(entry, RestoredConversationEntry::UserMessage(text) if text.contains("HOST_ONLY_MARKER"))));
    restored.run_turn("continue").await.unwrap();
    let (model, _, history) = restored.into_parts();
    let recovered_updates = updates(model.received_requests()[0].history());
    assert_eq!(
        recovered_updates.len(),
        1,
        "accepted failed-turn state is retained without duplicate bootstrap"
    );
    assert_eq!(
        recovered_updates[0].snapshot.sections[&WorldStateSectionId::Permissions],
        "HOST_ONLY_MARKER"
    );
    assert_eq!(updates(history.entries()).len(), 1);
}
