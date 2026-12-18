#![cfg(target_os = "macos")]

use clew::permissions::PermissionSettings;
use clew::restricted_execution::ExecutionAdapter;
use clew::{
    Agent, AgentLimits, HistoryEntry, Model, ModelError, ModelRequest, ModelResponse,
    ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent, ToolConcurrency,
    ToolExecutionRuntime, ToolExecutor, ToolRegistry,
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "cba-mac-command-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(path.canonicalize().unwrap())
    }
    fn registry(&self) -> ToolRegistry {
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&self.0, &[])
        .unwrap();
        ToolRegistry::new(RepositoryBinding::new(&self.0).unwrap())
            .with_command_execution(permissions, ExecutionAdapter::installed().unwrap())
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn command_tools_require_host_injection_and_keep_managed_exclusivity() {
    let fixture = Fixture::new();
    let readonly = ToolRegistry::new(RepositoryBinding::new(&fixture.0).unwrap());
    assert!(
        !readonly
            .specifications()
            .iter()
            .any(|spec| spec.name() == "run_command")
    );
    let mut tools = fixture.registry().with_file_editing();
    let specs = tools.specifications();
    let run = specs
        .iter()
        .find(|spec| spec.name() == "run_command")
        .unwrap();
    assert_eq!(run.concurrency(), ToolConcurrency::Exclusive);
    assert!(run.description().contains("/bin/sh command on macOS"));
    assert!(run.description().contains("sandbox mode"));
    assert!(
        run.description()
            .contains("No automatic retry or implicit unsandboxed fallback")
    );
    assert!(!run.description().contains("PowerShell"));
    assert!(specs.iter().any(|spec| spec.name() == "poll_command"));
    assert!(specs.iter().any(|spec| spec.name() == "stop_command"));
    let context = tools.permission_context().unwrap();
    assert!(context.contains("apply_patch supports"));
    assert!(context.contains("Seatbelt and approval behavior"));
    assert!(context.contains("not a sandbox-error fallback"));
    assert!(context.contains("process group"));
    assert!(
        tools
            .execute("run_command", r#"{"command":"exit 0"}"#)
            .content()
            .contains("ManagedExecutionRequired")
    );
}

struct Commands {
    script: String,
    stop: bool,
    steps: usize,
}
impl Model for Commands {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.steps += 1;
        assert!(self.steps < 100, "bounded command observation");
        let last = request
            .history()
            .iter()
            .rev()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => {
                    serde_json::from_str::<Value>(output.content()).ok()
                }
                _ => None,
            });
        let (name, arguments) = match last {
            None => (
                "run_command",
                json!({"command":self.script,"timeout":5,"yield_time_ms":10}),
            ),
            Some(value) if value["state"] == "exited" || value.get("error").is_some() => {
                return Ok(ModelResponse::final_text("observed"));
            }
            Some(value) => (
                if self.stop {
                    "stop_command"
                } else {
                    "poll_command"
                },
                json!({"process_id":value["process_id"],"yield_time_ms":100}),
            ),
        };
        Ok(ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new(format!("mac-command-{}", self.steps)),
            name,
            arguments.to_string(),
        )))
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn native_command_continuation_stop_and_scoped_reclamation() {
    for (script, stop) in [
        (
            "printf 'first 中文\\n'; /bin/sleep 0.2; printf 'last\\n'",
            false,
        ),
        ("printf 'started\\n'; /bin/sleep 30", true),
    ] {
        let fixture = Fixture::new();
        let runtime = ToolExecutionRuntime::new(2);
        let mut agent = Agent::with_tool_executor(
            Commands {
                script: script.into(),
                stop,
                steps: 0,
            },
            fixture.registry(),
            AgentLimits::new(2, 1024 * 1024).unwrap(),
            SessionIdentity::new("mac-native", "session").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        tokio::time::timeout(Duration::from_secs(12), agent.run_turn("execute fixture"))
            .await
            .unwrap()
            .unwrap();
        let (_, _registry, history) = agent.into_parts();
        let outputs: Vec<Value> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => {
                    serde_json::from_str(output.content()).ok()
                }
                _ => None,
            })
            .collect();
        assert!(
            outputs.iter().any(|value| value["state"] == "running"),
            "{outputs:?}"
        );
        let last = outputs.last().unwrap();
        assert_eq!(last["state"], "exited", "{last}");
        assert_eq!(last["reclamation_scope"], "process_group", "{last}");
        assert_eq!(last["resources_reclaimed"], true, "{last}");
        if stop {
            assert_eq!(last["stop_reason"], "cancelled");
        } else {
            assert_eq!(last["exit_code"], 0);
            let output: String = outputs
                .iter()
                .filter_map(|v| v["stdout"].as_str())
                .collect();
            assert!(output.contains("first 中文"), "{output}");
            assert!(output.contains("last"), "{output}");
        }
        tokio::time::timeout(Duration::from_secs(2), async {
            while runtime.snapshot().running != 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(runtime.snapshot().quarantined, 0);
    }
}

#[path = "fixtures/mcp/http.rs"]
#[allow(dead_code)] // Other targets use the fixture MCP helpers.
mod loopback;

#[tokio::test]
async fn default_shell_network_stays_denied_in_ask_and_auto_but_full_access_connects() {
    use clew::approvals::{ApprovalBroker, ApprovalMode};
    for mode in [
        ApprovalMode::Ask,
        ApprovalMode::Auto,
        ApprovalMode::FullAccess,
    ] {
        let fixture = Fixture::new();
        let server = loopback::Server::listen(|request| {
            assert_eq!(request.path, "/shell-network");
            loopback::Reply::status("200 OK", "loopback-command-ok")
        })
        .await;
        let broker = ApprovalBroker::new(mode, 8);
        let mut agent = Agent::with_tool_executor(
            Commands {
                script: format!(
                    "/usr/bin/curl -q --noproxy '*' --max-time 2 --fail --silent --show-error {}",
                    server.url("/shell-network"),
                ),
                stop: false,
                steps: 0,
            },
            fixture
                .registry()
                .with_approvals(broker.session("shell-network", "session")),
            AgentLimits::new(2, 1024 * 1024).unwrap(),
            SessionIdentity::new("shell-network", "session").unwrap(),
        )
        .with_tool_execution_runtime(ToolExecutionRuntime::new(2));
        tokio::time::timeout(Duration::from_secs(8), agent.run_turn("Read local fixture"))
            .await
            .unwrap()
            .unwrap();
        let (_, _, history) = agent.into_parts();
        let last = history
            .entries()
            .iter()
            .rev()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(out) => {
                    serde_json::from_str::<Value>(out.content()).ok()
                }
                _ => None,
            })
            .expect("terminal run_command outcome");
        assert_eq!(last["state"], "exited", "{mode:?}: {last}");
        assert_eq!(last["resources_reclaimed"], true);
        if mode == ApprovalMode::FullAccess {
            assert_eq!(last["exit_code"], 0, "{mode:?}: {last}");
            assert_eq!(server.requests().len(), 1);
        } else {
            assert!(
                last["exit_code"].as_i64().is_some_and(|code| code != 0),
                "{mode:?}: {last}"
            );
            assert!(server.requests().is_empty(), "{mode:?}");
        }
        assert!(broker.pending().is_empty());
    }
}
