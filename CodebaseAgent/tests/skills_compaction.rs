use codebase_agent::skills::{
    SkillError, SkillLimits, SkillRoot, SkillSource, SkillUsageManifest, SkillUsageStatus,
    SkillsSession,
};
use codebase_agent::world_state::WorldStateSectionId;
use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, Model,
    ModelError, ModelRequest, ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity,
    TokenContextPolicy, ToolCallIntent, ToolRegistry, TurnError,
};
use std::{
    collections::VecDeque,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let root = std::env::temp_dir().join(format!(
            "skills-compaction-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("packages/review")).unwrap();
        fs::create_dir_all(root.join("repo")).unwrap();
        let fixture = Self(root);
        fixture.write("METHOD_V1");
        fixture
    }
    fn write(&self, body: &str) {
        fs::write(self.0.join("packages/review/SKILL.md"), method(body)).unwrap();
    }
    fn id(&self) -> PathBuf {
        self.0
            .join("packages/review/SKILL.md")
            .canonicalize()
            .unwrap()
    }
    fn agent(&self, model: CapturingModel) -> Agent<CapturingModel, ToolRegistry> {
        let repository = RepositoryBinding::new(self.0.join("repo")).unwrap();
        let store =
            JsonlThreadStore::create(self.0.join("thread.jsonl"), "skills-thread", &repository)
                .unwrap();
        let session = SkillsSession::new(
            vec![SkillRoot {
                path: self.0.join("packages"),
                source: SkillSource::Extra,
            }],
            vec![],
            SkillLimits::default(),
        )
        .unwrap();
        let limits = AgentLimits::new(3, 1024 * 1024)
            .unwrap()
            .with_token_context(TokenContextPolicy::new(1000, 100, 100).unwrap());
        Agent::with_tool_executor(
            model,
            ToolRegistry::new(repository).with_skills(session),
            limits,
            SessionIdentity::new("skills-thread", "skills-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn method(body: &str) -> String {
    format!("---\nname: review\ndescription: Review code\n---\n{body}\n")
}
fn read(id: &PathBuf, call: &str) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(call),
        "read_skill",
        serde_json::json!({"id":id}).to_string(),
    ))
}

struct CapturingModel {
    responses: VecDeque<ModelResponse>,
    requests: Vec<ModelRequest>,
}
impl CapturingModel {
    fn new(responses: impl IntoIterator<Item = ModelResponse>) -> Self {
        Self {
            responses: responses.into_iter().collect(),
            requests: Vec::new(),
        }
    }
}
impl Model for CapturingModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.push(request);
        Ok(self
            .responses
            .pop_front()
            .expect("unexpected extra sampling"))
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        assert!(
            request.history().iter().any(|entry| {
                matches!(entry, HistoryEntry::WorldState(update)
                    if update.render().contains("Repository tools are read-only"))
            }),
            "every capacity estimate, including replacement validation, needs tool context"
        );
        Some(
            if request.history().iter().any(|entry| {
                matches!(
                    entry,
                    HistoryEntry::FunctionCallOutput(_) | HistoryEntry::SkillContext(_)
                )
            }) {
                200
            } else {
                1
            },
        )
    }
}
enum Mutation {
    Update,
    Delete,
    Offline,
}
struct MutatingCompactor {
    root: PathBuf,
    mutation: Mutation,
    calls: Arc<AtomicUsize>,
}
impl Compactor for MutatingCompactor {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        let index = self.calls.fetch_add(1, Ordering::SeqCst);
        let text = format!("{:?}", request.history());
        assert!(
            text.contains(if index == 0 { "METHOD_V1" } else { "METHOD_V2" }),
            "compactor must observe the actually read body"
        );
        if index == 0 {
            match self.mutation {
                Mutation::Update => fs::write(
                    self.root.join("packages/review/SKILL.md"),
                    method("METHOD_V2"),
                )
                .unwrap(),
                Mutation::Delete => {
                    fs::remove_file(self.root.join("packages/review/SKILL.md")).unwrap()
                }
                Mutation::Offline => fs::rename(
                    self.root.join("packages"),
                    self.root.join("offline-packages"),
                )
                .unwrap(),
            }
        }
        Ok("Method body intentionally omitted from replacement.".to_owned())
    }
}

