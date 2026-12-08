use codebase_agent::skills::{SkillError, SkillLimits, SkillRoot, SkillSource, SkillsSession};
use codebase_agent::world_state::WorldStateSectionId;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelResponse, RepositoryBinding,
    SessionIdentity, ToolCallIntent, ToolRegistry, TurnCancellation, TurnError, TurnInput,
};
use std::{fs, path::PathBuf};
mod support;
use support::ScriptedModel;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "skills-runtime-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("packages/review")).unwrap();
        fs::create_dir_all(path.join("repo")).unwrap();
        let fixture = Self(path);
        fixture.write("METHOD_V1");
        fixture
    }
    fn write(&self, body: &str) {
        fs::write(
            self.0.join("packages/review/SKILL.md"),
            format!("---\nname: review\ndescription: Review code\n---\n{body}\n"),
        )
        .unwrap();
    }
    fn session(&self) -> SkillsSession {
        SkillsSession::new(
            vec![SkillRoot {
                path: self.0.join("packages"),
                source: SkillSource::Extra,
            }],
            vec![],
            SkillLimits::default(),
        )
        .unwrap()
    }
    fn agent(&self, model: ScriptedModel) -> Agent<ScriptedModel, ToolRegistry> {
        let repo = RepositoryBinding::new(self.0.join("repo")).unwrap();
        Agent::with_tool_executor(
            model,
            ToolRegistry::new(repo).with_skills(self.session()),
            AgentLimits::new(2, 1024 * 1024).unwrap(),
            SessionIdentity::new("skills-thread", "session").unwrap(),
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn is_catalog(entry: &HistoryEntry) -> bool {
    matches!(entry, HistoryEntry::WorldState(update)
        if update.changed.contains(&WorldStateSectionId::SkillCatalog)
            && update.snapshot.sections.contains_key(&WorldStateSectionId::SkillCatalog))
}

#[tokio::test]
async fn unchanged_catalog_keeps_request_prefix_across_tools_turns_and_reopen() {
    let fixture = Fixture::new();
    let id = fs::canonicalize(fixture.0.join("packages/review/SKILL.md")).unwrap();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            codebase_agent::ProviderCallId::new("read-prefix"),
            "read_skill",
            serde_json::json!({"id":id}).to_string(),
        )),
        ModelResponse::final_text("done"),
        ModelResponse::final_text("continued"),
    ]);
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let path = fixture.0.join("prefix.jsonl");
    let store = JsonlThreadStore::create(&path, "skills-thread", &repo).unwrap();
    let mut agent = fixture.agent(model).with_thread_store(store).unwrap();
    agent.run_turn("review the repository").await.unwrap();
    agent.run_turn("continue").await.unwrap();
    let (model, _, history) = agent.into_parts();
    let requests = model.received_requests();
    assert_eq!(requests.len(), 3);
    for request in requests {
        assert!(
            matches!(&request.history()[0], HistoryEntry::UserMessage(text) if text == "review the repository")
        );
        assert_eq!(
            request
                .history()
                .iter()
                .filter(|entry| is_catalog(entry))
                .count(),
            1
        );
    }
    for pair in requests.windows(2) {
        assert!(pair[1].history().starts_with(pair[0].history()));
    }
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(|entry| is_catalog(entry))
            .count(),
        1
    );
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
            .any(|record| record["event"] == "world_state"
                && record["update"]["snapshot"]["sections"]["skill_catalog"].is_string())
    );
    let mut restored = fixture
        .agent(ScriptedModel::respond_with("recovered"))
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
    restored.run_turn("after restart").await.unwrap();
    let restored = restored.into_model();
    assert!(
        restored.received_requests()[0]
            .history()
            .starts_with(requests[2].history())
    );
}

