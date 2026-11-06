//! Approval waiting must precede real worker admission, including cancellation.
use codebase_agent::approvals::{
    Action, ApprovalBroker, ApprovalMode, ApprovalSession, Decision, Identity,
};
use codebase_agent::{
    Agent, AgentLimits, ModelResponse, ProviderCallId, SessionIdentity, ToolAuthorizationFuture,
    ToolCallContext, ToolCallIntent, ToolExecutionRuntime, ToolExecutor, ToolJob, ToolResult,
    TurnCancellation, TurnError,
};
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
mod support;
use support::ScriptedModel;

struct ApprovedTools {
    session: ApprovalSession,
    starts: Arc<AtomicUsize>,
}
impl ToolExecutor for ApprovedTools {
    fn prepare_authorization(
        &mut self,
        name: &str,
        args: &str,
        context: &ToolCallContext<'_>,
        cancellation: TurnCancellation,
    ) -> Option<ToolAuthorizationFuture> {
        let session = self.session.clone();
        let identity = Identity {
            thread_id: context.identity.thread_id().as_str().into(),
            session_id: context.identity.session_id().as_str().into(),
            turn: context.turn_id.value(),
            step: context.step_id.value(),
            call_id: context.call_id.value(),
        };
        let action = Action::new(name, serde_json::from_str(args).unwrap(), None, false);
        Some(Box::pin(async move {
            session
                .authorize(identity, action, true, &cancellation)
                .await
        }))
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        let starts = self.starts.clone();
        Box::new(move |_| {
            starts.fetch_add(1, Ordering::SeqCst);
            ToolResult::success("done")
        })
    }
}

fn agent(
    broker: &ApprovalBroker,
    starts: Arc<AtomicUsize>,
    runtime: ToolExecutionRuntime,
) -> Agent<ScriptedModel, ApprovedTools> {
    let tools = ApprovedTools {
        session: broker.session("thread", "session"),
        starts,
    };
    let model = ScriptedModel::from_responses(vec![
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("call"),
            "write",
            json!({"target":"a"}).to_string(),
        )),
        ModelResponse::final_text("done"),
    ]);
    Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(2, 65536).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_tool_execution_runtime(runtime)
}

async fn pending(broker: &ApprovalBroker) -> u64 {
    tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            if let Some(request) = broker.pending().first() {
                return request.request_id;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("approval request must become visible")
}

#[tokio::test]
async fn approval_wait_has_no_worker_and_approved_action_executes_once() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let starts = Arc::new(AtomicUsize::new(0));
    let runtime = ToolExecutionRuntime::new(2);
    let mut agent = agent(&broker, starts.clone(), runtime.clone());
    let run = agent.run_turn("write a file");
    tokio::pin!(run);
    let id = tokio::select! { _=&mut run => panic!("unapproved action executed"), id=pending(&broker)=>id };
    assert_eq!(runtime.snapshot().running, 0);
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    broker.respond(id, Decision::Approved).unwrap();
    run.await.unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 1);
    assert!(broker.respond(id, Decision::Approved).is_err());
}

#[tokio::test]
async fn cancel_waiting_approval_never_starts_worker_or_accepts_late_reply() {
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let starts = Arc::new(AtomicUsize::new(0));
    let runtime = ToolExecutionRuntime::new(2);
    let mut agent = agent(&broker, starts.clone(), runtime.clone());
    let cancel = TurnCancellation::new();
    let run = agent.run_turn_with_cancellation("write a file", &cancel);
    tokio::pin!(run);
    let id = tokio::select! { _=&mut run => panic!("unapproved action executed"), id=pending(&broker)=>id };
    cancel.cancel();
    assert!(matches!(run.await, Err(TurnError::Cancelled)));
    assert_eq!(starts.load(Ordering::SeqCst), 0);
    assert_eq!(runtime.snapshot().running, 0);
    assert!(broker.respond(id, Decision::Approved).is_err());
}

