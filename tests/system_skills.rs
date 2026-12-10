//! Model-independent proof of the shared runtime's bundled-skill boundary.
use clew::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelResponse, ProviderCallId,
    RepositoryBinding, SessionIdentity, ToolCallIntent, ToolRegistry,
    local_data_root::LocalDataRoot,
    skills::{SkillsSession, discover_roots, system_cache_root},
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};
static NEXT_FIXTURE: AtomicU64 = AtomicU64::new(0);
mod support;
use support::ScriptedModel;
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cba-system-runtime-{}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(path.join("repo")).unwrap();
        Self(fs::canonicalize(path).unwrap())
    }
    fn app(&self) -> LocalDataRoot {
        LocalDataRoot::new(self.0.join("home/.clew"))
    }
    fn repo(&self) -> RepositoryBinding {
        RepositoryBinding::new(self.0.join("repo")).unwrap()
    }
    fn agent(&self, model: ScriptedModel) -> Agent<ScriptedModel, ToolRegistry> {
        let repo = self.repo();
        let roots =
            discover_roots(&repo, repo.root(), &self.0.join("home"), &self.app(), &[]).unwrap();
        let skills = SkillsSession::new(roots, vec![], Default::default()).unwrap();
        Agent::with_tool_executor(
            model,
            ToolRegistry::new(repo).with_skills(skills),
            AgentLimits::new(4, 1024 * 1024).unwrap(),
            SessionIdentity::new("system-thread", "session").unwrap(),
        )
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const BODY: &str = "Use the bundled guides to explain Clew as a product.";
const RESOURCE_BODY: &str = "Create a direct child and submit its initial task.";

#[tokio::test]
async fn bundled_skill_is_read_by_real_tool_call_not_eagerly_injected_and_reopens() {
    let f = Fixture::new();
    let id = system_cache_root(&f.app()).join("clew-docs/SKILL.md");
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("docs"),
            "read_skill",
            serde_json::json!({"id":id}).to_string(),
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("reference"),
            "read_skill_resource",
            serde_json::json!({
                "id":id,
                "path":"references/conversations.md",
                "start_line":1,
                "end_line":200
            })
            .to_string(),
        )),
        ModelResponse::final_text("read"),
        ModelResponse::final_text("continue"),
    ]);
    let path = f.0.join("session.jsonl");
    let store = JsonlThreadStore::create(&path, "system-thread", &f.repo()).unwrap();
    let mut agent = f.agent(model).with_thread_store(store).unwrap();
    agent
        .run_turn("Find the Clew documentation entry.")
        .await
        .unwrap();
    agent
        .run_turn("Continue without reading it again.")
        .await
        .unwrap();
    let (model, _, history) = agent.into_parts();
    let requests = model.received_requests();
    assert_eq!(requests.len(), 4);
    assert!(!format!("{:?}", requests[0].history()).contains(BODY));
    assert!(format!("{:?}", requests[0].history()).contains("clew-docs"));
    assert!(format!("{:?}", requests[1].history()).contains(BODY));
    assert!(!format!("{:?}", requests[0].history()).contains(RESOURCE_BODY));
    assert!(!format!("{:?}", requests[1].history()).contains(RESOURCE_BODY));
    assert!(format!("{:?}", requests[2].history()).contains(RESOURCE_BODY));
    let served_resource = format!("{:?}", requests[2].history());
    for item in [
        "Desktop cross-thread collaboration",
        "list_threads",
        "create_thread",
        "message_thread",
        "read_thread",
        "Copy conversation ID",
        "Open project",
    ] {
        assert!(served_resource.contains(item), "missing {item}");
    }
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(
                |e| matches!(e,HistoryEntry::FunctionCallOutput(o) if o.content().contains(RESOURCE_BODY))
            )
            .count(),
        1
    );
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(
                |e| matches!(e,HistoryEntry::FunctionCallOutput(o) if o.content().contains(BODY))
            )
            .count(),
        1
    );
    let mut reopened = f
        .agent(ScriptedModel::respond_with("restored"))
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
    reopened.run_turn("Continue after restart.").await.unwrap();
    let restored_history = format!(
        "{:?}",
        reopened.into_model().received_requests()[0].history()
    );
    assert!(restored_history.contains(BODY));
    assert!(restored_history.contains(RESOURCE_BODY));
}

#[tokio::test]
async fn desktop_style_unique_name_submission_loads_bundled_skill_explicitly() {
    let f = Fixture::new();
    let mut agent = f.agent(ScriptedModel::respond_with("documentation available"));
    agent
        .run_turn("Use $clew-docs to check the available documentation.")
        .await
        .unwrap();
    let model = agent.into_model();
    assert!(
        model.received_requests()[0]
            .history()
            .iter()
            .any(|entry| matches!(entry,HistoryEntry::SkillContext(c) if c.content.contains(BODY)))
    );
}