#[tokio::test]
async fn changed_catalog_appends_world_state_without_rewriting_the_previous_prefix() {
    let fixture = Fixture::new();
    let mut agent = fixture.agent(ScriptedModel::from_responses([
        ModelResponse::final_text("first"),
        ModelResponse::final_text("second"),
    ]));
    agent.run_turn("first turn").await.unwrap();
    fs::write(
        fixture.0.join("packages/review/SKILL.md"),
        "---\nname: review\ndescription: Updated review description\n---\nMETHOD_V2\n",
    )
    .unwrap();
    agent.run_turn("second turn").await.unwrap();
    let (model, _, history) = agent.into_parts();
    let requests = model.received_requests();
    assert!(
        matches!(&requests[0].history()[0], HistoryEntry::UserMessage(text) if text == "first turn")
    );
    assert!(requests[1].history().starts_with(requests[0].history()));
    let catalog_updates = requests[1]
        .history()
        .iter()
        .filter(|entry| is_catalog(entry))
        .collect::<Vec<_>>();
    assert_eq!(catalog_updates.len(), 2);
    assert!(
        matches!(catalog_updates[0], HistoryEntry::WorldState(update)
        if update.snapshot.sections[&WorldStateSectionId::SkillCatalog].contains("Review code"))
    );
    assert!(
        matches!(catalog_updates[1], HistoryEntry::WorldState(update)
            if update.snapshot.sections[&WorldStateSectionId::SkillCatalog].contains("Updated review description")
                && !update.render().contains("METHOD_V2"))
    );
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(|entry| is_catalog(entry))
            .count(),
        2
    );
}

#[tokio::test]
async fn explicit_skill_capacity_check_includes_tool_instructions() {
    struct CheckingModel(ScriptedModel);
    impl codebase_agent::Model for CheckingModel {
        async fn sample(
            &mut self,
            request: codebase_agent::ModelRequest,
        ) -> Result<ModelResponse, codebase_agent::ModelError> {
            self.0.sample(request).await
        }

        fn estimate_request_tokens(&self, request: &codebase_agent::ModelRequest) -> Option<u64> {
            assert!(
                request.history().iter().any(|entry| {
                    matches!(entry, HistoryEntry::WorldState(update)
                        if update.render().contains("Repository tools are read-only"))
                }),
                "explicit Skill admission must include the same tool context as sampling"
            );
            None
        }
    }
    let fixture = Fixture::new();
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let mut agent = Agent::with_tool_executor(
        CheckingModel(ScriptedModel::respond_with("done")),
        ToolRegistry::new(repo).with_skills(fixture.session()),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("instructions", "skills").unwrap(),
    );
    agent.run_turn("$review").await.unwrap();
    let model = agent.into_model();
    assert_eq!(model.0.received_requests().len(), 1);
    assert!(
        model.0.received_requests()[0]
            .history()
            .iter()
            .any(|entry| {
                matches!(entry, HistoryEntry::WorldState(update)
            if update.render().contains("Repository tools are read-only"))
            })
    );
}

#[tokio::test]
async fn explicit_method_is_real_context_and_unknown_selection_never_samples() {
    let fixture = Fixture::new();
    let mut agent = fixture.agent(ScriptedModel::respond_with("done"));
    assert_eq!(
        agent.run_turn("use $missing").await,
        Err(TurnError::Skills(SkillError::UnknownSkill))
    );
    assert!(agent.trace_records().is_empty());
    agent.run_turn("use $review").await.unwrap();
    let model = agent.into_model();
    assert_eq!(model.received_requests().len(), 1);
    let history = model.received_requests()[0].history();
    assert!(
        history
            .iter()
            .any(|e| matches!(e, HistoryEntry::SkillContext(c) if c.content.contains("METHOD_V1")))
    );
    assert!(
        !history
            .iter()
            .any(|e| matches!(e, HistoryEntry::FunctionCallBatch(_)))
    );
}

#[tokio::test]
async fn successful_tool_read_receipt_survives_reopen() {
    let fixture = Fixture::new();
    let id = fs::canonicalize(fixture.0.join("packages/review/SKILL.md")).unwrap();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            codebase_agent::ProviderCallId::new("read-1"),
            "read_skill",
            serde_json::json!({"id":id}).to_string(),
        )),
        ModelResponse::final_text("done"),
    ]);
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let path = fixture.0.join("thread.jsonl");
    let store = JsonlThreadStore::create(&path, "skills-thread", &repo).unwrap();
    let mut agent = fixture.agent(model).with_thread_store(store).unwrap();
    agent.run_turn("review the repository").await.unwrap();
    let (_, _, history) = agent.into_parts();
    assert_eq!(history.skill_usage_manifest().items.len(), 1);
    let store = JsonlThreadStore::open(&path).unwrap();
    assert_eq!(
        store.restored_history().skill_usage_manifest().items.len(),
        1
    );
}