#[tokio::test]
async fn cache_capacity_downgrade_is_reflected_in_the_actual_worker_receipt() {
    use codebase_agent::approvals::{ApprovalRequest, ApprovalReviewer};
    struct SessionReviewer;
    impl ApprovalReviewer for SessionReviewer {
        fn review<'a>(
            &'a self,
            _: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Decision> {
            Box::pin(async { Decision::ApprovedForSession })
        }
    }
    let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
    broker.set_reviewer(Some(Arc::new(SessionReviewer)));
    let starts = Arc::new(AtomicUsize::new(0));
    let tools = ApprovedTools {
        session: broker.session("thread", "session"),
        starts: starts.clone(),
    };
    let mut responses = Vec::new();
    for index in 0..65 {
        responses.push(ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new(format!("call-{index}")),
            "write",
            json!({"target":index}).to_string(),
        )));
    }
    responses.push(ModelResponse::final_text("done"));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses(responses),
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    agent
        .run_turn("write exactly these distinct targets")
        .await
        .unwrap();
    assert_eq!(starts.load(Ordering::SeqCst), 65);
    let (_, _, history) = agent.into_parts();
    let receipts: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            codebase_agent::HistoryEntry::FunctionCallOutput(output) => output.approval(),
            _ => None,
        })
        .collect();
    assert_eq!(receipts.len(), 65);
    assert_eq!(receipts[63].decision, Some(Decision::ApprovedForSession));
    assert_eq!(receipts[64].decision, Some(Decision::Approved));
    assert!(receipts[64].start_admitted);
}

struct Workspace(std::path::PathBuf);
impl Workspace {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-approval-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(path.join("repo")).unwrap();
        Self(path)
    }
    fn root(&self) -> std::path::PathBuf {
        self.0.join("repo")
    }
}
impl Drop for Workspace {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn exact_patch_approval_writes_readonly_target_and_session_reuse_is_not_restored() {
    use codebase_agent::{RepositoryBinding, ToolRegistry};
    let fixture = Workspace::new();
    let file = fixture.root().join("locked.txt");
    std::fs::write(&file, "old\n").unwrap();
    let permissions = codebase_agent::permissions::PermissionSettings {
        readonly: vec![file.clone()],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&fixture.root(), &[])
    .unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let tools = ToolRegistry::new(RepositoryBinding::new(fixture.root()).unwrap())
        .with_permissions(permissions.clone())
        .unwrap()
        .with_file_editing()
        .with_approvals(broker.session("thread", "patch"));
    let args = json!({"patch":"*** Begin Patch\n*** Add File: locked.txt\n+new\n*** End Patch"})
        .to_string();
    let call = || {
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("patch"),
            "apply_patch",
            args.clone(),
        ))
    };
    let model = ScriptedModel::from_responses([
        call(),
        ModelResponse::final_text("first"),
        call(),
        ModelResponse::final_text("second"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 65536).unwrap(),
        SessionIdentity::new("thread", "patch").unwrap(),
    );
    {
        let run = agent.run_turn("replace locked.txt");
        tokio::pin!(run);
        let id = tokio::select! { _=&mut run=>panic!("patch ran before approval"),id=pending(&broker)=>id };
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "old\n");
        broker.respond(id, Decision::ApprovedForSession).unwrap();
        run.await.unwrap();
    }
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "new\n");
    tokio::time::timeout(
        Duration::from_secs(3),
        agent.run_turn("repeat same exact patch"),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(broker.pending().is_empty());
    assert!(
        !permissions.can_write_declared(&file),
        "single-action views must not mutate baseline"
    );
    let reopened = broker.session("thread", "reopened");
    let id = Identity {
        thread_id: "thread".into(),
        session_id: "reopened".into(),
        turn: 1,
        step: 1,
        call_id: 1,
    };
    let action = Action::new(
        "apply_patch",
        serde_json::from_str(&args).unwrap(),
        None,
        true,
    );
    let cancel = TurnCancellation::new();
    let run = reopened.authorize(id, action, true, &cancel);
    tokio::pin!(run);
    let request =
        tokio::select! {_=&mut run=>panic!("cache crossed Session"),id=pending(&broker)=>id};
    cancel.cancel();
    assert!(run.await.is_err());
    assert!(broker.respond(request, Decision::Approved).is_err());
}

