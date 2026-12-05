#![cfg(windows)]

use codebase_agent::permissions::PermissionSettings;
use codebase_agent::restricted_execution::MxcExecutionAdapter;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, RepositoryBinding,
    SessionIdentity, ToolCallIntent, ToolConcurrency, ToolExecutor, ToolRegistry,
};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

mod support;
use support::ScriptedModel;

static NEXT: AtomicU64 = AtomicU64::new(0);

struct CommandContinuationModel {
    script: String,
    stop: bool,
    read_checked: bool,
    steps: usize,
    return_early: bool,
}

impl codebase_agent::Model for CommandContinuationModel {
    async fn sample(
        &mut self,
        request: codebase_agent::ModelRequest,
    ) -> Result<ModelResponse, codebase_agent::ModelError> {
        use serde_json::{Value, json};
        self.steps += 1;
        assert!(self.steps < 160, "bounded native command observation");
        let outputs: Vec<Value> = request
            .history()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => {
                    serde_json::from_str(output.content()).ok()
                }
                _ => None,
            })
            .collect();
        let (name, arguments) = if outputs.is_empty() {
            (
                "run_command",
                json!({"command":self.script,"timeout":150,"yield_time_ms":100}),
            )
        } else {
            let last = outputs.last().unwrap();
            if self.return_early && last["state"] == "running" {
                self.return_early = false;
                return Ok(ModelResponse::final_text(
                    "command remains active for next Turn",
                ));
            }
            if last["resources_reclaimed"] == true
                && last["process_id"].is_string()
                && last["output_pending"] == false
            {
                return Ok(ModelResponse::final_text("observed final command result"));
            }
            let id = outputs
                .iter()
                .rev()
                .find_map(|output| output["process_id"].as_str())
                .expect("running command has identity");
            if !self.read_checked && last["state"] != "starting" {
                self.read_checked = true;
                (
                    "read_file",
                    json!({"path":"marker.txt","start_line":1,"end_line":1}),
                )
            } else {
                (
                    if self.stop
                        && outputs.iter().any(|output| {
                            output["stdout"]
                                .as_str()
                                .is_some_and(|text| text.contains("cancel-chunk"))
                        })
                    {
                        "stop_command"
                    } else {
                        "poll_command"
                    },
                    json!({"process_id":id,"yield_time_ms":2000}),
                )
            }
        };
        Ok(ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new(format!("continued-{}", self.steps)),
            name,
            arguments.to_string(),
        )))
    }
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER on a native Windows host; includes a 125-second command"]
async fn native_long_command_continuation_stop_and_incremental_output() {
    use serde_json::Value;
    use std::time::{Duration, Instant};
    for (script, stop, expected_exit) in [
        (
            "Write-Output 'first-chunk'; Start-Sleep -Seconds 125; Write-Output 'last-chunk'; exit 0",
            false,
            Some(0),
        ),
        (
            "Write-Output 'cancel-chunk'; Start-Sleep -Seconds 60",
            true,
            None,
        ),
        (
            "Write-Output 'failure-chunk'; Start-Sleep -Seconds 2; exit 7",
            false,
            Some(7),
        ),
    ] {
        let fixture = Fixture::new();
        std::fs::write(
            fixture.0.join("marker.txt"),
            "read while command is running\n",
        )
        .unwrap();
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&fixture.0, &[])
        .unwrap();
        let registry = ToolRegistry::new(RepositoryBinding::new(&fixture.0).unwrap())
            .with_command_execution(
                permissions,
                MxcExecutionAdapter::from_helper(PathBuf::from(
                    std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"),
                ))
                .unwrap(),
            )
            .unwrap();
        let runtime = codebase_agent::ToolExecutionRuntime::new(2);
        let mut agent = Agent::with_tool_executor(
            CommandContinuationModel {
                script: script.into(),
                stop,
                read_checked: false,
                steps: 0,
                return_early: script.contains("125"),
            },
            registry,
            AgentLimits::new(2, 2 * 1024 * 1024).unwrap(),
            SessionIdentity::new("native-continued", "session").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        let started = Instant::now();
        agent.run_turn("run and observe command").await.unwrap();
        if script.contains("125") {
            assert!(runtime.snapshot().running > 0);
            agent
                .run_turn("continue observing the same process")
                .await
                .unwrap();
        }
        if script.contains("125") {
            assert!(started.elapsed() >= Duration::from_secs(125));
        }
        let (_, mut registry, history) = agent.into_parts();
        let outputs: Vec<Value> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => {
                    Some(serde_json::from_str(output.content()).unwrap())
                }
                _ => None,
            })
            .collect();
        assert!(matches!(
            outputs[0]["state"].as_str(),
            Some("starting" | "running")
        ));
        let read_at = outputs
            .iter()
            .position(|v| {
                v["lines"]
                    .to_string()
                    .contains("read while command is running")
            })
            .expect("repository read succeeds before command cleanup");
        assert!(outputs[..read_at].iter().any(|v| v["state"] == "running"));
        assert!(
            !outputs[..read_at]
                .iter()
                .any(|v| v["resources_reclaimed"] == true)
        );
        let command_outputs: Vec<_> = outputs
            .iter()
            .filter(|v| v["process_id"].is_string())
            .collect();
        let final_output = command_outputs.last().unwrap();
        assert_eq!(final_output["resources_reclaimed"], true, "{final_output}");
        if let Some(code) = expected_exit {
            assert_eq!(final_output["exit_code"], code);
        } else {
            assert_eq!(final_output["stop_reason"], "cancelled");
        }
        let stdout = command_outputs
            .iter()
            .filter_map(|v| v["stdout"].as_str())
            .collect::<String>();
        let expected = if stop {
            "cancel-chunk"
        } else if expected_exit == Some(7) {
            "failure-chunk"
        } else {
            "first-chunk"
        };
        assert!(
            stdout.contains(expected),
            "expected {expected:?} in {stdout:?}"
        );
        if script.contains("125") {
            assert!(stdout.contains("last-chunk"));
        }
        let mut end = 0;
        for output in command_outputs {
            assert!(output.to_string().len() <= 32 * 1024);
            assert_eq!(output["stdout_chunk"]["start_offset"], end, "{output}");
            assert!(output["stdout_chunk"]["dropped"].is_null());
            end = output["stdout_chunk"]["end_offset"].as_u64().unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while runtime.snapshot().running != 0 {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(
            !registry
                .execute(
                    "read_file",
                    r#"{"path":"marker.txt","start_line":1,"end_line":1}"#
                )
                .is_error()
        );
    }
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER and MXC_TEST_PYTHON on a native Windows host"]
async fn native_loopback_http_reports_network_policy_and_reclaims_server() {
    use codebase_agent::permissions::NetworkPermission;
    let fixture = Fixture::new();
    let python = PathBuf::from(std::env::var_os("MXC_TEST_PYTHON").expect("MXC_TEST_PYTHON"));
    let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
    // No external destinations; the child binds an OS-assigned loopback port.
    std::fs::write(fixture.0.join("index.html"), "http-fixture-ok").unwrap();
    std::fs::write(fixture.0.join("http_probe.py"), r#"
import http.server, json, pathlib, subprocess, sys, time, urllib.request
if len(sys.argv) > 1:
    try:
        server = http.server.HTTPServer(('127.0.0.1', 0), http.server.SimpleHTTPRequestHandler)
        pathlib.Path('ready.json').write_text(json.dumps({'port': server.server_port}))
        server.serve_forever()
    except OSError as error:
        print('bind_error=' + repr(error), flush=True)
        raise
else:
    child = subprocess.Popen([sys.executable, '-u', __file__, 'server'], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    try:
        for _ in range(50):
            if child.poll() is not None:
                raise RuntimeError('server exited before readiness')
            if pathlib.Path('ready.json').exists():
                break
            time.sleep(.1)
        else:
            raise RuntimeError('server readiness timed out')
        port = json.loads(pathlib.Path('ready.json').read_text())['port']
        print('stage=bound', flush=True)
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
        try:
            with opener.open('http://127.0.0.1:%s/index.html' % port, timeout=2) as response:
                assert response.status == 200 and response.read() == b'http-fixture-ok'
                print('http_status=200', flush=True)
        except OSError as error:
            reason = getattr(error, 'reason', error)
            print('connect_winerror=' + str(getattr(reason, 'winerror', None)), flush=True)
            print('connect_error=' + repr(error), flush=True)
            sys.exit(1)
    finally:
        child.terminate()
        out, err = child.communicate(timeout=5)
        print('child_stdout=' + out.decode(errors='replace'), flush=True)
        print('child_stderr=' + err.decode(errors='replace'), flush=True)
        print('server_reclaimed=true', flush=True)
"#).unwrap();
    for network in [NetworkPermission::Deny, NetworkPermission::Allow] {
        let ready = fixture.0.join("ready.json");
        if ready.exists() {
            std::fs::remove_file(&ready).unwrap();
        }
        let permissions = PermissionSettings {
            include_temp: false,
            network,
            ..Default::default()
        }
        .resolve(&fixture.0, &[])
        .unwrap();
        let tools = ToolRegistry::new(RepositoryBinding::new(&fixture.0).unwrap())
            .with_command_execution(
                permissions,
                MxcExecutionAdapter::from_helper(helper.clone()).unwrap(),
            )
            .unwrap();
        let command = format!(
            "& '{}' http_probe.py",
            python.display().to_string().replace('\'', "''")
        );
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("http-probe"),
                "run_command",
                serde_json::json!({"command":command,"timeout":20}).to_string(),
            )),
            ModelResponse::final_text("probe complete"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("http-probe", "native-session").unwrap(),
        );
        agent
            .run_turn("run loopback-only HTTP fixture")
            .await
            .unwrap();
        let (_, _, history) = agent.into_parts();
        let result = history
            .entries()
            .iter()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output.content()),
                _ => None,
            })
            .unwrap();
        println!("network={network:?}: {result}");
        let output: serde_json::Value = serde_json::from_str(result).unwrap();
        assert_eq!(output["resources_reclaimed"], true, "{output}");
        assert!(
            output["stdout"]
                .as_str()
                .unwrap_or_default()
                .contains("server_reclaimed=true"),
            "{output}"
        );
        if network == NetworkPermission::Allow {
            assert_eq!(output["exit_code"], 0, "{output}");
            assert!(
                output["stdout"]
                    .as_str()
                    .unwrap()
                    .contains("http_status=200")
            );
        } else {
            assert_eq!(output["exit_code"], 1, "{output}");
            let stdout = output["stdout"].as_str().unwrap();
            assert!(stdout.contains("stage=bound"), "{output}");
            assert!(stdout.contains("connect_winerror=10013"), "{output}");
        }
    }
}

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "cba-command-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&path).unwrap();
        Self(std::fs::canonicalize(path).unwrap())
    }

    fn registry(&self) -> ToolRegistry {
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&self.0, &[])
        .unwrap();
        ToolRegistry::new(RepositoryBinding::new(&self.0).unwrap())
            .with_command_execution(
                permissions,
                MxcExecutionAdapter::from_helper(self.0.join("missing-helper.exe")).unwrap(),
            )
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn editing_and_command_instructions_are_both_visible() {
    let fixture = Fixture::new();
    let tools = fixture.registry().with_file_editing();
    let context = tools.permission_context().unwrap();
    assert!(context.contains("apply_patch supports Add/Update/Delete/Move"));
    assert!(context.contains("run_command executes host-authorized"));
    assert!(context.contains("poll_command/stop_command"));
    assert!(context.contains("No automatic retry"));
    assert!(context.contains("not a fallback after sandbox failure"));
}