#[tokio::test]
async fn repeated_actual_compaction_preserves_clues_and_rereads_latest_body() {
    let fixture = Fixture::new();
    let id = fixture.id();
    let calls = Arc::new(AtomicUsize::new(0));
    let model = CapturingModel::new([
        read(&id, "read-v1"),
        read(&id, "read-v2"),
        ModelResponse::final_text("done"),
    ]);
    let mut agent = fixture
        .agent(model)
        .with_auto_compactor(
            MutatingCompactor {
                root: fixture.0.clone(),
                mutation: Mutation::Update,
                calls: calls.clone(),
            },
            900 * 1024,
        )
        .unwrap();
    agent.run_turn("review this repository").await.unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    let (model, _, history, _) = agent.into_components();
    assert_eq!(model.requests.len(), 3);
    for request in &model.requests[1..] {
        assert!(matches!(
            request.history().first(),
            Some(HistoryEntry::CompactionSummary(_))
        ));
        assert!(matches!(
            &request.history()[1],
            HistoryEntry::SkillUsageManifest(_)
        ));
        assert!(
            matches!(&request.history()[2], HistoryEntry::WorldState(update)
                if update.changed.contains(&WorldStateSectionId::SkillCatalog)
                    && update.snapshot.sections[&WorldStateSectionId::SkillCatalog].contains("Review code"))
        );
        assert!(request.history().iter().any(|entry|matches!(entry,HistoryEntry::SkillUsageManifest(manifest) if manifest.items.len()==1 && manifest.items[0].usage.id==id)));
        let visible = format!("{:?}", request.history());
        assert!(!visible.contains("METHOD_V1"));
        assert!(!visible.contains("METHOD_V2"));
    }
    assert_eq!(history.skill_usage_manifest().items.len(), 1);
    assert_eq!(
        history.skill_usage_manifest().items[0].status,
        SkillUsageStatus::Available
    );
    let records = fs::read_to_string(fixture.0.join("thread.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .collect::<Vec<_>>();
    let checkpoints = records
        .iter()
        .filter(|record| record["event"] == "world_state_compaction_checkpoint")
        .collect::<Vec<_>>();
    assert_eq!(checkpoints.len(), 2);
    for checkpoint in checkpoints {
        assert!(checkpoint["world_state"]["sections"]["skill_catalog"].is_string());
        let manifest: SkillUsageManifest =
            serde_json::from_value(checkpoint["skill_usage"].clone()).unwrap();
        assert_eq!(manifest.items.len(), 1);
        assert_eq!(manifest.items[0].usage.id, id);
        assert_eq!(manifest.items[0].status, SkillUsageStatus::Available);
        assert!(!manifest.truncated);
    }
}

#[tokio::test]
async fn deleted_current_explicit_method_stops_after_compactor_without_checkpoint() {
    let fixture = Fixture::new();
    let id = fixture.id();
    let calls = Arc::new(AtomicUsize::new(0));
    let log = fixture.0.join("thread.jsonl");
    let model = CapturingModel::new([
        read(&id, "first"),
        ModelResponse::final_text("must not sample"),
    ]);
    let mut agent = fixture
        .agent(model)
        .with_auto_compactor(
            MutatingCompactor {
                root: fixture.0.clone(),
                mutation: Mutation::Delete,
                calls: calls.clone(),
            },
            900 * 1024,
        )
        .unwrap();
    assert_eq!(
        agent.run_turn("use $review").await,
        Err(TurnError::Skills(SkillError::UnknownSkill))
    );
    let (model, _, history, _) = agent.into_components();
    assert_eq!(model.requests.len(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    assert!(history.entries().iter().any(|entry|matches!(entry,HistoryEntry::SkillContext(context) if context.content.contains("METHOD_V1"))));
    let content = fs::read_to_string(log).unwrap();
    assert!(content.lines().all(|line| {
        let record: serde_json::Value = serde_json::from_str(line).unwrap();
        !record["event"]
            .as_str()
            .unwrap()
            .ends_with("compaction_checkpoint")
    }));
    assert!(content.contains("\"event\":\"turn_failed\""));
}

#[tokio::test]
async fn inaccessible_discovery_root_keeps_unverified_clue_after_actual_compaction() {
    let fixture = Fixture::new();
    let id = fixture.id();
    let calls = Arc::new(AtomicUsize::new(0));
    let model = CapturingModel::new([
        read(&id, "first"),
        ModelResponse::final_text("explain unavailable method"),
    ]);
    let mut agent = fixture
        .agent(model)
        .with_auto_compactor(
            MutatingCompactor {
                root: fixture.0.clone(),
                mutation: Mutation::Offline,
                calls: calls.clone(),
            },
            900 * 1024,
        )
        .unwrap();
    agent.run_turn("review this repository").await.unwrap();
    let (model, _, history, _) = agent.into_components();
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    let usage = history.skill_usage_manifest();
    assert_eq!(usage.items.len(), 1);
    assert_eq!(usage.items[0].status, SkillUsageStatus::Unverified);
    let request = &model.requests[1];
    assert!(!format!("{:?}", request.history()).contains("METHOD_V1"));
    assert!(request.history().iter().any(|entry|matches!(entry,HistoryEntry::SkillUsageManifest(manifest) if manifest.items[0].status==SkillUsageStatus::Unverified)));
}
