use clew::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, RepositoryError, SessionIdentity,
    ToolCallIntent, ToolExecutor, ToolRegistry, TurnError,
};
use std::{fs, path::PathBuf};

mod support;
use support::ScriptedModel;

#[test]
fn custom_candidates_reach_empty_session_context_and_survive_permission_reinstallation() {
    let fixture = Fixture::new();
    let discovery =
        serde_json::from_str(r#"{"root_markers":[],"fallback_filenames":["TEAM.md"]}"#).unwrap();
    let tools = fixture
        .registry()
        .with_instruction_discovery(discovery)
        .with_project_instructions()
        .unwrap();
    let snapshot = tools.project_instructions().unwrap();
    assert!(snapshot.documents.is_empty());
    assert!(snapshot.render().contains("TEAM.md"));
    fs::write(fixture.0.join("repo/TEAM.md"), "CUSTOM_RULE").unwrap();
    let permissions = tools.effective_permissions_snapshot().unwrap();
    let tools = tools.with_permissions(permissions).unwrap();
    assert_eq!(
        tools.project_instructions().unwrap().documents[0].content,
        "CUSTOM_RULE"
    );
}

#[test]
fn global_rules_precede_project_rules_and_children_inherit_the_applied_global_snapshot() {
    use clew::project_instructions::{GlobalInstructionSource, InstructionScope};
    let fixture = Fixture::new();
    let application = fixture.0.join("application");
    fs::create_dir(&application).unwrap();
    fs::write(application.join("AGENTS.md"), "GLOBAL_V1").unwrap();
    fixture.write("PROJECT_V1");
    let parent = fixture
        .registry()
        .with_global_instruction_source(GlobalInstructionSource::Directory(application.clone()))
        .unwrap();
    let snapshot = parent.project_instructions().unwrap();
    assert_eq!(snapshot.documents.len(), 2);
    assert_eq!(snapshot.documents[0].scope, InstructionScope::Global);
    assert_eq!(snapshot.documents[0].content, "GLOBAL_V1");
    assert_eq!(snapshot.documents[1].content, "PROJECT_V1");
    let applied_global = snapshot.global_documents();
    fs::write(application.join("AGENTS.md"), "GLOBAL_V2").unwrap();
    fixture.write("PROJECT_V2");
    let child = fixture
        .registry()
        .with_global_instruction_source(GlobalInstructionSource::Inherited(applied_global))
        .unwrap();
    let child_snapshot = child.project_instructions().unwrap();
    assert_eq!(child_snapshot.documents[0].content, "GLOBAL_V1");
    assert_eq!(child_snapshot.documents[1].content, "PROJECT_V2");
    assert_eq!(snapshot.documents[1].content, "PROJECT_V1");
}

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
    assert!(
        tools
            .project_instructions()
            .unwrap()
            .render()
            .contains("ROOT_RULE")
    );
    assert!(!tools.permission_context().unwrap().contains("ROOT_RULE"));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            clew::ModelResponse::final_text("one"),
            clew::ModelResponse::final_text("two"),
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
    for (index, request) in model.received_requests().iter().enumerate() {
        assert!(!request.instructions().contains("ROOT_RULE"));
        assert!(!request.instructions().contains("UPDATED_RULE"));
        let guidance: Vec<_> = request
            .project_rule_guidance()
            .map(|(_, body)| body)
            .collect();
        assert_eq!(guidance.len(), index + 1);
        assert!(guidance[0].contains("ROOT_RULE"));
        assert_eq!(guidance[index].contains("UPDATED_RULE"), index == 1);
        let instructions = guidance.join("\n");
        assert!(!instructions.contains("OUTSIDE_RULE"));
        assert!(!instructions.contains("NESTED_RULE"));
        assert!(request.history().iter().all(|entry| matches!(
            entry,
            HistoryEntry::UserMessage(_)
                | HistoryEntry::AssistantMessage(_)
                | HistoryEntry::WorldState(_)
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
    assert!(
        !model.received_requests()[0]
            .instructions()
            .contains("CURRENT_RULE")
    );
    let guidance: Vec<_> = model.received_requests()[0]
        .project_rule_guidance()
        .collect();
    assert_eq!(guidance.len(), 1);
    let (_, instructions) = guidance[0];
    assert!(instructions.contains("CURRENT_RULE"));
    assert!(!instructions.contains("OLD_RULE"));
}

#[test]
fn invalid_text_is_rejected_and_project_budget_truncation_is_explicit() {
    let fixture = Fixture::new();
    for (bytes, expected) in [
        (vec![b'x', 0], RepositoryError::BinaryFile),
        (vec![0xff], RepositoryError::BinaryFile),
    ] {
        fs::write(fixture.0.join("repo/AGENTS.md"), bytes).unwrap();
        assert_eq!(
            fixture
                .registry()
                .with_project_instructions()
                .err()
                .map(|error| error.cause),
            Some(expected)
        );
    }
    fixture.write(&"x".repeat(32 * 1024 + 1));
    let truncated = fixture.registry().with_project_instructions().unwrap();
    assert!(truncated.project_instructions().unwrap().is_truncated());
    assert_eq!(
        truncated.project_instructions().unwrap().documents[0]
            .content
            .len(),
        32 * 1024
    );
    fs::remove_file(fixture.0.join("repo/AGENTS.md")).unwrap();
    fs::create_dir(fixture.0.join("repo/AGENTS.md")).unwrap();
    assert!(
        fixture
            .registry()
            .with_project_instructions()
            .unwrap()
            .project_instructions()
            .is_none()
    );
}

#[test]
fn project_rules_obey_read_permissions_including_after_permissions_are_replaced() {
    let fixture = Fixture::new();
    fixture.write("ROOT_RULE");
    let permissions = clew::permissions::PermissionSettings {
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
            .err()
            .map(|error| error.cause),
        Some(RepositoryError::AccessDenied)
    );
    let tools = fixture
        .registry()
        .with_project_instructions()
        .unwrap()
        .with_permissions(permissions.clone())
        .unwrap();
    assert!(tools.project_instructions().is_none());
    assert_eq!(tools.effective_permissions(), Some(&permissions));
}

#[test]
fn inherited_global_rules_check_original_target_permissions_without_rereading_the_file() {
    use clew::project_instructions::GlobalInstructionSource;
    let fixture = Fixture::new();
    let application = fixture.0.join("application");
    fs::create_dir(&application).unwrap();
    let path = application.join("AGENTS.md");
    fs::write(&path, "APPLIED_GLOBAL_RULE").unwrap();
    let tools = fixture
        .registry()
        .with_global_instruction_source(GlobalInstructionSource::Directory(application))
        .unwrap();
    let global = tools.project_instructions().unwrap().global_documents();
    let original_target = global[0].source.clone();
    fs::remove_file(&path).unwrap();
    let child = fixture
        .registry()
        .with_global_instruction_source(GlobalInstructionSource::Inherited(global.clone()))
        .unwrap();
    assert_eq!(
        child.project_instructions().unwrap().documents[0].content,
        "APPLIED_GLOBAL_RULE"
    );
    let permissions = clew::permissions::PermissionSettings {
        denied: vec![original_target],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&fixture.0.join("repo"), &[])
    .unwrap();
    let error = fixture
        .registry()
        .with_permissions(permissions)
        .unwrap()
        .with_global_instruction_source(GlobalInstructionSource::Inherited(global))
        .err()
        .unwrap();
    assert_eq!(error.cause, RepositoryError::AccessDenied);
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
        assert!(!request.instructions().contains("ROOT_RULE"));
        assert!(
            request
                .project_rule_guidance()
                .any(|(_, body)| body.contains("ROOT_RULE"))
        );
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
            .project_rule_guidance()
            .any(|(_, body)| body.contains("ROOT_RULE"))
    );
    assert!(matches!(
        model.received_requests()[1].history()[0],
        HistoryEntry::CompactionSummary(_)
    ));
    assert!(!format!("{:?}", history.entries()).contains("ROOT_RULE"));
}

#[tokio::test]
async fn project_memory_cross_session_and_external_toggle_use_production_turn_path() {
    use clew::local_data_root::LocalDataRoot;
    use clew::project_memory::{MemoryRequest, MemoryStore};
    let f = Fixture::new();
    let root = LocalDataRoot::new(f.0.join("app"));
    let mut agent=Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_calls(vec![ToolCallIntent::new(ProviderCallId::new("memory-call"),"project_memory",r##"{"op":"write","name":"testing.md","content":"# Unit tests use --test-threads=1"}"##)]).unwrap(),
            ModelResponse::final_text("Saved"),
        ]),
        f.registry().with_project_memory(&root),AgentLimits::new(4,1024*1024).unwrap(),SessionIdentity::new("memory-first","one").unwrap());
    agent
        .run_turn("Remember this repo's tests require --test-threads=1")
        .await
        .unwrap();
    assert_eq!(fs::read_dir(f.0.join("repo")).unwrap().count(), 0);
    let mut second = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::final_text("one"),
            ModelResponse::final_text("two"),
        ]),
        f.registry().with_project_memory(&root),
        AgentLimits::new(2, 1024 * 1024).unwrap(),
        SessionIdentity::new("memory-second", "two").unwrap(),
    );
    second.run_turn("How should tests run?").await.unwrap();
    MemoryStore::new(&root, &f.0.join("repo"))
        .unwrap()
        .execute(MemoryRequest::SetEnabled { enabled: false }, false)
        .unwrap();
    second
        .run_turn("Now continue without memory")
        .await
        .unwrap();
    let (model, _, history) = second.into_parts();
    assert!(
        model.received_requests()[0]
            .memory_context()
            .unwrap()
            .contains("--test-threads=1")
    );
    assert!(model.received_requests()[1].memory_context().is_none());
    assert!(!format!("{:?}", history.entries()).contains("--test-threads=1"));
}