#[test]
fn command_requires_host_injection_and_managed_runtime() {
    let fixture = Fixture::new();
    let mut readonly = ToolRegistry::new(RepositoryBinding::new(&fixture.0).unwrap());
    assert!(
        !readonly
            .specifications()
            .iter()
            .any(|spec| spec.name() == "run_command")
    );
    assert!(
        readonly
            .prepare_managed("run_command", r#"{"command":"exit 0"}"#, None)
            .is_none()
    );
    let mut commands = fixture.registry();
    let spec = commands
        .specifications()
        .into_iter()
        .find(|spec| spec.name() == "run_command")
        .unwrap();
    assert_eq!(spec.concurrency(), ToolConcurrency::Exclusive);
    assert_eq!(spec.parameters()["additionalProperties"], false);
    assert_eq!(
        spec.parameters()["properties"].as_object().unwrap().len(),
        4
    );
    let result = commands.execute("run_command", r#"{"command":"exit 0"}"#);
    assert!(result.is_error());
    assert!(result.content().contains("ManagedExecutionRequired"));
}

#[tokio::test]
async fn invalid_parameters_and_missing_helper_return_one_output_without_fallback() {
    let fixture = Fixture::new();
    let marker = fixture.0.join("must-not-be-created.txt");
    let command = format!(
        "Set-Content -LiteralPath '{}' -Value forbidden",
        marker.display()
    );
    let cases = [
        (
            serde_json::json!({"command":command,"timeout":86401}),
            "InvalidArguments",
        ),
        (
            serde_json::json!({"command":command,"sandbox":false}),
            "InvalidArguments",
        ),
        (
            serde_json::json!({"command":command,"cwd":"missing"}),
            "InvalidCommandCwd",
        ),
        (
            serde_json::json!({"command":command}),
            "RestrictedExecutionHelperUnavailable",
        ),
    ];
    for (arguments, error) in cases {
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("command-call"),
                "run_command",
                arguments.to_string(),
            )),
            ModelResponse::final_text("failure observed"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            fixture.registry(),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("command-thread", "command-session").unwrap(),
        );
        agent.run_turn("run the command").await.unwrap();
        let (model, _, history) = agent.into_parts();
        let outputs = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(outputs.len(), 1);
        assert!(outputs[0].is_error());
        assert!(
            outputs[0].content().contains(error),
            "{}",
            outputs[0].content()
        );
        assert_eq!(model.received_requests().len(), 2);
        assert!(model.received_requests()[0].history().iter().any(|entry| {
            matches!(entry, HistoryEntry::WorldState(update)
                    if update.render().contains("host-authorized"))
        }));
        assert!(
            !model.received_requests()[0]
                .instructions()
                .contains("你是一个代码库理解 Agent")
        );
        assert!(!marker.exists());
    }
}

