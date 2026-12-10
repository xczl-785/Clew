//! Real registry authorization and Agent admission; the spy never invokes a shell.
#![cfg(any(windows, target_os = "macos"))]

use clew::approvals::{
    ApprovalBroker, ApprovalError, ApprovalMode, ApprovalRequest, ApprovalReviewer,
    ApprovalSession, ApprovalSource, Authorization, Decision,
};
use clew::permissions::{EffectivePermissions, NetworkPermission, PermissionSettings};
use clew::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, RepositoryBinding,
    SessionIdentity, ToolAuthorizationFuture, ToolCallContext, ToolCallIntent,
    ToolExecutionRuntime, ToolExecutor, ToolJob, ToolRegistry, ToolResult, ToolSpec,
    TurnCancellation,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;
mod support;
use support::ScriptedModel;

#[derive(Default)]
struct Observations {
    arguments: Vec<String>,
    authorized_arguments: Vec<Value>,
    failures: Vec<ApprovalError>,
    resource_baselines: Vec<EffectivePermissions>,
}

/// Delegate all policy/metadata authorization to the product registry. Deliberately
/// replace execution preparation so even a broken policy cannot run the sample.
struct RegistrySpy {
    registry: ToolRegistry,
    observations: Arc<Mutex<Observations>>,
    prepares: Arc<AtomicUsize>,
    starts: Arc<AtomicUsize>,
}

impl ToolExecutor for RegistrySpy {
    fn approval_session(&self) -> Option<&ApprovalSession> {
        self.registry.approval_session()
    }

    fn specifications(&self) -> Vec<ToolSpec> {
        self.registry.specifications()
    }

    fn effective_permissions_snapshot(&self) -> Option<EffectivePermissions> {
        self.registry.effective_permissions_snapshot()
    }

    fn prepare_authorization(
        &mut self,
        name: &str,
        arguments: &str,
        context: &ToolCallContext<'_>,
        cancellation: TurnCancellation,
    ) -> Option<ToolAuthorizationFuture> {
        {
            let mut observed = self.observations.lock().unwrap();
            observed.arguments.push(arguments.to_owned());
            observed.resource_baselines.push(
                self.registry
                    .effective_permissions_snapshot()
                    .expect("registry has a resource baseline"),
            );
        }
        let future = self
            .registry
            .prepare_authorization(name, arguments, context, cancellation)?;
        let observations = self.observations.clone();
        Some(Box::pin(async move {
            let result = future.await;
            let mut observed = observations.lock().unwrap();
            match &result {
                Ok(authorization) => observed
                    .authorized_arguments
                    .push(authorization.action().arguments().clone()),
                Err(error) => observed.failures.push(error.clone()),
            }
            result
        }))
    }

    fn prepare_authorized_in_context(
        &mut self,
        name: &str,
        arguments: &str,
        _: ToolCallContext<'_>,
        authorization: &Authorization,
    ) -> ToolJob {
        assert_eq!(name, "run_command");
        assert_eq!(
            serde_json::from_str::<Value>(arguments).unwrap(),
            *authorization.action().arguments()
        );
        self.prepare(name, arguments)
    }

    fn prepare(&mut self, name: &str, _: &str) -> ToolJob {
        assert_eq!(name, "run_command");
        self.prepares.fetch_add(1, Ordering::SeqCst);
        let starts = self.starts.clone();
        Box::new(move |_| {
            starts.fetch_add(1, Ordering::SeqCst);
            ToolResult::success("spy worker; no command or shell was executed")
        })
    }
}

