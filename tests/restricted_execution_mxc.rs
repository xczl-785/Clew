#![cfg(windows)]
mod support;

use codebase_agent::restricted_execution::{
    Environment, ExecutionOptions, ExecutionRequest, FileSystemPolicy, MxcExecutionAdapter,
    NetworkMode,
};
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ManagedToolJob, ModelResponse, ProviderCallId,
    SessionIdentity, ToolCallContext, ToolCallIntent, ToolConcurrency, ToolExecutionRuntime,
    ToolExecutor, ToolJob,
};
use std::{path::PathBuf, time::Duration};
use support::ScriptedModel;

// This executor exists only in the integration test. The model cannot select
// argv, policy, environment or helper; the host fixes the complete request.
struct FixtureExecutor(Option<ManagedToolJob>);
impl ToolExecutor for FixtureExecutor {
    fn concurrency(&self, _: &str) -> ToolConcurrency {
        ToolConcurrency::Exclusive
    }
    fn prepare_managed(
        &mut self,
        name: &str,
        arguments: &str,
        _: Option<&ToolCallContext<'_>>,
    ) -> Option<ManagedToolJob> {
        assert_eq!(name, "native_fixture");
        assert_eq!(arguments, "{}");
        self.0.take()
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        panic!("managed execution required")
    }
}
fn fixture_path(key: &str) -> PathBuf {
    let path = PathBuf::from(
        std::env::var_os(key)
            .unwrap_or_else(|| panic!("set {key} to the built fixture's absolute path")),
    );
    assert!(path.is_absolute() && path.is_file(), "invalid {key}");
    path
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires explicitly supplied native MXC helper and bounded self-owned fixture; run on a supported Windows host"]
async fn real_mxc_runs_through_agent_worker_and_commits_output() {
    let adapter = if std::env::var("MXC_TEST_USE_INSTALLED").as_deref() == Ok("1") {
        MxcExecutionAdapter::installed().unwrap()
    } else {
        MxcExecutionAdapter::from_helper(fixture_path("MXC_TEST_HELPER")).unwrap()
    };
    let fixture = fixture_path("MXC_TEST_FIXTURE");
    let directory = fixture.parent().unwrap().to_str().unwrap().to_owned();
    let system_root = std::env::var("SystemRoot").unwrap();
    for (mode, expected_exit) in [("echo", 0), ("exit-one", 1), ("hold", -1)] {
        let request = ExecutionRequest {
            argv: vec![
                fixture.to_str().unwrap().to_owned(),
                mode.into(),
                "space argument".into(),
                "中文".into(),
            ],
            cwd: directory.clone(),
            environment: Environment::Explicit(vec![
                format!("SystemRoot={system_root}"),
                "MXC_TEST_SENTINEL=cba-native-worker".into(),
            ]),
            filesystem: FileSystemPolicy {
                readonly: vec![directory.clone(), system_root.clone()],
                ..Default::default()
            },
            network: NetworkMode::Deny,
        };

        let runtime = ToolExecutionRuntime::new(1);
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("native-fixture-call"),
                "native_fixture",
                "{}",
            )),
            ModelResponse::final_text("fixture complete"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            FixtureExecutor(Some(adapter.job(
                request,
                ExecutionOptions {
                    execution_timeout: if mode == "hold" {
                        Duration::from_secs(3)
                    } else {
                        Duration::from_secs(30)
                    },
                    cleanup_grace: Duration::from_secs(3),
                },
            ))),
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("mxc", mode).unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        tokio::time::timeout(
            Duration::from_secs(40),
            agent.run_turn("run host-approved fixture"),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(runtime.snapshot().running, 0);
        assert_eq!(runtime.snapshot().quarantined, 0);
        let (_, _, history) = agent.into_parts();
        assert_eq!(
            history
                .entries()
                .iter()
                .filter(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_)))
                .count(),
            1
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
        let value: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
        assert_eq!(value["resources_reclaimed"], true);
        if mode == "hold" {
            assert_eq!(value["stop_reason"], "timed_out", "{value}");
            assert_eq!(
                value["started_observed"], true,
                "timeout must reach the real business process: {value}"
            );
            assert!(
                value["exit_code"].is_null(),
                "forced cleanup must not invent a root exit: {value}"
            );
        } else {
            assert_eq!(value["fact"], "root_exited", "{value}");
            assert_eq!(value["exit_code"], expected_exit);
            assert_eq!(value["stop_reason"], "completed");
        }
        if mode == "echo" {
            assert!(
                value["stdout"]
                    .as_str()
                    .unwrap()
                    .contains("sentinel=cba-native-worker")
            );
            assert!(value["stdout"].as_str().unwrap().contains("space argument"));
            assert!(value["stdout"].as_str().unwrap().contains("中文"));
        }
    }
}
