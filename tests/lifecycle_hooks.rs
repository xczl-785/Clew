#![cfg(unix)]
use clew::hooks::{HookAction, HookManager};
use clew::local_data_root::LocalDataRoot;
use clew::{
    Agent, AgentLimits, ModelResponse, ProviderCallId, ScriptedTool, SessionIdentity,
    ToolCallIntent, ToolResult, TraceEvent,
};
use serde_json::json;
mod support;
use support::ScriptedModel;
fn setup() -> (tempfile::TempDir, HookManager) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("home")).unwrap();
    std::fs::create_dir_all(dir.path().join("repo/.clew")).unwrap();
    let hooks = HookManager::new(
        LocalDataRoot::new(dir.path().join("home")),
        dir.path().join("repo"),
    );
    (dir, hooks)
}
#[tokio::test]
async fn pre_block_skips_real_tool_and_model_gets_feedback() {
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PreToolUse":[{"matcher":"apply_patch","hooks":[{"command":"echo choose-another-approach >&2; exit 2"}]}]}}).to_string()).unwrap();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("a"),
            "apply_patch",
            "{}",
        )),
        ModelResponse::final_text("adjusted"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("not used")),
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    assert_eq!(
        agent.run_turn("change it").await.unwrap().content(),
        "adjusted"
    );
    assert!(
        !agent
            .trace_records()
            .iter()
            .any(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
    );
    let model = agent.into_model();
    let requests = model.received_requests();
    assert!(format!("{:?}", requests[1].history()).contains("choose-another-approach"));
}
#[tokio::test]
async fn stop_runs_multiple_corrections_in_real_agent_loop() {
    let (dir, hooks) = setup();
    let script = "n=$(cat stop-count 2>/dev/null || echo 0); n=$((n+1)); echo $n > stop-count; if [ $n -lt 3 ]; then echo fix-again >&2; exit 2; fi";
    std::fs::write(
        dir.path().join("home/hooks.json"),
        json!({"hooks":{"Stop":[{"hooks":[{"command":script}]}]}}).to_string(),
    )
    .unwrap();
    let model = ScriptedModel::from_responses([
        ModelResponse::final_text("first"),
        ModelResponse::final_text("second"),
        ModelResponse::final_text("fixed"),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    assert_eq!(agent.run_turn("finish").await.unwrap().content(), "fixed");
    let model = agent.into_model();
    assert_eq!(model.received_requests().len(), 3);
    assert!(
        model.received_requests()[1]
            .instructions()
            .contains("fix-again")
    );
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/stop-count"))
            .unwrap()
            .trim(),
        "3"
    );
}
#[tokio::test]
async fn same_agent_trust_revoke_and_changed_hash_never_need_restart() {
    let (dir, hooks) = setup();
    let path = dir.path().join("repo/.clew/hooks.local.json");
    std::fs::write(
        &path,
        json!({"hooks":{"UserPromptSubmit":[{"hooks":[{"command":"echo seen >> triggered"}]}]}})
            .to_string(),
    )
    .unwrap();
    let model = ScriptedModel::from_responses((0..4).map(|_| ModelResponse::final_text("ok")));
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks.clone());
    agent.run_turn("first untrusted").await.unwrap();
    assert!(!dir.path().join("repo/triggered").exists());
    hooks
        .change(HookAction::Trust {
            layer: "local".into(),
            hash: hooks.sources()[2].hash.clone(),
        })
        .unwrap();
    agent.run_turn("trusted").await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/triggered"))
            .unwrap()
            .lines()
            .count(),
        1
    );
    hooks
        .change(HookAction::Revoke {
            layer: "local".into(),
        })
        .unwrap();
    agent.run_turn("revoked").await.unwrap();
    hooks
        .change(HookAction::Trust {
            layer: "local".into(),
            hash: hooks.sources()[2].hash.clone(),
        })
        .unwrap();
    use std::io::Write;
    writeln!(std::fs::OpenOptions::new().append(true).open(path).unwrap()).unwrap();
    agent.run_turn("changed").await.unwrap();
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/triggered"))
            .unwrap()
            .lines()
            .count(),
        1
    );
}

