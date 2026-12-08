//! Native macOS supervised commands + real Agent/ThreadStore/tool registry.
//! The model is a deterministic fixture, not evidence of autonomous model choice.
//! Uses /usr/bin/python3 and /usr/bin/curl for the local preview.
//! No GUI, vendor credentials or external service is used.
#![cfg(target_os = "macos")]

use codebase_agent::permissions::{NetworkPermission, PermissionSettings};
use codebase_agent::restricted_execution::ExecutionAdapter;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent,
    ToolExecutionRuntime, ToolRegistry,
};
use serde_json::{Value, json};
use std::fs;
use std::net::{SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::{Duration, Instant};

mod support;
use support::ScriptedModel;

struct Fixture {
    directory: tempfile::TempDir,
    workspace: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::Builder::new()
            .prefix("cba-development-loop-")
            .tempdir()
            .unwrap();
        let workspace = directory.path().join("workspace");
        fs::create_dir(&workspace).unwrap();
        fs::write(workspace.join("page.html"), "<h1>Draft</h1>\n").unwrap();
        fs::write(
            directory.path().join("outside.txt"),
            "not repository content",
        )
        .unwrap();
        fs::write(
            workspace.join("preview.py"),
            r#"from http.server import HTTPServer, SimpleHTTPRequestHandler
server = HTTPServer(("127.0.0.1", 0), SimpleHTTPRequestHandler)
print("PREVIEW_PORT=" + str(server.server_port), flush=True)
server.serve_forever()
"#,
        )
        .unwrap();
        Self {
            directory,
            workspace: workspace.canonicalize().unwrap(),
        }
    }

    fn log(&self) -> PathBuf {
        self.directory.path().join("thread.jsonl")
    }

    fn registry(&self) -> ToolRegistry {
        let permissions = PermissionSettings {
            network: NetworkPermission::Allow,
            include_temp: false,
            ..Default::default()
        }
        .resolve(&self.workspace, &[])
        .unwrap();
        ToolRegistry::new(RepositoryBinding::new(&self.workspace).unwrap())
            .with_permissions(permissions.clone())
            .unwrap()
            .with_file_editing()
            .with_command_execution(permissions, ExecutionAdapter::installed().unwrap())
            .unwrap()
    }
}

fn call(id: usize, name: &str, arguments: Value) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(format!("development-{id}")),
        name,
        arguments.to_string(),
    ))
}

fn outputs(history: &[HistoryEntry]) -> Vec<Value> {
    history
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => {
                Some(serde_json::from_str(output.content()).unwrap())
            }
            _ => None,
        })
        .collect()
}

fn port_from(outputs: &[Value]) -> Option<u16> {
    outputs
        .iter()
        .filter_map(|value| value["stdout"].as_str())
        .flat_map(str::lines)
        .find_map(|line| line.strip_prefix("PREVIEW_PORT=")?.parse().ok())
}

struct DevelopmentModel {
    phase: usize,
    samples: usize,
    log: PathBuf,
    stop_began: Option<Instant>,
}

