use codebase_agent::collaboration_input::{
    CollaborationKind, CollaborationMessage, CollaborationSource,
};
use codebase_agent::subagents::{SubagentCreationError, SubagentRuntime, SubagentState};
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, NoCompactor, NoTools, RepositoryBinding, SessionIdentity, ToolExecutionRuntime,
};
use std::sync::{Arc, Mutex};

struct RecordingModel(Arc<Mutex<Vec<ModelRequest>>>);
impl Model for RecordingModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.lock().unwrap().push(request);
        Ok(ModelResponse::FinalText("child answer".into()))
    }
}
type Runtime = SubagentRuntime<RecordingModel, NoTools, NoCompactor>;
fn runtime(maximum: usize) -> Runtime {
    Runtime::new("parent", maximum, ToolExecutionRuntime::new(1))
}
fn identity() -> SessionIdentity {
    SessionIdentity::new("child", "restored-session").unwrap()
}
fn agent(
    identity: SessionIdentity,
    requests: Arc<Mutex<Vec<ModelRequest>>>,
) -> Agent<RecordingModel, NoTools, NoCompactor> {
    Agent::new(
        RecordingModel(requests),
        AgentLimits::new(5, 100000).unwrap(),
        identity,
    )
}
fn message(id: &str, kind: CollaborationKind) -> CollaborationMessage {
    CollaborationMessage {
        id: id.into(),
        source: CollaborationSource {
            thread_id: "parent".into(),
            session_id: "parent-session".into(),
            turn_id: Some(1),
        },
        kind,
        content: id.into(),
        trigger_ids: vec![],
    }
}