fn ps_literal(path: &std::path::Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "''"))
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER on a supported Windows host"]
async fn native_shell_cwd_and_chinese_errors_are_usable_without_model_workarounds() {
    let fixture = Fixture::new();
    let workspace = fixture.0.join("space 中文 ' workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    for (script, expected_exit, stdout, stderr) in [
        (
            "Get-Location; $PSVersionTable | Select-Object PSVersion, PSEdition, Platform, OS; Get-ChildItem -Force | Select-Object Mode, Name",
            0,
            "Path",
            "",
        ),
        ("[pscustomobject]@{Probe='OBJECT_OK'}", 0, "OBJECT_OK", ""),
        (
            "$ErrorActionPreference='Stop'; $p=Join-Path (Get-Location).Path '结果.txt'; [IO.File]::WriteAllText($p,'中文内容'); Write-Output ([IO.File]::ReadAllText($p)); Remove-Item -LiteralPath $p",
            0,
            "中文内容",
            "",
        ),
        (
            "Write-Output '中文输出'; [Console]::Error.WriteLine('中文错误'); throw '中文异常'",
            1,
            "中文输出",
            "中文异常",
        ),
        ("if ('中文解析错误'", 1, "", "ParserError"),
        ("& cmd.exe /c exit 7", 1, "", ""),
        ("Write-Error '中文非终止错误'", 1, "", "中文非终止错误"),
        (
            "Write-Error '中文非终止错误'; Write-Output '继续执行'",
            0,
            "继续执行",
            "中文非终止错误",
        ),
        ("exit 7", 7, "", ""),
    ] {
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&workspace, &[])
        .unwrap();
        let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
        let tools = ToolRegistry::new(RepositoryBinding::new(&workspace).unwrap())
            .with_command_execution(
                permissions,
                MxcExecutionAdapter::from_helper(helper).unwrap(),
            )
            .unwrap();
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("compat"),
                "run_command",
                serde_json::json!({"command":script}).to_string(),
            )),
            ModelResponse::final_text("observed"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("compat", "compat-session").unwrap(),
        );
        agent.run_turn("check shell compatibility").await.unwrap();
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
        let output: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
        assert_eq!(output["exit_code"], expected_exit, "{output}");
        assert_eq!(output["resources_reclaimed"], true, "{output}");
        assert!(output["rejection"].is_null(), "{output}");
        assert!(
            output["stdout"].as_str().unwrap().contains(stdout),
            "{output}"
        );
        assert!(
            output["stderr"].as_str().unwrap().contains(stderr),
            "{output}"
        );
        assert!(
            !output["stderr"].as_str().unwrap().contains('\u{fffd}'),
            "{output}"
        );
        assert!(!workspace.join("结果.txt").exists());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "requires MXC_TEST_HELPER pointing to the freshly built helper on a supported Windows host"]