#[tokio::test]
async fn stale_structured_selection_does_not_rebind_to_changed_metadata() {
    let fixture = Fixture::new();
    let mut agent = fixture.agent(ScriptedModel::respond_with("not sampled"));
    agent
        .refresh_skills(&TurnCancellation::new())
        .await
        .unwrap();
    let selection = agent
        .skills_session()
        .unwrap()
        .select_input("$review", &[])
        .unwrap();
    fs::write(
        fixture.0.join("packages/review/SKILL.md"),
        "---\nname: replacement\ndescription: changed\n---\nnew",
    )
    .unwrap();
    let input = TurnInput::new("one", "use selected method")
        .unwrap()
        .with_skills(selection);
    assert_eq!(
        agent
            .run_turn_with_steering(input, &TurnCancellation::new())
            .await,
        Err(TurnError::Skills(SkillError::SelectionChanged))
    );
    assert!(agent.into_model().received_requests().is_empty());
}

#[tokio::test]
async fn explicit_only_permission_expires_at_next_turn() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.0.join("packages/review/agents")).unwrap();
    fs::write(
        fixture.0.join("packages/review/agents/openai.yaml"),
        "policy:\n  allow_implicit_invocation: false\n",
    )
    .unwrap();
    let id = fs::canonicalize(fixture.0.join("packages/review/SKILL.md")).unwrap();
    let mut agent = fixture.agent(ScriptedModel::from_responses([
        ModelResponse::final_text("first"),
        ModelResponse::final_text("second"),
    ]));
    agent.run_turn("$review first").await.unwrap();
    let session = agent.skills_session().unwrap();
    assert!(session.read_main(&id, &TurnCancellation::new()).is_ok());
    agent.run_turn("independent next task").await.unwrap();
    assert_eq!(
        session
            .read_main(&id, &TurnCancellation::new())
            .unwrap_err(),
        SkillError::ExplicitOnly
    );
}

#[tokio::test]
async fn explicit_group_over_request_capacity_commits_no_method_facts() {
    let fixture = Fixture::new();
    fixture.write(&"large method ".repeat(2000));
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("never"),
        ToolRegistry::new(repo).with_skills(fixture.session()),
        AgentLimits::new(1, 4096).unwrap(),
        SessionIdentity::new("limit", "one").unwrap(),
    );
    assert!(matches!(
        agent.run_turn("$review").await,
        Err(TurnError::ContextLimitExceeded { .. })
    ));
    let (model, _, history) = agent.into_parts();
    assert!(model.received_requests().is_empty());
    assert!(history.skill_usage_manifest().is_empty());
    assert!(
        !history
            .entries()
            .iter()
            .any(|e| matches!(e, HistoryEntry::SkillContext(_)))
    );
}

struct SteeringModel {
    handle: std::sync::Arc<std::sync::Mutex<Option<codebase_agent::TurnInputHandle>>>,
    samples: usize,
}
impl codebase_agent::Model for SteeringModel {
    async fn sample(
        &mut self,
        _: codebase_agent::ModelRequest,
    ) -> Result<ModelResponse, codebase_agent::ModelError> {
        self.samples += 1;
        let handle = self.handle.lock().unwrap().clone().unwrap();
        let turn = handle.active_turn_id().unwrap();
        handle
            .steer(turn, TurnInput::new("bad", "use $missing").unwrap())
            .unwrap();
        handle
            .steer(
                turn,
                TurnInput::new("later", "preserve this later input").unwrap(),
            )
            .unwrap();
        Ok(ModelResponse::final_text("initial answer"))
    }
}