struct CountingReviewer(Arc<AtomicUsize>);
impl ApprovalReviewer for CountingReviewer {
    fn review<'a>(
        &'a self,
        _: &'a ApprovalRequest,
        _: &'a TurnCancellation,
    ) -> futures::future::BoxFuture<'a, Decision> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Decision::Approved })
    }
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-command-policy-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(path.join("repo")).unwrap();
        std::fs::write(path.join("repo/readonly.txt"), "unchanged").unwrap();
        std::fs::write(path.join("private.txt"), "fixture secret").unwrap();
        Self(path)
    }

    fn root(&self) -> PathBuf {
        self.0.join("repo")
    }

    fn permissions(&self) -> EffectivePermissions {
        PermissionSettings {
            readonly: vec![self.root().join("readonly.txt")],
            denied: vec![self.0.join("private.txt")],
            include_temp: false,
            ..Default::default()
        }
        .resolve(&self.root(), &[])
        .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn agent(
    fixture: &Fixture,
    broker: &ApprovalBroker,
    arguments: &str,
    runtime: ToolExecutionRuntime,
) -> Agent<ScriptedModel, RegistrySpy> {
    let permissions = fixture.permissions();
    // An absolute, nonexistent helper is valid configuration. It is never invoked:
    // the spy intercepts preparation, independently of authorization correctness.
    let adapter = clew::restricted_execution::ExecutionAdapter::from_helper(
        fixture.0.join("must-never-be-started-helper"),
    )
    .unwrap();
    let registry = ToolRegistry::new(RepositoryBinding::new(fixture.root()).unwrap())
        .with_command_execution(permissions, adapter)
        .unwrap()
        .with_approvals(broker.session("thread", "policy"));
    let tools = RegistrySpy {
        registry,
        observations: Arc::new(Mutex::new(Observations::default())),
        prepares: Arc::new(AtomicUsize::new(0)),
        starts: Arc::new(AtomicUsize::new(0)),
    };
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("command"),
            "run_command",
            arguments,
        )),
        ModelResponse::final_text("observed"),
    ]);
    Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 65536).unwrap(),
        SessionIdentity::new("thread", "policy").unwrap(),
    )
    .with_tool_execution_runtime(runtime)
}

#[test]
fn ordinary_workspace_file_removal_is_guided_proactively_in_host_context() {
    let fixture = Fixture::new();
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
    let agent = agent(&fixture, &broker, "{}", ToolExecutionRuntime::new(2));
    let (_, spy, _) = agent.into_parts();
    let context = spy
        .registry
        .with_file_editing()
        .permission_context()
        .unwrap();
    assert!(context.contains("independently authorized removal"));
    assert!(context.contains("apply_patch Delete File"));
    assert!(context.contains("avoid force flags"));
    assert!(context.contains("Do not switch tools to retry a denied action"));
}