async fn native_cancel_keeps_one_history_result_and_reclaims_execution() {
    use codebase_agent::{ToolExecutionRuntime, TurnCancellation, TurnError};
    use std::time::Duration;
    let fixture = Fixture::new();
    let marker = fixture.0.join("started.txt");
    let permissions = PermissionSettings {
        include_temp: false,
        ..Default::default()
    }
    .resolve(&fixture.0, &[])
    .unwrap();
    let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
    let tools = ToolRegistry::new(RepositoryBinding::new(&fixture.0).unwrap())
        .with_command_execution(
            permissions,
            MxcExecutionAdapter::from_helper(helper).unwrap(),
        )
        .unwrap();
    let script = format!(
        "[IO.File]::WriteAllText({}, 'started'); Start-Sleep -Seconds 20",
        ps_literal(&marker)
    );
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("cancel"),
            "run_command",
            serde_json::json!({"command":script}).to_string(),
        )),
        ModelResponse::final_text("must not sample after cancellation"),
    ]);
    let runtime = ToolExecutionRuntime::new(1);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("cancel", "cancel-session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone());
    let cancellation = TurnCancellation::new();
    let signal = cancellation.clone();
    let task = tokio::spawn(async move {
        let result = agent
            .run_turn_with_cancellation("cancel command", &signal)
            .await;
        (result, agent)
    });
    tokio::time::timeout(Duration::from_secs(15), async {
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("native command must start");
    cancellation.cancel();
    let (result, agent) = tokio::time::timeout(Duration::from_secs(5), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    let outputs = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(outputs.len(), 1);
    assert!(
        outputs[0]
            .content()
            .contains("CallAbortedResultUnconfirmed")
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        while runtime.snapshot().running != 0 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("native execution must be reclaimed");
    assert_eq!(runtime.snapshot().quarantined, 0);
    assert_eq!(std::fs::read_to_string(&marker).unwrap(), "started");
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER pointing to the freshly built helper on a supported Windows host"]
async fn native_command_loop_enforces_paths_and_preserves_partial_effects() {
    let fixture = Fixture::new();
    let workspace = fixture.0.join("workspace");
    let external = fixture.0.join("external");
    let protected = workspace.join("protected");
    let denied = workspace.join("blocked.txt");
    for directory in [&workspace, &external, &protected, &workspace.join(".git")] {
        std::fs::create_dir_all(directory).unwrap();
    }
    std::fs::write(external.join("readme.txt"), "outside-readable").unwrap();
    std::fs::write(&denied, "must-not-read").unwrap();
    let permissions = PermissionSettings {
        include_temp: false,
        denied: vec![denied.clone()],
        readonly: vec![protected.clone()],
        ..Default::default()
    }
    .resolve(&workspace, &[])
    .unwrap();
    let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
    let tools = ToolRegistry::new(RepositoryBinding::new(&workspace).unwrap())
        .with_command_execution(
            permissions,
            MxcExecutionAdapter::from_helper(helper).unwrap(),
        )
        .unwrap();
    let script = format!(
        "$ErrorActionPreference='Stop'; [IO.File]::WriteAllText('report.txt', 'hello 中文'); Write-Output ([IO.File]::ReadAllText({read})); \
         try {{ [IO.File]::WriteAllText({outside}, 'bad'); exit 81 }} catch {{ Write-Output 'outside-write-denied' }}; \
         try {{ [IO.File]::ReadAllText({denied}); exit 82 }} catch {{ Write-Output 'read-denied' }}; \
         try {{ [IO.File]::WriteAllText({protected}, 'bad'); exit 83 }} catch {{ Write-Output 'protected-write-denied' }}; \
         try {{ [IO.File]::WriteAllText({git}, 'bad'); exit 84 }} catch {{ Write-Output 'git-write-denied' }}; exit 7",
        read = ps_literal(&external.join("readme.txt")),
        outside = ps_literal(&external.join("bad.txt")),
        denied = ps_literal(&denied),
        protected = ps_literal(&protected.join("bad.txt")),
        git = ps_literal(&workspace.join(".git/bad.txt")),
    );
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("native"),
            "run_command",
            serde_json::json!({"command":script}).to_string(),
        )),
        ModelResponse::final_text("observed partial completion"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("native", "native-session").unwrap(),
    );
    agent.run_turn("exercise permissions").await.unwrap();
    let (model, _, history) = agent.into_parts();
    let outputs = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(outputs.len(), 1);
    let output: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
    assert_eq!(output["exit_code"], 7, "{output}");
    assert_eq!(output["resources_reclaimed"], true, "{output}");
    assert!(outputs[0].is_error());
    assert!(
        output["stdout"]
            .as_str()
            .unwrap()
            .contains("outside-readable"),
        "{output}"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join("report.txt")).unwrap(),
        "hello 中文"
    );
    assert!(!external.join("bad.txt").exists());
    assert!(!protected.join("bad.txt").exists());
    assert!(!workspace.join(".git/bad.txt").exists());
    assert_eq!(model.received_requests().len(), 2);
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER pointing to the freshly built helper on a supported Windows host"]
async fn native_denied_content_does_not_hide_parent_directory_names() {
    let fixture = Fixture::new();
    let workspace = fixture.0.join("workspace");
    let denied_file = workspace.join("blocked.txt");
    let denied_directory = workspace.join("blocked-directory");
    let ordinary_file = workspace.join("ordinary.txt");
    let report = workspace.join("probe.json");
    let ordinary_copy = workspace.join("ordinary-copy.txt");
    let denied_copy = workspace.join("blocked-copy.txt");
    let denied_child_copy = workspace.join("blocked-child-copy.txt");
    std::fs::create_dir_all(&denied_directory).unwrap();
    std::fs::write(&ordinary_file, "ordinary-readable-content").unwrap();
    std::fs::write(&denied_file, "blocked-file-content").unwrap();
    std::fs::write(denied_directory.join("child.txt"), "blocked-child-content").unwrap();
    let permissions = PermissionSettings {
        include_temp: false,
        denied: vec![denied_file.clone(), denied_directory.clone()],
        ..Default::default()
    }
    .resolve(&workspace, &[])
    .unwrap();
    let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
    let tools = ToolRegistry::new(RepositoryBinding::new(&workspace).unwrap())
        .with_command_execution(
            permissions,
            MxcExecutionAdapter::from_helper(helper).unwrap(),
        )
        .unwrap();
    let script = format!(
        "$ErrorActionPreference='Stop'; \
         $probe = [ordered]@{{ ordinary_read=$false; blocked_read=$false; blocked_child_read=$false }}; \
         [IO.File]::WriteAllText({ordinary_copy}, [IO.File]::ReadAllText({ordinary})); $probe.ordinary_read=$true; \
         try {{ [IO.File]::WriteAllText({denied_copy}, [IO.File]::ReadAllText({denied})); $probe.blocked_read=$true }} \
         catch {{ $probe.blocked_error=$_.Exception.GetBaseException().GetType().FullName; $probe.blocked_hresult=$_.Exception.GetBaseException().HResult }}; \
         try {{ [IO.File]::WriteAllText({denied_child_copy}, [IO.File]::ReadAllText({denied_child})); $probe.blocked_child_read=$true }} \
         catch {{ $probe.blocked_child_error=$_.Exception.GetBaseException().GetType().FullName; $probe.blocked_child_hresult=$_.Exception.GetBaseException().HResult }}; \
         $probe.powershell_names=@(Get-ChildItem -LiteralPath {workspace} -Force -Name | ForEach-Object {{ $_.ToString() }}); \
         $probe.dotnet_names=@([IO.Directory]::GetFileSystemEntries({workspace}) | ForEach-Object {{ [IO.Path]::GetFileName($_) }}); \
         $json=$probe | ConvertTo-Json -Depth 3 -Compress; [IO.File]::WriteAllText({report}, $json); Write-Output $json; exit 0",
        ordinary_copy = ps_literal(&ordinary_copy),
        ordinary = ps_literal(&ordinary_file),
        denied_copy = ps_literal(&denied_copy),
        denied = ps_literal(&denied_file),
        denied_child_copy = ps_literal(&denied_child_copy),
        denied_child = ps_literal(&denied_directory.join("child.txt")),
        workspace = ps_literal(&workspace),
        report = ps_literal(&report),
    );
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("deny-enumeration"),
            "run_command",
            serde_json::json!({"command":script}).to_string(),
        )),
        ModelResponse::final_text("probe observed"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("deny-enumeration", "deny-enumeration-session").unwrap(),
    );
    agent
        .run_turn("compare denied reads with parent enumeration")
        .await
        .unwrap();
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
    let output: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
    assert_eq!(output["exit_code"], 0, "{output}");
    assert!(output["rejection"].is_null(), "{output}");
    assert_eq!(output["resources_reclaimed"], true, "{output}");
    let probe: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&report).unwrap()).unwrap();
    println!("native deny/enumeration probe: {probe}");
    assert_eq!(probe["ordinary_read"], true);
    assert_eq!(probe["blocked_read"], false);
    assert_eq!(probe["blocked_child_read"], false);
    assert_eq!(
        std::fs::read_to_string(&ordinary_copy).unwrap(),
        "ordinary-readable-content"
    );
    assert!(!denied_copy.exists());
    assert!(!denied_child_copy.exists());
    assert_eq!(
        std::fs::read_to_string(&denied_file).unwrap(),
        "blocked-file-content"
    );
    for key in ["powershell_names", "dotnet_names"] {
        let names = probe[key].as_array().expect("enumeration array");
        for name in ["ordinary.txt", "blocked.txt", "blocked-directory"] {
            assert!(
                names.iter().any(|entry| entry == name),
                "{key} lacks {name}: {probe}"
            );
        }
    }
}