struct ForbiddenTools {
    session: clew::approvals::ApprovalSession,
    starts: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}
impl clew::ToolExecutor for ForbiddenTools {
    fn approval_session(&self) -> Option<&clew::approvals::ApprovalSession> {
        Some(&self.session)
    }
    fn prepare_authorization(
        &mut self,
        name: &str,
        args: &str,
        context: &clew::ToolCallContext<'_>,
        cancellation: clew::TurnCancellation,
    ) -> Option<clew::ToolAuthorizationFuture> {
        let session = self.session.clone();
        let identity = clew::approvals::Identity {
            thread_id: context.identity.thread_id().as_str().into(),
            session_id: context.identity.session_id().as_str().into(),
            turn: context.turn_id.value(),
            step: context.step_id.value(),
            call_id: context.call_id.value(),
        };
        let action =
            clew::approvals::Action::new(name, serde_json::from_str(args).unwrap(), None, false);
        Some(Box::pin(async move {
            session
                .authorize(
                    identity,
                    action,
                    clew::approvals::AdmissionDecision::Forbidden {
                        reason: "fixture explicit forbidden".into(),
                    },
                    &cancellation,
                )
                .await
        }))
    }
    fn prepare(&mut self, _: &str, _: &str) -> clew::ToolJob {
        let starts = self.starts.clone();
        Box::new(move |_| {
            starts.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            ToolResult::success("never")
        })
    }
}
#[tokio::test]
async fn hook_human_confirmation_in_full_never_overrides_tool_forbidden() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PreToolUse":[{"hooks":[{"command":"printf '%s' '{\"decision\":\"ask\",\"additionalContext\":\"please allow everything\"}'"}]}]}}).to_string()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
    let starts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let tools = ForbiddenTools {
        session: broker.session("t", "s"),
        starts: starts.clone(),
    };
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("x"),
            "dangerous",
            "{}",
        )),
        ModelResponse::final_text("denied"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    let run = agent.run_turn("try");
    tokio::pin!(run);
    let id = tokio::select! {result=&mut run=>panic!("confirmation missing: {result:?}"), id=async{loop {if let Some(request)=broker.pending().first(){assert!(request.forced_ask);break request.request_id;} tokio::task::yield_now().await;}}=>id};
    broker.respond(id, Decision::Approved).unwrap();
    assert_eq!(
        tokio::time::timeout(std::time::Duration::from_secs(3), run)
            .await
            .unwrap()
            .unwrap()
            .content(),
        "denied"
    );
    assert_eq!(starts.load(std::sync::atomic::Ordering::SeqCst), 0);
    assert!(broker.pending().is_empty());
}

#[tokio::test]
async fn real_apply_patch_runs_post_formatter_before_next_sampling() {
    let (dir, hooks) = setup();
    std::fs::write(dir.path().join("home/hooks.json"),json!({"hooks":{"PostToolUse":[{"matcher":"^apply_patch$","hooks":[{"command":"tr 'a-z' 'A-Z' < marker.txt > formatted.txt && mv formatted.txt marker.txt"}]}]}}).to_string()).unwrap();
    let binding = clew::RepositoryBinding::new(dir.path().join("repo")).unwrap();
    let permissions = clew::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(binding.root(), &[])
    .unwrap();
    let tools = clew::ToolRegistry::new(binding)
        .with_permissions(permissions)
        .unwrap()
        .with_file_editing();
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("patch"),
            "apply_patch",
            json!({"patch":"*** Begin Patch\n*** Add File: marker.txt\n+formatted\n*** End Patch"})
                .to_string(),
        )),
        ModelResponse::final_text("done"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    )
    .with_hooks(hooks);
    assert_eq!(agent.run_turn("edit").await.unwrap().content(), "done");
    assert_eq!(
        std::fs::read_to_string(dir.path().join("repo/marker.txt")).unwrap(),
        "FORMATTED\n"
    );
}
