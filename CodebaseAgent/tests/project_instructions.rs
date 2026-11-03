use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, RepositoryError, SessionIdentity,
    ToolCallIntent, ToolExecutor, ToolRegistry, TurnError,
};
use std::{fs, path::PathBuf};

mod support;
use support::ScriptedModel;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-project-rules-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("repo")).unwrap();
        Self(path)
    }

    fn write(&self, content: &str) {
        fs::write(self.0.join("repo/AGENTS.md"), content).unwrap();
    }

    fn registry(&self) -> ToolRegistry {
        ToolRegistry::new(RepositoryBinding::new(self.0.join("repo")).unwrap())
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn root_rules_reach_each_request_without_becoming_history_or_permission_facts() {
    let fixture = Fixture::new();
    fixture.write("ROOT_RULE: use the project formatter.");
    fs::write(fixture.0.join("AGENTS.md"), "OUTSIDE_RULE").unwrap();
    fs::create_dir(fixture.0.join("repo/sub")).unwrap();
    fs::write(fixture.0.join("repo/sub/AGENTS.md"), "NESTED_RULE").unwrap();
    let tools = fixture.registry().with_project_instructions().unwrap();
    assert!(tools.project_instructions().unwrap().contains("ROOT_RULE"));
    assert!(!tools.permission_context().unwrap().contains("ROOT_RULE"));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            codebase_agent::ModelResponse::final_text("one"),
            codebase_agent::ModelResponse::final_text("two"),
        ]),
        tools,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("root-rules", "session").unwrap(),
    );
    agent.run_turn("inspect").await.unwrap();
    fixture.write("UPDATED_RULE");
    agent.run_turn("continue").await.unwrap();
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    for request in model.received_requests() {
        let instructions = request.instructions();
        assert!(instructions.contains("ROOT_RULE"));
        assert!(!instructions.contains("UPDATED_RULE"));
        assert!(!instructions.contains("OUTSIDE_RULE"));
        assert!(!instructions.contains("NESTED_RULE"));
        assert!(request.history().iter().all(|entry| matches!(
            entry,
            HistoryEntry::UserMessage(_) | HistoryEntry::AssistantMessage(_)
        )));
    }
    assert!(!format!("{:?}", history.entries()).contains("ROOT_RULE"));
}

#[test]
fn missing_root_and_unconfigured_library_do_not_load_project_rules() {
    let fixture = Fixture::new();
    assert!(
        fixture
            .registry()
            .with_project_instructions()
            .unwrap()
            .project_instructions()
            .is_none()
    );
    fixture.write("not automatically enabled in the library");
    assert!(fixture.registry().project_instructions().is_none());
}

#[tokio::test]
async fn restored_session_uses_current_rules_instead_of_persisting_the_old_snapshot() {
    let fixture = Fixture::new();
    fixture.write("OLD_RULE");
    let binding = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let path = fixture.0.join("thread.jsonl");
    let store = JsonlThreadStore::create(&path, "rules-thread", &binding).unwrap();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("first"),
        fixture.registry().with_project_instructions().unwrap(),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("rules-thread", "first").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("first task").await.unwrap();
    drop(agent);
    assert!(!fs::read_to_string(&path).unwrap().contains("OLD_RULE"));
    fixture.write("CURRENT_RULE");
    let store = JsonlThreadStore::open(path).unwrap();
    let mut restored = Agent::with_tool_executor(
        ScriptedModel::respond_with("second"),
        fixture.registry().with_project_instructions().unwrap(),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("rules-thread", "restored").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    restored.run_turn("next task").await.unwrap();
    let model = restored.into_model();
    let instructions = model.received_requests()[0].instructions();
    assert!(instructions.contains("CURRENT_RULE"));
    assert!(!instructions.contains("OLD_RULE"));
}

#[test]
fn unreadable_or_oversized_rules_are_errors_instead_of_partial_instructions() {
    let fixture = Fixture::new();
    for (bytes, expected) in [
        (vec![b'x'; 32 * 1024 + 1], RepositoryError::FileTooLarge),
        (vec![b'x', 0], RepositoryError::BinaryFile),
        (vec![0xff], RepositoryError::BinaryFile),
    ] {
        fs::write(fixture.0.join("repo/AGENTS.md"), bytes).unwrap();
        assert_eq!(
            fixture.registry().with_project_instructions().err(),
            Some(expected)
        );
    }
    fs::remove_file(fixture.0.join("repo/AGENTS.md")).unwrap();
    fs::create_dir(fixture.0.join("repo/AGENTS.md")).unwrap();
    assert_eq!(
        fixture.registry().with_project_instructions().err(),
        Some(RepositoryError::NotAFile)
    );
}

#[test]
fn project_rules_obey_read_permissions_including_after_permissions_are_replaced() {
    let fixture = Fixture::new();
    fixture.write("ROOT_RULE");
    let permissions = codebase_agent::permissions::PermissionSettings {
        denied: vec![fixture.0.join("repo/AGENTS.md")],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&fixture.0.join("repo"), &[])
    .unwrap();
    assert_eq!(
        fixture
            .registry()
            .with_permissions(permissions.clone())
            .unwrap()
            .with_project_instructions()
            .err(),
        Some(RepositoryError::AccessDenied)
    );
    assert_eq!(
        fixture
            .registry()
            .with_project_instructions()
            .unwrap()
            .with_permissions(permissions)
            .err(),
        Some(RepositoryError::AccessDenied)
    );
}

#[tokio::test]
async fn project_rules_count_toward_capacity_before_sampling() {
    let fixture = Fixture::new();
    fixture.write(&"r".repeat(24 * 1024));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("must not sample"),
        fixture.registry().with_project_instructions().unwrap(),
        AgentLimits::new(1, 16 * 1024).unwrap(),
        SessionIdentity::new("capacity", "rules").unwrap(),
    );
    assert!(matches!(
        agent.run_turn("inspect").await,
        Err(TurnError::ContextLimitExceeded { .. })
    ));
    assert!(agent.into_model().received_requests().is_empty());
}

struct Summary;
impl Compactor for Summary {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        assert!(request.instructions().contains("ROOT_RULE"));
        Ok("Small task summary".to_owned())
    }
}

#[tokio::test]
async fn compaction_keeps_project_rules_outside_the_replaced_history() {
    let fixture = Fixture::new();
    fixture.write("ROOT_RULE");
    fs::write(fixture.0.join("repo/evidence.txt"), "evidence\n").unwrap();
    let binding = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let store =
        JsonlThreadStore::create(fixture.0.join("compact.jsonl"), "compact", &binding).unwrap();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("read"),
                "read_file",
                r#"{"path":"evidence.txt","start_line":1,"end_line":1}"#,
            )),
            ModelResponse::final_text("done"),
        ]),
        fixture.registry().with_project_instructions().unwrap(),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("compact", "rules").unwrap(),
    )
    .with_auto_compactor(Summary, 1)
    .unwrap()
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("inspect").await.unwrap();
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert!(
        model.received_requests()[1]
            .instructions()
            .contains("ROOT_RULE")
    );
    assert!(matches!(
        model.received_requests()[1].history()[0],
        HistoryEntry::CompactionSummary(_)
    ));
    assert!(!format!("{:?}", history.entries()).contains("ROOT_RULE"));
}
