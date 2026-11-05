use codebase_agent::skills::{SkillLimits, SkillRoot, SkillSource, SkillsSession};
use codebase_agent::world_state::{WorldStateSectionId, WorldStateSnapshot};
use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, Model,
    ModelError, ModelRequest, ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity,
    TokenContextPolicy, ToolCallIntent, ToolRegistry, TurnCancellation,
};
use serde_json::Value;
use std::{fs, path::PathBuf};

mod support;
use support::ScriptedModel;

struct Case(PathBuf);
impl Case {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("skills-sync-life-{}-{stamp}", std::process::id()));
        fs::create_dir_all(root.join("skills/method")).unwrap();
        fs::create_dir_all(root.join("repo")).unwrap();
        fs::write(root.join("repo/main.rs"), "fn main() {}\n").unwrap();
        let case = Self(root);
        case.write("BEFORE_COMPACTION");
        case
    }
    fn write(&self, description: &str) {
        fs::write(self.0.join("skills/method/SKILL.md"), format!("---\nname: method\ndescription: {description}\n---\nBODY_NOT_AUTOMATICALLY_LOADED\n")).unwrap();
    }
    fn repository(&self) -> RepositoryBinding {
        RepositoryBinding::new(self.0.join("repo")).unwrap()
    }
    fn session(&self) -> SkillsSession {
        SkillsSession::new(
            vec![SkillRoot {
                path: self.0.join("skills"),
                source: SkillSource::Extra,
            }],
            vec![],
            SkillLimits::default(),
        )
        .unwrap()
    }
    fn tools(&self, session: SkillsSession) -> ToolRegistry {
        ToolRegistry::new(self.repository()).with_skills(session)
    }
    fn store(&self) -> JsonlThreadStore {
        JsonlThreadStore::create(
            self.0.join("thread.jsonl"),
            "skills-life",
            &self.repository(),
        )
        .unwrap()
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn snapshots(history: &[HistoryEntry]) -> Vec<&WorldStateSnapshot> {
    history
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::WorldState(update) => Some(&update.snapshot),
            _ => None,
        })
        .collect()
}
fn catalog(snapshot: &WorldStateSnapshot) -> Value {
    serde_json::from_str(&snapshot.sections[&WorldStateSectionId::SkillCatalog]).unwrap()
}

struct CapturingModel {
    requests: Vec<ModelRequest>,
}
impl Model for CapturingModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.requests.push(request);
        Ok(if self.requests.len() == 1 {
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("read"),
                "read_file",
                r#"{"path":"main.rs","start_line":1,"end_line":1}"#,
            ))
        } else {
            ModelResponse::final_text("continued")
        })
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        Some(
            if request
                .history()
                .iter()
                .any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
            {
                200
            } else {
                1
            },
        )
    }
}

struct MutatingCompactor {
    path: PathBuf,
    delete: bool,
}
impl Compactor for MutatingCompactor {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        assert!(
            snapshots(request.history()).last().unwrap().sections
                [&WorldStateSectionId::SkillCatalog]
                .contains("BEFORE_COMPACTION")
        );
        // Mutation occurs after the prepared source request was captured, while
        // the Agent is awaiting its compactor, without a timing-based sleep.
        tokio::task::yield_now().await;
        if self.delete {
            fs::remove_file(&self.path).unwrap();
        } else {
            fs::write(
                &self.path,
                "---\nname: method\ndescription: AFTER_COMPACTION\n---\nnew body\n",
            )
            .unwrap();
        }
        Ok("Short summary without directory metadata.".into())
    }
}

