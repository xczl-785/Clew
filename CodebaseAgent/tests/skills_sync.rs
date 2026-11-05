use codebase_agent::skills::{SkillLimits, SkillRoot, SkillSource, SkillsSession};
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, RepositoryBinding, SessionIdentity,
    ToolRegistry,
};

mod support;
use support::ScriptedModel;

struct Case(std::path::PathBuf);
impl Case {
    fn new() -> Self {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!("skills-sync-{}-{stamp}", std::process::id()));
        std::fs::create_dir_all(path.join("skills/method")).unwrap();
        std::fs::create_dir_all(path.join("repo")).unwrap();
        Self(path)
    }
    fn write(&self, description: &str, body: &str) {
        std::fs::write(
            self.0.join("skills/method/SKILL.md"),
            format!("---\nname: method\ndescription: {description}\n---\n{body}\n"),
        )
        .unwrap();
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
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn catalog_updates(history: &[HistoryEntry]) -> Vec<String> {
    history
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::WorldState(update) => {
                serde_json::to_value(&update.snapshot).unwrap()["sections"]["skill_catalog"]
                    .as_str()
                    .map(str::to_owned)
            }
            _ => None,
        })
        .collect()
}

#[test]
fn partial_multi_root_scan_preserves_old_view_and_does_not_report_missing_identity_as_deleted() {
    use codebase_agent::{TurnCancellation, skills::SkillError};
    let case = Case::new();
    case.write("last complete", "body");
    let other = case.0.join("other");
    std::fs::create_dir(&other).unwrap();
    let session = SkillsSession::new(
        vec![
            SkillRoot {
                path: case.0.join("skills"),
                source: SkillSource::Extra,
            },
            SkillRoot {
                path: other.clone(),
                source: SkillSource::Extra,
            },
        ],
        vec![],
        SkillLimits::default(),
    )
    .unwrap();
    let token = TurnCancellation::new();
    session.install_catalog(session.discover(&token).unwrap());
    let id = std::fs::canonicalize(case.0.join("skills/method/SKILL.md")).unwrap();
    std::fs::remove_file(&id).unwrap();
    std::fs::remove_dir(&other).unwrap();
    session.install_catalog(session.discover(&token).unwrap());
    let view = session.render_catalog().unwrap();
    assert!(view.contains("unverified") && view.contains("last complete"));
    assert_eq!(
        session.read_main(&id, &token),
        Err(SkillError::IncompleteCatalog)
    );
    std::fs::create_dir(&other).unwrap();
    session.install_catalog(session.discover(&token).unwrap());
    assert_eq!(
        session.read_main(&id, &token),
        Err(SkillError::UnknownSkill)
    );
    assert!(!session.render_catalog().unwrap().contains("last complete"));
}

#[tokio::test]
async fn catalog_changes_append_host_state_and_leave_prior_prefix_untouched() {
    let case = Case::new();
    case.write("initial description", "BODY_V1");
    let tools = ToolRegistry::new(RepositoryBinding::new(case.0.join("repo")).unwrap())
        .with_skills(case.session());
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses((0..3).map(|_| ModelResponse::final_text("done"))),
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("skills-sync", "first").unwrap(),
    );
    agent.run_turn("one").await.unwrap();
    agent.run_turn("two").await.unwrap();
    case.write("updated description", "BODY_V2");
    agent.run_turn("three").await.unwrap();
    let (model, _, _) = agent.into_parts();
    let requests = model.received_requests();
    assert!(
        matches!(&requests[0].history()[0],HistoryEntry::UserMessage(text) if text=="one"),
        "catalog must not be a synthetic user prefix"
    );
    assert_eq!(catalog_updates(requests[0].history()).len(), 1);
    assert_eq!(catalog_updates(requests[1].history()).len(), 1);
    assert_eq!(catalog_updates(requests[2].history()).len(), 2);
    assert!(requests[2].history().starts_with(requests[1].history()));
    assert!(
        catalog_updates(requests[2].history())
            .last()
            .unwrap()
            .contains("updated description")
    );
    assert!(
        !format!("{:?}", requests[2].history()).contains("BODY_V2"),
        "directory refresh must not inject method bodies"
    );
}

#[tokio::test]
async fn native_watcher_updates_the_next_step_without_injecting_new_body() {
    use codebase_agent::{
        ProviderCallId, ToolCallIntent, ToolExecutor, ToolJob, ToolResult, ToolSpec,
    };
    struct ChangingTools {
        session: SkillsSession,
        file: std::path::PathBuf,
    }
    impl ToolExecutor for ChangingTools {
        fn skills_session(&self) -> Option<SkillsSession> {
            Some(self.session.clone())
        }
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![ToolSpec::new(
                "change",
                "test change",
                serde_json::json!({"type":"object"}),
            )]
        }
        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            let path = self.file.clone();
            let session = self.session.clone();
            Box::new(move |_| {
                std::fs::write(
                    path,
                    "---\nname: method\ndescription: watched description\n---\nUNLOADED_BODY\n",
                )
                .unwrap();
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
                while !session.needs_refresh() && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                if session.needs_refresh() {
                    ToolResult::success("observed")
                } else {
                    ToolResult::failure("watch event absent")
                }
            })
        }
    }
    let case = Case::new();
    case.write("initial description", "BODY_V1");
    let session = case.session();
    session.start_watching().unwrap();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("change-1"),
                "change",
                "{}",
            )),
            ModelResponse::final_text("done"),
        ]),
        ChangingTools {
            session,
            file: case.0.join("skills/method/SKILL.md"),
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("skills-watch", "first").unwrap(),
    );
    agent.run_turn("watch").await.unwrap();
    let (model, _, history) = agent.into_parts();
    assert!(history.entries().iter().any(|entry| matches!(entry,HistoryEntry::FunctionCallOutput(output) if output.content()=="observed" && !output.is_error())));
    let requests = model.received_requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].history().starts_with(requests[0].history()));
    assert!(
        catalog_updates(requests[1].history())
            .last()
            .unwrap()
            .contains("watched description")
    );
    assert!(!format!("{history:?}").contains("UNLOADED_BODY"));
}