#[tokio::test]
async fn failed_steer_preserves_all_admitted_inputs_and_stops_sampling() {
    let fixture = Fixture::new();
    let shared = std::sync::Arc::new(std::sync::Mutex::new(None));
    let model = SteeringModel {
        handle: shared.clone(),
        samples: 0,
    };
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        ToolRegistry::new(repo).with_skills(fixture.session()),
        AgentLimits::new(2, 1024 * 1024).unwrap(),
        SessionIdentity::new("steer", "one").unwrap(),
    );
    *shared.lock().unwrap() = Some(agent.turn_input_handle());
    let result = agent
        .run_turn_with_steering(
            TurnInput::new("initial", "first request").unwrap(),
            &TurnCancellation::new(),
        )
        .await;
    assert_eq!(result, Err(TurnError::Skills(SkillError::UnknownSkill)));
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.samples, 1);
    let inputs: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|e| {
            if let HistoryEntry::UserMessage(s) = e {
                Some(s.as_str())
            } else {
                None
            }
        })
        .collect();
    assert_eq!(
        inputs,
        ["first request", "use $missing", "preserve this later input"]
    );
    assert!(history.skill_usage_manifest().is_empty());
}

#[tokio::test]
async fn cancelled_host_read_keeps_capacity_until_worker_exits_and_never_delivers_late_value() {
    let runtime = codebase_agent::ToolExecutionRuntime::new(1);
    let cancellation = TurnCancellation::new();
    let (started, observed) = tokio::sync::oneshot::channel();
    let (release, blocked) = std::sync::mpsc::channel();
    let running = runtime.clone();
    let token = cancellation.clone();
    let task = tokio::spawn(async move {
        running
            .run_host_job("test-skills", &token, move |_| {
                let _ = started.send(());
                blocked.recv().unwrap();
                "late body"
            })
            .await
    });
    observed.await.unwrap();
    cancellation.cancel();
    assert!(
        tokio::time::timeout(std::time::Duration::from_secs(2), task)
            .await
            .unwrap()
            .unwrap()
            .is_err()
    );
    assert_eq!(runtime.snapshot().running, 1);
    assert!(
        runtime
            .run_host_job("next", &TurnCancellation::new(), |_| "next")
            .await
            .is_err()
    );
    release.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        while runtime.snapshot().running != 0 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!(
        runtime
            .run_host_job("next", &TurnCancellation::new(), |_| "fresh")
            .await
            .unwrap(),
        "fresh"
    );
}

#[tokio::test]
async fn restored_compacted_clue_stays_historical_while_current_catalog_updates() {
    let fixture = Fixture::new();
    let repo = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
    let path = fixture.0.join("restore.jsonl");
    let store = JsonlThreadStore::create(&path, "skills-thread", &repo).unwrap();
    let mut first = fixture
        .agent(ScriptedModel::respond_with("done"))
        .with_thread_store(store)
        .unwrap();
    first.run_turn("$review first task").await.unwrap();
    drop(first);
    let mut store = JsonlThreadStore::open(&path).unwrap();
    store.compact("task summary").unwrap();
    let historical_manifest = store.restored_history().skill_usage_manifest();
    assert_eq!(historical_manifest.items.len(), 1);
    drop(store);
    fs::remove_file(fixture.0.join("packages/review/SKILL.md")).unwrap();
    let mut restored = fixture
        .agent(ScriptedModel::respond_with("continued"))
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
    restored.run_turn("continue").await.unwrap();
    let model = restored.into_model();
    let request = &model.received_requests()[0];
    assert!(request.history().iter().any(|entry| matches!(entry, HistoryEntry::SkillUsageManifest(manifest) if manifest == &historical_manifest)));
    assert!(matches!(
        request.history().first(),
        Some(HistoryEntry::CompactionSummary(_))
    ));
    let latest_catalog = request
        .history()
        .iter()
        .rev()
        .find(|entry| is_catalog(entry))
        .unwrap();
    assert!(matches!(latest_catalog, HistoryEntry::WorldState(update)
        if !update.snapshot.sections[&WorldStateSectionId::SkillCatalog].contains("Review code")));
    assert!(
        !request
            .history()
            .iter()
            .any(|entry| matches!(entry, HistoryEntry::SkillContext(_)))
    );
    assert!(
        fs::read_to_string(path).unwrap().contains("METHOD_V1"),
        "original facts are not rewritten"
    );
}