#[tokio::test]
async fn compaction_mutations_use_one_current_snapshot_for_checkpoint_and_first_request() {
    for delete in [false, true] {
        let case = Case::new();
        let mut agent = Agent::with_tool_executor(
            CapturingModel { requests: vec![] },
            case.tools(case.session()),
            AgentLimits::new(1, 1_000_000)
                .unwrap()
                .with_token_context(TokenContextPolicy::new(1000, 100, 100).unwrap()),
            SessionIdentity::new("skills-life", "compacting").unwrap(),
        )
        .with_thread_store(case.store())
        .unwrap()
        .with_auto_compactor(
            MutatingCompactor {
                path: case.0.join("skills/method/SKILL.md"),
                delete,
            },
            1,
        )
        .unwrap();
        assert_eq!(
            agent.run_turn("read main.rs").await.unwrap().content(),
            "continued"
        );
        let (model, _, history) = agent.into_parts();
        assert_eq!(model.requests.len(), 2);
        let first_after = &model.requests[1];
        assert!(matches!(
            first_after.history()[0],
            HistoryEntry::CompactionSummary(_)
        ));
        let states = snapshots(first_after.history());
        assert_eq!(
            states.len(),
            1,
            "replacement must not append a second update to repair a stale checkpoint"
        );
        let current = catalog(states[0]);
        assert_eq!(current["complete"], true);
        if delete {
            assert!(current["skills"].as_array().unwrap().is_empty());
        } else {
            assert_eq!(current["skills"][0]["description"], "AFTER_COMPACTION");
        }
        assert!(
            !states[0].sections[&WorldStateSectionId::SkillCatalog].contains("BEFORE_COMPACTION")
        );
        let records: Vec<Value> = fs::read_to_string(case.0.join("thread.jsonl"))
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        let checkpoints: Vec<_> = records
            .iter()
            .filter(|record| record["event"] == "world_state_compaction_checkpoint")
            .collect();
        assert_eq!(checkpoints.len(), 1);
        assert_eq!(
            checkpoints[0]["world_state"],
            serde_json::to_value(states[0]).unwrap()
        );
        assert_eq!(snapshots(history.entries()).len(), 1);
        let restored = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
        assert_eq!(snapshots(restored.restored_history().entries()), states);
    }
}

#[tokio::test]
async fn reopened_session_rechecks_current_directory_and_preserves_historical_state() {
    let case = Case::new();
    let mut first = Agent::with_tool_executor(
        ScriptedModel::respond_with("first"),
        case.tools(case.session()),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("skills-life", "first").unwrap(),
    )
    .with_thread_store(case.store())
    .unwrap();
    first.run_turn("first").await.unwrap();
    drop(first);
    case.write("AFTER_REOPEN");
    let mut reopened = Agent::with_tool_executor(
        ScriptedModel::respond_with("reopened"),
        case.tools(case.session()),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("skills-life", "reopened").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap())
    .unwrap();
    reopened.run_turn("continue").await.unwrap();
    let (model, _, _) = reopened.into_parts();
    let states = snapshots(model.received_requests()[0].history());
    assert_eq!(states.len(), 2);
    assert_eq!(
        catalog(states[0])["skills"][0]["description"],
        "BEFORE_COMPACTION"
    );
    assert_eq!(
        catalog(states[1])["skills"][0]["description"],
        "AFTER_REOPEN"
    );
}

#[tokio::test]
async fn forked_skill_source_discovers_current_metadata_before_child_request() {
    let case = Case::new();
    let parent = case.session();
    parent.install_catalog(parent.discover(&TurnCancellation::new()).unwrap());
    let child = parent.fork();
    case.write("CHILD_CURRENT");
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("child"),
        case.tools(child),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("child-thread", "child-session").unwrap(),
    );
    agent.run_turn("child task").await.unwrap();
    let (model, _, _) = agent.into_parts();
    let states = snapshots(model.received_requests()[0].history());
    assert_eq!(states.len(), 1);
    assert_eq!(
        catalog(states[0])["skills"][0]["description"],
        "CHILD_CURRENT"
    );
    let parent_view: Value = serde_json::from_str(&parent.render_catalog().unwrap()).unwrap();
    assert_eq!(parent_view["skills"][0]["description"], "BEFORE_COMPACTION");
}
