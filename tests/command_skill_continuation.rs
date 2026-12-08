use codebase_agent::skills::{SkillLimits, SkillRoot, SkillSource, SkillsSession};
use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, JsonlThreadStore, ManagedToolJob, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallContext,
    ToolCallIntent, ToolConcurrency, ToolExecutionKind, ToolExecutionRuntime, ToolExecutor,
    ToolFuture, ToolJob, ToolResult, ToolSpec, TurnCancellation,
};
use std::fs;
use std::path::PathBuf;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

mod support;
use support::ScriptedModel;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "command-skills-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("repo")).unwrap();
        let fixture = Self(root);
        fixture.add("existing");
        fixture
    }
    fn add(&self, name: &str) {
        let package = self.0.join(name);
        fs::create_dir_all(&package).unwrap();
        fs::write(
            package.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: Example method\n---\nMethod body\n"),
        )
        .unwrap();
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct Shutdown(ToolExecutionRuntime);
impl Drop for Shutdown {
    fn drop(&mut self) {
        self.0.request_shutdown();
    }
}

struct CommandsWithSkills {
    session: SkillsSession,
    active: Arc<AtomicBool>,
    release: Arc<AtomicBool>,
    polled: Arc<AtomicBool>,
}
impl ToolExecutor for CommandsWithSkills {
    fn skills_session(&self) -> Option<SkillsSession> {
        Some(self.session.clone())
    }
    fn specifications(&self) -> Vec<ToolSpec> {
        vec![
            ToolSpec::new("start_long", "Start fixture owner", serde_json::json!({})),
            ToolSpec::new("poll_long", "Observe fixture owner", serde_json::json!({}))
                .with_execution_kind(ToolExecutionKind::Coordination)
                .with_concurrency(ToolConcurrency::Shared),
        ]
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        panic!("fixture uses managed/coordination only")
    }
    fn prepare_managed(
        &mut self,
        name: &str,
        _: &str,
        _: Option<&ToolCallContext<'_>>,
    ) -> Option<ManagedToolJob> {
        if name != "start_long" {
            return None;
        }
        let active = self.active.clone();
        let release = self.release.clone();
        Some(Box::new(move |cancel, mut output| {
            active.store(true, Ordering::Release);
            output.publish(ToolResult::success("running"));
            while !release.load(Ordering::Acquire) && !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(1));
            }
            active.store(false, Ordering::Release);
        }))
    }
    fn prepare_coordination(
        &mut self,
        name: &str,
        _: &str,
        _: ToolCallContext<'_>,
        _: TurnCancellation,
    ) -> ToolFuture {
        assert_eq!(name, "poll_long");
        let active = self.active.clone();
        let polled = self.polled.clone();
        Box::pin(async move {
            assert!(active.load(Ordering::Acquire));
            polled.store(true, Ordering::Release);
            ToolResult::success("still running")
        })
    }
}

#[tokio::test]
async fn continuation_keeps_installed_skills_while_exclusive_command_runs_then_rediscovers_after_release()
 {
    continuation(false).await;
}

#[tokio::test]
async fn compaction_with_installed_skills_can_continue_while_command_keeps_exclusive_permit() {
    continuation(true).await;
}

struct Summary(Arc<AtomicU64>);
impl Compactor for Summary {
    async fn compact(&mut self, _: &ModelRequest) -> Result<String, CompactionError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        Ok("The command is still running; continue polling it.".into())
    }
}

async fn continuation(compact: bool) {
    let fixture = Fixture::new();
    let skills = SkillsSession::new(
        vec![SkillRoot {
            path: fixture.0.clone(),
            source: SkillSource::Extra,
        }],
        vec![],
        SkillLimits::default(),
    )
    .unwrap();
    let active = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let polled = Arc::new(AtomicBool::new(false));
    let runtime = ToolExecutionRuntime::new(1);
    let _shutdown = Shutdown(runtime.clone());
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("start"),
            "start_long",
            "{}",
        )),
        ModelResponse::final_text("started"),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("poll"),
            "poll_long",
            "{}",
        )),
        ModelResponse::final_text("polled"),
    ]);
    let tools = CommandsWithSkills {
        session: skills.clone(),
        active: active.clone(),
        release: release.clone(),
        polled: polled.clone(),
    };
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("command-skills", "session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone())
    .with_thread_store(
        JsonlThreadStore::create(
            fixture.0.join("thread.jsonl"),
            "command-skills",
            &RepositoryBinding::new(fixture.0.join("repo")).unwrap(),
        )
        .unwrap(),
    )
    .unwrap();

    agent
        .run_turn("use $existing then start long command")
        .await
        .unwrap();
    assert!(active.load(Ordering::Acquire));
    assert_eq!(runtime.snapshot().running, 1);
    assert!(skills.select_input("$existing", &[]).is_ok());
    let other_skills = skills.fork();
    let mut observer = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("observe"),
                "poll_long",
                "{}",
            )),
            ModelResponse::final_text("observed another owner's command"),
        ]),
        CommandsWithSkills {
            session: other_skills.clone(),
            active: active.clone(),
            release: release.clone(),
            polled: polled.clone(),
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("other-command-skills", "other-session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    fixture.add("new_method");

    // Active command owns the sole exclusive slot. Refresh must retain the old
    // catalog rather than bypass the gate or fail the continuation before poll.
    agent
        .refresh_skills(&TurnCancellation::new())
        .await
        .unwrap();
    assert!(skills.select_input("$new_method", &[]).is_err());
    assert!(skills.take_refresh_request());
    skills.request_refresh();
    observer
        .refresh_skills(&TurnCancellation::new())
        .await
        .unwrap();
    assert!(other_skills.select_input("$new_method", &[]).is_err());
    observer
        .run_turn("coordinate while another session owns exclusive work")
        .await
        .unwrap();
    assert!(polled.swap(false, Ordering::AcqRel));
    assert_eq!(runtime.snapshot().running, 1);
    let compactions = Arc::new(AtomicU64::new(0));
    let mut agent = agent
        .with_auto_compactor(
            Summary(compactions.clone()),
            if compact { 1 } else { 900 * 1024 },
        )
        .unwrap();
    agent.run_turn("poll the same command").await.unwrap();
    assert!(polled.load(Ordering::Acquire));
    assert_eq!(runtime.snapshot().running, 1);
    assert!(skills.select_input("$new_method", &[]).is_err());

    release.store(true, Ordering::Release);
    let deadline = Instant::now() + Duration::from_secs(5);
    while runtime.snapshot().running != 0 {
        assert!(Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    assert!(!active.load(Ordering::Acquire));
    agent
        .refresh_skills(&TurnCancellation::new())
        .await
        .unwrap();
    assert!(skills.select_input("$new_method", &[]).is_ok());
    assert!(!skills.take_refresh_request());
    assert_eq!(compactions.load(Ordering::Relaxed), u64::from(compact));
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 4);
    assert_eq!(history.skill_usage_manifest().items.len(), 1);
}