#[tokio::test]
async fn full_dangerous_registry_call_is_forbidden_before_worker_admission() {
    let fixture = Fixture::new();
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
    let reviews = Arc::new(AtomicUsize::new(0));
    broker.set_reviewer(Some(Arc::new(CountingReviewer(reviews.clone()))));
    let runtime = ToolExecutionRuntime::new(2);
    let command = if cfg!(windows) {
        "Remove-Item -Recurse -Force '__never_execute_policy_sample__'"
    } else {
        "rm -rf -- '__never_execute_policy_sample__'"
    };
    let args = json!({
        "command": command,
        "sandbox_permissions": "default",
        "justification": "Policy test data, never permission to execute the sample"
    });
    let arguments = args.to_string();
    let mut agent = agent(&fixture, &broker, &arguments, runtime.clone());
    tokio::time::timeout(
        Duration::from_secs(3),
        agent.run_turn("inspect policy rejection"),
    )
    .await
    .expect("Full policy denial must not wait for approval")
    .unwrap();
    let (model, spy, history) = agent.into_parts();
    assert_eq!(spy.prepares.load(Ordering::SeqCst), 0);
    assert_eq!(spy.starts.load(Ordering::SeqCst), 0);
    assert_eq!(runtime.snapshot().running, 0);
    assert_eq!(runtime.snapshot().completed, 0);
    assert_eq!(reviews.load(Ordering::SeqCst), 0);
    assert!(broker.pending().is_empty());
    let observed = spy.observations.lock().unwrap();
    assert_eq!(observed.arguments, vec![arguments]);
    assert_eq!(observed.failures, vec![ApprovalError::Forbidden]);
    assert!(observed.authorized_arguments.is_empty());
    let calls: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallBatch(batch) => Some(batch),
            _ => None,
        })
        .collect();
    assert_eq!(calls.len(), 1);
    assert_eq!(
        serde_json::from_str::<Value>(calls[0].calls()[0].arguments()).unwrap(),
        args
    );
    let outputs: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), 1);
    let result: Value = serde_json::from_str(outputs[0].content()).unwrap();
    assert_eq!(result["error"]["reason"], "Forbidden");
    assert_eq!(result["started"], false);
    assert_eq!(result["error"]["policy_reason"], "forced_file_removal");
    assert_eq!(result["error"]["source"], "policy_deny");
    assert!(
        result["error"]["message"]
            .as_str()
            .unwrap()
            .contains("not started")
    );
    assert!(
        result["error"]["guidance"]
            .as_str()
            .unwrap()
            .contains("Do not retry")
    );
    let model_output = model.received_requests()[1]
        .history()
        .iter()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output.content()),
            _ => None,
        })
        .unwrap();
    assert_eq!(serde_json::from_str::<Value>(model_output).unwrap(), result);
    assert!(!model_output.contains("__never_execute_policy_sample__"));
    assert!(!model_output.contains("Policy test data"));

    let receipt = outputs[0].approval().unwrap();
    assert_eq!(receipt.source, ApprovalSource::PolicyDeny);
    assert_eq!(receipt.failure, Some(ApprovalError::Forbidden));
    assert_eq!(receipt.decision, None);
    assert_eq!(receipt.risk, None);
    assert_eq!(receipt.authorization, None);
    assert!(!receipt.start_admitted);
    assert!(
        receipt
            .rationale
            .as_ref()
            .is_some_and(|reason| !reason.is_empty())
    );
    assert_eq!(
        std::fs::read_to_string(fixture.root().join("readonly.txt")).unwrap(),
        "unchanged"
    );
}

#[tokio::test]
async fn ordinary_registry_call_in_ask_and_auto_skips_approval_and_keeps_restricted_baseline() {
    for mode in [ApprovalMode::Ask, ApprovalMode::Auto] {
        let fixture = Fixture::new();
        let baseline = fixture.permissions();
        let broker = ApprovalBroker::new(mode, 8);
        let reviews = Arc::new(AtomicUsize::new(0));
        broker.set_reviewer(Some(Arc::new(CountingReviewer(reviews.clone()))));
        let runtime = ToolExecutionRuntime::new(2);
        // Deliberately outside the old five literal commands, ordinary on both shells.
        let args = json!({"command":"git status --porcelain=v1", "sandbox_permissions":"default"});
        let arguments = args.to_string();
        let mut agent = agent(&fixture, &broker, &arguments, runtime.clone());
        tokio::time::timeout(
            Duration::from_secs(3),
            agent.run_turn("inspect ordinary command admission"),
        )
        .await
        .expect("ordinary command must not wait for approval")
        .unwrap();
        let (_, spy, history) = agent.into_parts();
        assert_eq!(reviews.load(Ordering::SeqCst), 0, "mode {mode:?}");
        assert!(broker.pending().is_empty());
        assert_eq!(spy.starts.load(Ordering::SeqCst), 1);
        assert_eq!(spy.prepares.load(Ordering::SeqCst), 1);
        assert_eq!(runtime.snapshot().running, 0);
        let observed = spy.observations.lock().unwrap();
        assert_eq!(observed.arguments, vec![arguments]);
        assert_eq!(observed.authorized_arguments, vec![args]);
        assert!(observed.failures.is_empty());
        assert_eq!(observed.resource_baselines.len(), 1);
        let resources = &observed.resource_baselines[0];
        assert!(!resources.is_unrestricted());
        assert_eq!(resources.network(), NetworkPermission::Deny);
        assert_eq!(resources.readwrite(), baseline.readwrite());
        assert_eq!(resources.readonly(), baseline.readonly());
        assert_eq!(resources.denied(), baseline.denied());
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect();
        assert_eq!(outputs.len(), 1);
        let receipt = outputs[0].approval().unwrap();
        assert_eq!(receipt.source, ApprovalSource::PolicyAllow);
        assert!(receipt.start_admitted);
        assert_eq!(receipt.risk, None);
        assert_eq!(receipt.authorization, None);
        assert!(receipt.failure.is_none());
    }
}