#[cfg(windows)]
#[tokio::test]
async fn full_access_command_writes_outside_workspace_without_helper_and_stays_supervised() {
    use codebase_agent::{RepositoryBinding, ToolRegistry};
    let fixture = Workspace::new();
    let outside = fixture.0.join("outside.txt");
    let permissions = codebase_agent::permissions::PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(&fixture.root(), &[])
    .unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
    let runtime = ToolExecutionRuntime::new(2);
    let tools = ToolRegistry::new(RepositoryBinding::new(fixture.root()).unwrap())
        .with_permissions(permissions.clone())
        .unwrap()
        .with_command_execution(
            permissions,
            codebase_agent::restricted_execution::ExecutionAdapter::unrestricted(),
        )
        .unwrap()
        .with_approvals(broker.session("thread", "full"));
    let command = format!(
        "[IO.File]::WriteAllText('{}','outside-write')",
        outside.to_string_lossy().replace('\'', "''")
    );
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("full"),
            "run_command",
            json!({"command":command}).to_string(),
        )),
        ModelResponse::final_text("done"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 65536).unwrap(),
        SessionIdentity::new("thread", "full").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    agent
        .run_turn("write outside with full access")
        .await
        .unwrap();
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "outside-write");
    assert!(broker.pending().is_empty());
    assert!(runtime.shutdown_and_wait(Duration::from_secs(3)).await);
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER on a native Windows host; isolated temporary fixture only"]
async fn native_approved_grant_preserves_denied_read_and_partial_side_effects() {
    use codebase_agent::{HistoryEntry, RepositoryBinding, ToolRegistry};
    let fixture = Workspace::new();
    let write_root = fixture.0.join("approved");
    std::fs::create_dir(&write_root).unwrap();
    let outside = write_root.join("result.txt");
    let secret = fixture.0.join("private.txt");
    std::fs::write(&secret, "fixture-private-content").unwrap();
    let permissions = codebase_agent::permissions::PermissionSettings {
        denied: vec![secret.clone()],
        include_temp: false,
        ..Default::default()
    }
    .resolve(&fixture.root(), &[])
    .unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let tools = ToolRegistry::new(RepositoryBinding::new(fixture.root()).unwrap())
        .with_permissions(permissions.clone())
        .unwrap()
        .with_command_execution(
            permissions,
            codebase_agent::restricted_execution::ExecutionAdapter::from_helper(
                std::env::var_os("MXC_TEST_HELPER")
                    .expect("native test helper")
                    .into(),
            )
            .unwrap(),
        )
        .unwrap()
        .with_approvals(broker.session("thread", "native"));
    let quote = |path: &std::path::Path| path.to_string_lossy().replace('\'', "''");
    let command = format!(
        "[IO.File]::WriteAllText('{}','approved-write'); [IO.File]::ReadAllText('{}')",
        quote(&outside),
        quote(&secret)
    );
    let args = json!({"command":command,"sandbox_permissions":"use_additional","additional_permissions":{"readwrite":[write_root]},"justification":"Write the selected fixture directory; denied content remains forbidden"});
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("grant"),
            "run_command",
            args.to_string(),
        )),
        ModelResponse::final_text("observed"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 65536).unwrap(),
        SessionIdentity::new("thread", "native").unwrap(),
    );
    {
        let run = agent.run_turn("use approved output directory without reading private fixture");
        tokio::pin!(run);
        let id = tokio::select! {_=&mut run=>panic!("grant executed without approval"),id=pending(&broker)=>id};
        assert!(!outside.exists());
        broker.respond(id, Decision::Approved).unwrap();
        run.await.unwrap();
    }
    assert_eq!(std::fs::read_to_string(outside).unwrap(), "approved-write");
    let (_, _, history) = agent.into_parts();
    let output = history
        .entries()
        .iter()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(output.content()).unwrap();
    assert_ne!(result["exit_code"], json!(0));
    assert!(!output.content().contains("fixture-private-content"));
    assert!(output.approval().unwrap().start_admitted);
}