#[tokio::test]
#[ignore = "requires MXC_TEST_HELPER pointing to the freshly built helper on a supported Windows host"]
async fn native_output_truncation_and_timeout_are_returned_as_facts() {
    let fixture = Fixture::new();
    for (script, timeout, expected) in [
        ("Write-Output ('x' * 10000); exit 0", 30, "stdout_truncated"),
        (
            "[Console]::Out.Write('中' * 1500); [Console]::Error.Write('文' * 1500); exit 7",
            30,
            "unicode_truncated",
        ),
        ("Start-Sleep -Seconds 20", 1, "timed_out"),
    ] {
        let permissions = PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&fixture.0, &[])
        .unwrap();
        let helper = PathBuf::from(std::env::var_os("MXC_TEST_HELPER").expect("MXC_TEST_HELPER"));
        let tools = ToolRegistry::new(RepositoryBinding::new(&fixture.0).unwrap())
            .with_command_execution(
                permissions,
                MxcExecutionAdapter::from_helper(helper).unwrap(),
            )
            .unwrap();
        let model = ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("native"),
                "run_command",
                serde_json::json!({"command":script,"timeout":timeout}).to_string(),
            )),
            ModelResponse::final_text("result observed"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("native", "native-session").unwrap(),
        );
        agent.run_turn("run bounded command").await.unwrap();
        let (_, _, history) = agent.into_parts();
        let outputs = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(outputs.len(), 1);
        let output: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
        if expected == "unicode_truncated" {
            assert_eq!(output["exit_code"], 7, "{output}");
            assert_eq!(output["resources_reclaimed"], true, "{output}");
            for (stream, marker, character) in [
                ("stdout", "stdout_truncated", '中'),
                ("stderr", "stderr_truncated", '文'),
            ] {
                assert_eq!(output[marker], true, "{output}");
                let text = output[stream].as_str().unwrap();
                assert_eq!(text.len(), 2046, "{output}");
                assert!(text.chars().all(|c| c == character), "{output}");
            }
        } else if expected == "stdout_truncated" {
            assert_eq!(output["stdout_truncated"], true, "{output}");
            assert_eq!(output["exit_code"], 0, "{output}");
        } else {
            assert_eq!(output["stop_reason"], "timed_out", "{output}");
        }
    }
}