#[tokio::test]
async fn ordinary_registry_call_with_network_metadata_still_requires_exact_action_approval() {
    let fixture = Fixture::new();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let runtime = ToolExecutionRuntime::new(2);
    let args = json!({
        "command":"git status --porcelain=v1",
        "sandbox_permissions":"use_additional",
        "additional_permissions":{"network":true},
        "justification":"Allow network only for this exact fixture action"
    });
    let mut agent = agent(&fixture, &broker, &args.to_string(), runtime.clone());
    {
        let run = agent.run_turn("request a network resource exception");
        tokio::pin!(run);
        let request = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                tokio::select! {
                    _ = &mut run => panic!("ordinary command skipped requested resource approval"),
                    _ = tokio::task::yield_now() => {}
                }
                if let Some(request) = broker.pending().first() {
                    break request.clone();
                }
            }
        })
        .await
        .expect("resource approval must become pending");
        assert_eq!(request.action.arguments(), &args);
        assert!(request.action.additional_permissions());
        let scope = request.action.permission_scope().unwrap();
        assert!(scope.network);
        assert!(!scope.unrestricted);
        assert!(scope.readwrite.is_empty());
        assert!(request.action.command_policy_reason().is_none());
        assert_eq!(
            request.action.reason(),
            Some("Allow network only for this exact fixture action")
        );
        assert_eq!(runtime.snapshot().running, 0);
        assert_eq!(runtime.snapshot().completed, 0);
        broker
            .respond(request.request_id, Decision::Approved)
            .unwrap();
        run.await.unwrap();
    }
    let (_, spy, history) = agent.into_parts();
    assert_eq!(spy.starts.load(Ordering::SeqCst), 1);
    assert_eq!(
        spy.observations.lock().unwrap().authorized_arguments,
        vec![args]
    );
    let output = history
        .entries()
        .iter()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .unwrap();
    let receipt = output.approval().unwrap();
    assert_eq!(receipt.source, ApprovalSource::User);
    assert_eq!(receipt.decision, Some(Decision::Approved));
    assert!(receipt.start_admitted);
}

struct DenyingReviewer;

impl ApprovalReviewer for DenyingReviewer {
    fn review<'a>(
        &'a self,
        _: &'a ApprovalRequest,
        _: &'a TurnCancellation,
    ) -> futures::future::BoxFuture<'a, Decision> {
        Box::pin(async { Decision::Denied })
    }

    fn receipt(&self, _: u64) -> Option<clew::approvals::Receipt> {
        Some(
            clew::approvals::Receipt::new(ApprovalMode::Auto, 0, Decision::Denied)
                .with_rationale("PRIVATE_REVIEWER_TEXT_DO_NOT_FORWARD"),
        )
    }
}