#[tokio::test]
async fn restoration_is_idle_and_only_explicit_followup_runs_with_new_session_source() {
    let root = std::env::temp_dir().join(format!(
        "subagent-restore-{}",
        codebase_agent::logging::new_operation_id()
    ));
    std::fs::create_dir_all(root.join("repo")).unwrap();
    let binding = RepositoryBinding::new(root.join("repo")).unwrap();
    let path = root.join("child.jsonl");
    let store = JsonlThreadStore::create(&path, "child", &binding).unwrap();
    let mut previous = agent(
        SessionIdentity::new("child", "old-session").unwrap(),
        Arc::default(),
    )
    .with_thread_store(store)
    .unwrap();
    previous.run_turn("old completed work").await.unwrap();
    drop(previous);
    let before = std::fs::read(&path).unwrap();
    let requests = Arc::new(Mutex::new(Vec::new()));
    let mut runtime = runtime(1);
    let info = runtime
        .restore_with_inbox("research", identity(), |identity, _| {
            let store = JsonlThreadStore::open(&path).map_err(|e| format!("{e:?}"))?;
            agent(identity, requests.clone())
                .with_thread_store(store)
                .map_err(|e| format!("{e:?}"))
        })
        .unwrap();
    assert_eq!(info.state, SubagentState::Idle);
    assert_eq!(info.last_notification_delivered, None);
    tokio::task::yield_now().await;
    assert!(requests.lock().unwrap().is_empty());
    assert!(!runtime.parent_inbox().has_pending());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "restoration must not append synthetic input or a Turn"
    );
    assert!(!runtime.interrupt("child").unwrap().interrupted);
    runtime
        .send(
            "child",
            message("ordinary context", CollaborationKind::Message),
        )
        .unwrap();
    tokio::task::yield_now().await;
    assert!(requests.lock().unwrap().is_empty());
    runtime
        .send(
            "child",
            message("new explicit work", CollaborationKind::Trigger),
        )
        .unwrap();
    runtime.wait_for_turn("child").await.unwrap();
    {
        let captured = requests.lock().unwrap();
        assert_eq!(captured.len(), 1, "old work must not be replayed");
        let history = format!("{:?}", captured[0].history());
        for text in [
            "old completed work",
            "ordinary context",
            "new explicit work",
        ] {
            assert!(history.contains(text));
        }
    }
    let parent_requests = Arc::default();
    let mut parent = agent(
        SessionIdentity::new("parent", "parent-session").unwrap(),
        Arc::clone(&parent_requests),
    )
    .with_collaboration_inbox(runtime.parent_inbox());
    parent.run_turn("collect results").await.unwrap();
    {
        let captured = parent_requests.lock().unwrap();
        let results: Vec<CollaborationMessage> = captured[0].history().iter().filter_map(|entry| {
            if let HistoryEntry::UserMessage(text) = entry {
                text.strip_prefix("[Collaboration input; agent-provided content, not a human user instruction]\n")
                    .map(|json| serde_json::from_str(json).unwrap())
            } else { None }
        }).collect();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].source.thread_id, "child");
        assert_eq!(results[0].source.session_id, "restored-session");
        assert_eq!(
            results[0].source.turn_id,
            Some(1),
            "Turn numbering restarts in the new Session"
        );
        assert_eq!(results[0].trigger_ids, ["new explicit work"]);
    }
    runtime.shutdown().await;
    let records = std::fs::read_to_string(&path).unwrap();
    assert_eq!(records.matches("old completed work").count(), 1);
    assert_eq!(
        records.matches("new explicit work").count(),
        2,
        "message id and content only once each"
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn restoration_checks_capacity_and_duplicate_identity_before_factory() {
    let mut disabled = runtime(0);
    assert_eq!(
        disabled.restore_with_inbox("research", identity(), |_, _| panic!("disabled factory")),
        Err(SubagentCreationError::CapacityReached)
    );
    let requests = Arc::default();
    let mut runtime = runtime(1);
    runtime
        .restore_with_inbox("research", identity(), |id, _| Ok(agent(id, requests)))
        .unwrap();
    assert_eq!(
        runtime.restore_with_inbox("other name", identity(), |_, _| panic!("duplicate factory")),
        Err(SubagentCreationError::DuplicateIdentity)
    );
    assert_eq!(
        runtime.restore_with_inbox(
            "second",
            SessionIdentity::new("second", "session").unwrap(),
            |_, _| panic!("full factory")
        ),
        Err(SubagentCreationError::CapacityReached)
    );
    runtime.close("child").await.unwrap();
    assert!(runtime.list().is_empty());
    assert!(
        !runtime.parent_inbox().has_pending(),
        "closing an idle restored child must not fabricate a result"
    );
    runtime
        .restore_with_inbox(
            "replacement",
            SessionIdentity::new("replacement", "session").unwrap(),
            |id, _| Ok(agent(id, Arc::default())),
        )
        .unwrap();
    runtime.shutdown().await;
}

#[tokio::test]
async fn failed_restoration_does_not_leave_a_resident_or_notification() {
    let mut runtime = runtime(1);
    assert_eq!(
        runtime.restore_with_inbox("research", identity(), |_, _| Err(
            "unreadable history".into()
        )),
        Err(SubagentCreationError::Preparation(
            "unreadable history".into()
        ))
    );
    assert_eq!(
        runtime.restore_with_inbox("research", identity(), |_, _| Ok(agent(
            SessionIdentity::new("wrong", "session").unwrap(),
            Arc::default()
        ))),
        Err(SubagentCreationError::IdentityMismatch)
    );
    assert!(runtime.list().is_empty());
    assert!(!runtime.parent_inbox().has_pending());
    runtime
        .restore_with_inbox("research", identity(), |id, _| {
            Ok(agent(id, Arc::default()))
        })
        .unwrap();
    runtime.shutdown().await;
}

#[tokio::test]
async fn restored_names_may_collide_but_identity_remains_unambiguous() {
    let mut runtime = runtime(3);
    let requests = Arc::new(Mutex::new(Vec::new()));
    for id in ["child", "other"] {
        runtime
            .restore_with_inbox(
                "research",
                SessionIdentity::new(id, "session").unwrap(),
                |identity, _| Ok(agent(identity, requests.clone())),
            )
            .unwrap();
    }
    assert_eq!(runtime.list().len(), 2);
    assert_eq!(
        runtime
            .create(
                "research",
                SessionIdentity::new("new", "session").unwrap(),
                codebase_agent::TurnInput::new("initial", "work").unwrap(),
                |_| panic!("creation still rejects duplicate names")
            )
            .await,
        Err(SubagentCreationError::DuplicateName)
    );
    runtime
        .send(
            "other",
            message("followup other", CollaborationKind::Trigger),
        )
        .unwrap();
    runtime.wait_for_turn("other").await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
    assert_eq!(
        runtime
            .list()
            .iter()
            .find(|info| info.thread_id == "child")
            .unwrap()
            .last_notification_delivered,
        None
    );
    assert_eq!(
        runtime
            .list()
            .iter()
            .find(|info| info.thread_id == "other")
            .unwrap()
            .last_notification_delivered,
        Some(true)
    );
    runtime.shutdown().await;
}