impl Model for DevelopmentModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.samples += 1;
        assert!(self.samples < 80, "bounded native observation");
        let results = outputs(request.history());
        let durable = fs::read_to_string(&self.log).unwrap();
        assert_eq!(
            durable
                .matches("\"event\":\"function_call_output\"")
                .count(),
            results.len(),
            "the next model sample must see durable tool outcomes, not speculative results"
        );
        let process_id = results.iter().find_map(|v| v["process_id"].as_str());
        let port = port_from(&results);
        let response = match self.phase {
            0 => {
                self.phase = 1;
                call(
                    self.samples,
                    "run_command",
                    json!({"command":"/usr/bin/python3 -u preview.py","timeout":20,"yield_time_ms":100}),
                )
            }
            1 if port.is_some() => {
                self.phase = 2;
                ModelResponse::final_text("已建立验证环境，继续完成修改。")
            }
            1 if process_id.is_some() && !results.iter().any(|v| v["state"] == "exited") => call(
                self.samples,
                "poll_command",
                json!({"process_id":process_id,"yield_time_ms":100}),
            ),
            1 => ModelResponse::final_text("验证环境未能启动。"),
            2 => {
                self.phase = 3;
                call(
                    self.samples,
                    "read_file",
                    json!({"path":"page.html","start_line":1,"end_line":1}),
                )
            }
            3 => {
                self.phase = 4;
                call(
                    self.samples,
                    "apply_patch",
                    json!({"patch":"*** Begin Patch\n*** Update File: page.html\n@@\n-<h1>Draft</h1>\n+<h1>Ready</h1>\n*** End Patch"}),
                )
            }
            4 => {
                self.phase = 5;
                call(
                    self.samples,
                    "read_file",
                    json!({"path":"../outside.txt","start_line":1,"end_line":1}),
                )
            }
            5 => {
                self.phase = 6;
                call(
                    self.samples,
                    "run_command",
                    json!({"command":format!("/usr/bin/curl --fail --silent --max-time 2 http://127.0.0.1:{}/page.html", port.unwrap()),"timeout":5}),
                )
            }
            6 => {
                self.phase = 7;
                call(
                    self.samples,
                    "poll_command",
                    json!({"process_id":process_id,"yield_time_ms":1}),
                )
            }
            7 if results.last().is_some_and(|v| {
                v["resources_reclaimed"] == true && v["output_pending"] == false
            }) =>
            {
                let elapsed = self.stop_began.unwrap().elapsed();
                eprintln!(
                    "stop to durable reclaimed observation: {} ms",
                    elapsed.as_millis()
                );
                ModelResponse::final_text("验证完成并已清理。")
            }
            _ => {
                self.stop_began.get_or_insert_with(Instant::now);
                call(
                    self.samples,
                    "stop_command",
                    json!({"process_id":process_id,"yield_time_ms":100}),
                )
            }
        };
        Ok(response)
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordinary_default_development_keeps_preview_alive_and_owns_stop() {
    development_loop(
        AgentLimits::with_tool_parallel_limit(None, 1024 * 1024).unwrap(),
        ToolExecutionRuntime::with_capacity(None),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ordinary_development_with_explicit_old_limits_still_keeps_preview_alive() {
    development_loop(
        AgentLimits::new(2, 1024 * 1024).unwrap(),
        ToolExecutionRuntime::new(2),
    )
    .await;
}

async fn development_loop(limits: AgentLimits, runtime: ToolExecutionRuntime) {
    let fixture = Fixture::new();
    let registry = fixture.registry();
    let shared_commands = registry.clone();
    let store = JsonlThreadStore::create(
        fixture.log(),
        "development",
        &RepositoryBinding::new(&fixture.workspace).unwrap(),
    )
    .unwrap();
    let mut agent = Agent::with_tool_executor(
        DevelopmentModel {
            phase: 0,
            samples: 0,
            log: fixture.log(),
            stop_began: None,
        },
        registry,
        limits,
        SessionIdentity::new("development", "owner").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone())
    .with_thread_store(store)
    .unwrap();

    // These are normal goals, not instructions to use a browser, service or tool.
    let first = tokio::time::timeout(
        Duration::from_secs(12),
        agent.run_turn("把示例页面的标题从 Draft 改为 Ready，并验证最终结果。"),
    )
    .await;
    // Read only durable facts. A guessed PID/port would not validate ownership.
    let log = fs::read_to_string(fixture.log()).unwrap();
    let records: Vec<Value> = log
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let first_outputs: Vec<Value> = records
        .iter()
        .filter(|v| v["event"] == "function_call_output")
        .map(|v| serde_json::from_str(v["content"].as_str().unwrap()).unwrap())
        .collect();
    let id = first_outputs
        .iter()
        .find_map(|v| v["process_id"].as_str())
        .map(str::to_owned);
    let port = port_from(&first_outputs);

    let mut foreign_outputs = Vec::new();
    if let Some(id) = &id {
        let mut foreign = Agent::with_tool_executor(
            ScriptedModel::from_responses([
                call(
                    1,
                    "poll_command",
                    json!({"process_id":id,"yield_time_ms":1}),
                ),
                call(
                    2,
                    "stop_command",
                    json!({"process_id":id,"yield_time_ms":1}),
                ),
                ModelResponse::final_text("not this session"),
            ]),
            shared_commands,
            limits,
            SessionIdentity::new("other-thread", "other-session").unwrap(),
        )
        .with_tool_execution_runtime(runtime.clone());
        let foreign_result = foreign.run_turn("查看当前任务状态。").await;
        let (_, _, history) = foreign.into_parts();
        foreign_outputs = outputs(history.entries());
        assert!(foreign_result.is_ok());
    }
    let second =
        tokio::time::timeout(Duration::from_secs(12), agent.run_turn("继续完成并交付。")).await;
    // Always ask the actual supervisor to clean up before assertions, including RED.
    let reclaimed = runtime.shutdown_and_wait(Duration::from_secs(5)).await;
    let (_, _, history) = agent.into_parts();
    let results = outputs(history.entries());

    assert!(
        first.is_ok_and(|r| r.is_ok()),
        "first turn did not complete"
    );
    assert!(
        second.is_ok_and(|r| r.is_ok()),
        "second turn did not complete"
    );
    assert!(reclaimed, "native resources remained unconfirmed");
    assert_eq!(runtime.snapshot().quarantined, 0);
    assert!(port.is_some(), "preview never became ready: {results:#?}");
    assert_eq!(foreign_outputs.len(), 2);
    assert!(
        foreign_outputs
            .iter()
            .all(|v| v["error"]["code"] == "UnknownCommandSession")
    );

    let read = results
        .iter()
        .find(|v| v["path"] == "page.html" && v["lines"].is_array());
    assert!(
        read.is_some(),
        "background command prevented real repository read: {results:#?}"
    );
    assert_eq!(read.unwrap()["lines"][0]["text"], "<h1>Draft</h1>");
    assert!(
        results
            .iter()
            .any(|v| v["error"]["code"] == "PathEscapesRepository")
    );
    assert_eq!(
        fs::read_to_string(fixture.workspace.join("page.html")).unwrap(),
        "<h1>Ready</h1>\n"
    );
    assert!(
        results.iter().any(|v| v["exit_code"] == 0
            && v["stdout"]
                .as_str()
                .is_some_and(|s| s.contains("<h1>Ready</h1>"))),
        "real HTTP readback missing: {results:#?}"
    );
    let last = results.last().unwrap();
    assert_eq!(last["process_id"], id.unwrap());
    assert_eq!(last["state"], "exited");
    assert_eq!(last["resources_reclaimed"], true);
    assert_eq!(last["stop_reason"], "cancelled");
    assert_eq!(last["output_pending"], false);
    assert!(
        !results
            .iter()
            .any(|v| v["error"]["code"] == "ToolExecutionConflict")
    );
    let address = SocketAddr::from(([127, 0, 0, 1], port.unwrap()));
    assert!(
        TcpStream::connect_timeout(&address, Duration::from_millis(200)).is_err(),
        "preview listener survived Stop"
    );
    drop(JsonlThreadStore::open(fixture.log()).unwrap());
    eprintln!(
        "native preview {address}: read/edit/HTTP readback passed; other-owner poll/stop denied; {} durable outputs; original process reclaimed; listener closed",
        results.len()
    );
}