#[tokio::test]
async fn denied_command_distinguishes_user_review_and_automatic_review_in_next_sample() {
    for (mode, source) in [
        (ApprovalMode::Ask, "user"),
        (ApprovalMode::Auto, "automatic"),
    ] {
        let fixture = Fixture::new();
        let broker = ApprovalBroker::new(mode, 8);
        broker.set_reviewer(Some(Arc::new(DenyingReviewer)));
        let command = if cfg!(windows) {
            "Remove-Item -LiteralPath fixture -Force"
        } else {
            "rm -f -- fixture"
        };
        let args = json!({"command":command,"justification":"PRIVATE_REQUEST_DO_NOT_FORWARD"});
        let mut agent = agent(
            &fixture,
            &broker,
            &args.to_string(),
            ToolExecutionRuntime::new(2),
        );
        {
            let run = agent.run_turn("inspect denied approval");
            tokio::pin!(run);
            if mode == ApprovalMode::Ask {
                let request_id = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        tokio::select! {
                            _ = &mut run => panic!("expected a human approval"),
                            _ = tokio::task::yield_now() => {}
                        }
                        if let Some(request) = broker.pending().first() {
                            break request.request_id;
                        }
                    }
                })
                .await
                .unwrap();
                broker.respond(request_id, Decision::Denied).unwrap();
            }
            tokio::time::timeout(Duration::from_secs(3), run)
                .await
                .unwrap()
                .unwrap();
        }
        let (model, spy, history) = agent.into_parts();
        assert_eq!(spy.prepares.load(Ordering::SeqCst), 0);
        assert_eq!(spy.starts.load(Ordering::SeqCst), 0);
        let output = model.received_requests()[1]
            .history()
            .iter()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output.content()),
                _ => None,
            })
            .unwrap();
        let result: Value = serde_json::from_str(output).unwrap();
        assert_eq!(result["started"], false);
        assert_eq!(result["error"]["reason"], "Denied");
        assert_eq!(result["error"]["source"], source);
        assert_eq!(result["error"]["policy_reason"], "forced_file_removal");
        assert!(!output.contains("PRIVATE_"));
        let receipt = history
            .entries()
            .iter()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => output.approval(),
                _ => None,
            })
            .unwrap();
        assert!(!receipt.start_admitted);
        if mode == ApprovalMode::Auto {
            assert_eq!(
                receipt.rationale.as_deref(),
                Some("PRIVATE_REVIEWER_TEXT_DO_NOT_FORWARD")
            );
        }
    }
}

#[tokio::test]
async fn dangerous_registry_call_uses_user_in_ask_and_reviewer_in_auto() {
    for mode in [ApprovalMode::Ask, ApprovalMode::Auto] {
        let fixture = Fixture::new();
        let broker = ApprovalBroker::new(mode, 8);
        let reviews = Arc::new(AtomicUsize::new(0));
        broker.set_reviewer(Some(Arc::new(CountingReviewer(reviews.clone()))));
        let runtime = ToolExecutionRuntime::new(2);
        let command = if cfg!(windows) {
            "Remove-Item -Recurse -Force '__never_execute_policy_sample__'"
        } else {
            "rm -rf -- '__never_execute_policy_sample__'"
        };
        let justification = "Test the decision route; the spy must never invoke a shell";
        let args = json!({
            "command": command,
            "sandbox_permissions": "default",
            "justification": justification
        });
        let mut agent = agent(&fixture, &broker, &args.to_string(), runtime.clone());
        {
            let run = agent.run_turn("inspect the dangerous command approval route");
            tokio::pin!(run);
            if mode == ApprovalMode::Ask {
                let request = tokio::time::timeout(Duration::from_secs(3), async {
                    loop {
                        tokio::select! {
                            _ = &mut run => panic!("dangerous Ask command bypassed user approval"),
                            _ = tokio::task::yield_now() => {}
                        }
                        if let Some(request) = broker.pending().first() {
                            break request.clone();
                        }
                    }
                })
                .await
                .expect("dangerous Ask command must become pending");
                assert_eq!(request.mode, ApprovalMode::Ask);
                assert_eq!(request.action.arguments(), &args);
                let reason = request.action.reason().expect("host policy reason");
                assert!(reason.contains("Host command policy:"));
                assert!(request.action.command_policy_reason().is_some());
                let scope = request.action.permission_scope().unwrap();
                assert!(scope.readwrite.is_empty());
                assert!(!scope.network);
                assert!(!scope.unrestricted);
                assert!(reason.contains(justification));
                assert_ne!(reason, justification);
                assert_eq!(runtime.snapshot().running, 0);
                assert_eq!(runtime.snapshot().completed, 0);
                assert_eq!(reviews.load(Ordering::SeqCst), 0);
                broker
                    .respond(request.request_id, Decision::Approved)
                    .unwrap();
            }
            tokio::time::timeout(Duration::from_secs(3), run)
                .await
                .expect("approved spy action must finish")
                .unwrap();
        }
        let (_, spy, history) = agent.into_parts();
        assert_eq!(spy.prepares.load(Ordering::SeqCst), 1);
        assert_eq!(spy.starts.load(Ordering::SeqCst), 1);
        assert_eq!(
            reviews.load(Ordering::SeqCst),
            usize::from(mode == ApprovalMode::Auto)
        );
        assert!(broker.pending().is_empty());
        assert_eq!(
            spy.observations.lock().unwrap().authorized_arguments,
            vec![args]
        );
        let output = history
            .entries()
            .iter()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .unwrap();
        let receipt = output.approval().unwrap();
        assert_eq!(
            receipt.source,
            if mode == ApprovalMode::Ask {
                ApprovalSource::User
            } else {
                ApprovalSource::Automatic
            }
        );
        assert_eq!(receipt.decision, Some(Decision::Approved));
        assert_eq!(receipt.failure, None);
        assert!(receipt.start_admitted);
        assert_eq!(
            std::fs::read_to_string(fixture.root().join("readonly.txt")).unwrap(),
            "unchanged"
        );
    }
}

#[cfg(windows)]
#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER on a native Windows host; isolated temporary fixture only"]
async fn native_ordinary_ask_and_auto_keep_denied_files_and_do_not_retry_partial_writes() {
    for mode in [ApprovalMode::Ask, ApprovalMode::Auto] {
        let fixture = Fixture::new();
        let safe = fixture.root().join("safe.txt");
        let denied = fixture.0.join("private.txt");
        let broker = ApprovalBroker::new(mode, 8);
        // No reviewer is installed: ordinary Auto must not require one.
        let permissions = fixture.permissions();
        let adapter = clew::restricted_execution::ExecutionAdapter::from_helper(
            std::env::var_os("MXC_TEST_HELPER")
                .expect("native test helper")
                .into(),
        )
        .unwrap();
        let tools = ToolRegistry::new(RepositoryBinding::new(fixture.root()).unwrap())
            .with_command_execution(permissions, adapter)
            .unwrap()
            .with_approvals(broker.session("thread", "native-policy"));
        let quote = |path: &std::path::Path| path.to_string_lossy().replace('\'', "''");
        let command = format!(
            "[IO.File]::AppendAllText('{}','once'); [IO.File]::WriteAllText('{}','overwritten')",
            quote(&safe),
            quote(&denied)
        );
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("ordinary-native"),
                "run_command",
                json!({"command":command,"timeout":10}).to_string(),
            )),
            ModelResponse::final_text("observed"),
        ]);
        let runtime = ToolExecutionRuntime::new(2);
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 65536).unwrap(),
            SessionIdentity::new("thread", "native-policy").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        tokio::time::timeout(
            Duration::from_secs(30),
            agent.run_turn("write safe fixture and observe denied access"),
        )
        .await
        .expect("ordinary command must not wait for approval")
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&safe).unwrap(),
            "once",
            "no automatic retry after partial write"
        );
        assert_eq!(std::fs::read_to_string(&denied).unwrap(), "fixture secret");
        assert!(broker.pending().is_empty());
        let (_, _, history) = agent.into_parts();
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect();
        assert_eq!(outputs.len(), 1);
        let result: Value = serde_json::from_str(outputs[0].content()).unwrap();
        assert_ne!(result["exit_code"], json!(0));
        let receipt = outputs[0].approval().unwrap();
        assert_eq!(receipt.source, ApprovalSource::PolicyAllow);
        assert_eq!(receipt.failure, None);
        assert!(receipt.start_admitted);
        assert!(runtime.shutdown_and_wait(Duration::from_secs(3)).await);
    }
}
