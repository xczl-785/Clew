//! Native managed STDIO black-box: real CLI/config store, app-server, synthetic
//! STDIO peer and a separate loopback-only model.
#![cfg(any(target_os = "macos", windows))]

#[path = "fixtures/mcp/http.rs"]
#[allow(dead_code)] // W1 also uses the HTTP fixture's held-socket support.
mod http;

use clew::app_server_client::{
    Client,
    wire::{Command, Frame, HumanDecision, VERSION},
};
use http::{Reply, Server};
use serde_json::{Value, json};
use std::{
    fs,
    future::Future,
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{process::Command as Process, time::timeout};

const QUICK: Duration = Duration::from_secs(12);
const TOOL: &str = "mcp__fixture__lookup";
const DISPATCH: &str = "call_mcp_tool";
const OUTPUT: &str = "W2_STDIO_MANAGED_LOOKUP_CONSUMED";
const PRIVATE_ARGV: &str = "PRIVATE_FIXTURE_ARGV_f8dc";
const PRIVATE_ENV: &str = "PRIVATE_UNSELECTED_PARENT_VALUE_e151";
const PRIVATE_STDERR: &str = "PRIVATE_STDIO_FIXTURE_STDERR_5c2c";
const PRIVATE_RAW_STDOUT: &str = "PRIVATE_INVALID_PROTOCOL_STDOUT_44f3";
const AFTER_INTERRUPT: &str = "verify-new-turn-after-interrupt";

struct Case {
    root: PathBuf,
    peer: PathBuf,
}

impl Case {
    async fn new(provider: Option<&Server>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::var_os("CLEW_MCP_STDIO_QA_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!(
                "cba-mcp-stdio-{}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        assert!(root.is_absolute());
        for name in ["home/.clew", "repo", "temp", "fixture-tools"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        #[cfg(target_os = "macos")]
        let root = root.canonicalize().unwrap();
        #[cfg(windows)]
        let root = dunce::canonicalize(root).unwrap();
        let case = Self {
            #[cfg(target_os = "macos")]
            peer: root.join("fixture-tools/stdio-peer"),
            #[cfg(windows)]
            peer: root.join("fixture-tools/stdio-peer.exe"),
            root,
        };
        #[cfg(windows)]
        {
            let helper = PathBuf::from(
                std::env::var_os("MXC_TEST_HELPER")
                    .expect("set MXC_TEST_HELPER to the built native helper"),
            );
            assert!(helper.is_absolute() && helper.is_file());
            let staged_helper = case.root.join("bin/mxc/0.1.0/mxc-helper.exe");
            fs::create_dir_all(staged_helper.parent().unwrap()).unwrap();
            fs::copy(helper, staged_helper).unwrap();
            fs::copy(env!("CARGO_BIN_EXE_clew"), case.root.join("bin/clew.exe")).unwrap();
        }
        let mut config = provider.map_or_else(
            || json!({}),
            |provider| {
                json!({
                    // Intentionally omit network: actual default is Deny.
                    "permissions":{"mode":"ask","include_temp":false},
                    "models":{"default_profile":"fixture",
                        "services":{"fixture":{"base_url":provider.url("/v1"),"auth":{"type":"none"}}},
                        "profiles":{"fixture":{
                            "service":"fixture","model":"fixture","protocol":"chat_completions",
                            "context_window_tokens":65536,"max_output_tokens":1024,
                            "output_reserve_tokens":1024,"compact_threshold_tokens":40960,
                            "connect_timeout_seconds":2,"wait_notice_seconds":1,
                            "read_timeout_seconds":8,"request_deadline_seconds":12
                        }}
                    }
                })
            }
        );
        config["permissions"]["readonly"] = json!([case.root.join("fixture-tools")]);
        config["permissions"]["include_temp"] = json!(false);
        fs::write(case.config(), config.to_string()).unwrap();
        let mut compiler = Process::new(
            std::env::var_os("RUSTC")
                .filter(|p| !p.is_empty())
                .unwrap_or_else(|| "rustc".into()),
        );
        compiler
            .args(["--edition=2024", "-o"])
            .arg(&case.peer)
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/mcp/stdio_peer.rs"))
            .env("TMPDIR", case.root.join("temp"))
            .current_dir(&case.root)
            .kill_on_drop(true);
        #[cfg(windows)]
        compiler
            .env("TEMP", case.root.join("temp"))
            .env("TMP", case.root.join("temp"));
        let output = bounded(
            "build standalone synthetic peer",
            Duration::from_secs(60),
            compiler.output(),
        )
        .await
        .unwrap();
        assert!(
            output.status.success(),
            "fixture compiler: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        case
    }

    fn config(&self) -> PathBuf {
        self.root.join("home/.clew/config.json")
    }
    fn repo(&self) -> PathBuf {
        self.root.join("repo")
    }
    fn evidence(&self) -> PathBuf {
        self.repo().join("mcp-stdio-fixture.jsonl")
    }

    fn command(&self) -> Process {
        #[cfg(target_os = "macos")]
        let mut command = Process::new(env!("CARGO_BIN_EXE_clew"));
        #[cfg(windows)]
        let mut command = Process::new(self.root.join("bin/clew.exe"));
        let home = self.root.join("home");
        let temp = self.root.join("temp");
        command
            .env_clear()
            .env("CLEW_LANG", "en")
            .env("HOME", &home)
            .env("XDG_DATA_HOME", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("TMPDIR", &temp)
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join("no-global-git-config"))
            .env("W2_FIXTURE_INHERITED_ENV", PRIVATE_ENV)
            .current_dir(self.repo())
            .kill_on_drop(true);
        #[cfg(windows)]
        {
            command
                .env("USERPROFILE", &home)
                .env("TEMP", &temp)
                .env("TMP", &temp);
            // The trusted native helper requires Windows bootstrap settings.
            for name in ["SystemDrive", "SystemRoot", "LOCALAPPDATA"] {
                command.env(name, std::env::var_os(name).unwrap());
            }
        }
        command
    }

    async fn cli(&self, verb: &[&str], operand: &[&str]) -> Output {
        let mut command = self.command();
        command.arg("mcp").args(verb).arg("--repo").arg(self.repo());
        if !operand.is_empty() {
            command.arg("--").args(operand);
        }
        let out = bounded("real cba mcp command", QUICK, command.output())
            .await
            .unwrap();
        assert_private(&String::from_utf8_lossy(&out.stdout));
        assert_private(&String::from_utf8_lossy(&out.stderr));
        out
    }

    async fn ok(&self, verb: &[&str], operand: &[&str]) -> Output {
        let out = self.cli(verb, operand).await;
        assert!(
            out.status.success(),
            "mcp {verb:?}: stdout {:?}, stderr {:?}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr),
        );
        out
    }

    async fn add(&self, mode: &str, network: &str) {
        self.ok(
            &["add", "fixture"],
            &[self.peer.to_str().unwrap(), mode, network, PRIVATE_ARGV],
        )
        .await;
    }

    async fn enable(&self) {
        self.ok(&["set-tools", "fixture", "lookup"], &[]).await;
        self.ok(&["enable", "fixture"], &[]).await;
    }

    async fn connect(&self) -> Client {
        let stderr = fs::File::create(self.root.join("app.stderr")).unwrap();
        let mut cmd = self.command();
        cmd.args(["app-server", "--stdio", "--repo"])
            .arg(self.repo())
            .stderr(Stdio::from(stderr));
        let client = Client::spawn(cmd, 48).unwrap();
        let hello = bounded(
            "desktop-style hello_identity",
            QUICK,
            client.request(Command::HelloIdentity { version: VERSION }),
        )
        .await
        .unwrap();
        assert_eq!(
            hello["repo"],
            self.repo().canonicalize().unwrap().to_str().unwrap()
        );
        assert!(hello["thread"].is_null() && hello["restored"].is_null());
        client
    }

    fn facts(&self) -> Vec<Value> {
        match fs::read_to_string(self.evidence()) {
            Ok(text) => text
                .lines()
                .filter_map(|line| {
                    // A simultaneous append may be partially visible during wait.
                    serde_json::from_str(line).ok()
                })
                .collect(),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(error) => panic!("reading fixture facts: {error}"),
        }
    }

    fn methods(&self) -> Vec<Value> {
        self.facts()
            .into_iter()
            .filter(|r| r["fact"] == "rpc")
            .map(|r| r["request"].clone())
            .collect()
    }

    fn calls(&self) -> Vec<Value> {
        self.methods()
            .into_iter()
            .filter(|r| r["method"] == "tools/call")
            .collect()
    }

    fn launches(&self) -> Vec<Value> {
        self.facts()
            .into_iter()
            .filter(|r| r["fact"] == "start")
            .collect()
    }

    async fn group(&self) -> (u64, u64) {
        bounded(
            "both real fixture processes reported PIDs and group",
            QUICK,
            async {
                loop {
                    let rows = self.facts();
                    if let Some(root) = rows.iter().find(|r| r["fact"] == "start")
                        && let Some(child) = rows.iter().find(|r| r["fact"] == "worker")
                    {
                        let parent = root["pid"].as_u64().unwrap();
                        let worker = child["pid"].as_u64().unwrap();
                        assert_ne!(worker, parent);
                        assert_eq!(child["owner"], parent);
                        #[cfg(target_os = "macos")]
                        {
                            assert_eq!(child["group"], root["group"]);
                            assert_eq!(root["group"], parent, "Clew started an isolated new group");
                        }
                        assert_eq!(root["unselectedEnv"], false, "not inherited by default");
                        assert_eq!(root["sideWriteAllowed"], false, "managed peer cannot write to its explicitly read-only program directory");
                    assert!(!self.root.join("fixture-tools/mcp-no-write-canary").exists());
                    return (parent, worker);
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            },
        )
        .await
    }

    fn assert_safe_app_record(&self, thread: &str) -> Vec<Value> {
        assert_private(&fs::read_to_string(self.root.join("app.stderr")).unwrap());
        let name = format!("{thread}.jsonl");
        let paths: Vec<_> = fs::read_dir(self.root.join("home/.clew/threads"))
            .unwrap()
            .flatten()
            .map(|e| e.path().join(&name))
            .filter(|p| p.is_file())
            .collect();
        assert_eq!(
            paths.len(),
            1,
            "original real application thread has a single journal"
        );
        let raw = fs::read_to_string(&paths[0]).unwrap();
        assert_private(&raw);
        raw.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

async fn bounded<T>(description: &str, time: Duration, f: impl Future<Output = T>) -> T {
    timeout(time, f)
        .await
        .unwrap_or_else(|_| panic!("fixture deadline: {description}"))
}

fn assert_private(text: &str) {
    for (label, canary) in [
        ("argv", PRIVATE_ARGV),
        ("environment", PRIVATE_ENV),
        ("stderr", PRIVATE_STDERR),
        ("invalid stdout", PRIVATE_RAW_STDOUT),
    ] {
        assert!(!text.contains(canary), "synthetic private {label} leaked");
    }
}

#[cfg(target_os = "macos")]
async fn alive(pid: u64) -> bool {
    let out = Process::new("/bin/ps")
        .args(["-p", &pid.to_string(), "-o", "pid="])
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().parse::<u64>() == Ok(pid)
}

#[cfg(windows)]
async fn alive(pid: u64) -> bool {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::{
        Foundation::{ERROR_INVALID_PARAMETER, WAIT_OBJECT_0, WAIT_TIMEOUT},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
    };
    // SAFETY: the PID belongs to an observed fixture process, and no handle is inherited.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid.try_into().unwrap()) };
    if process.is_null() {
        assert_eq!(
            std::io::Error::last_os_error().raw_os_error(),
            Some(ERROR_INVALID_PARAMETER as i32),
            "unexpected error looking up fixture process {pid}"
        );
        return false;
    }
    // SAFETY: the successful call returned an owned process handle.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    // SAFETY: poll the live owned process handle without blocking.
    match unsafe { WaitForSingleObject(process.as_raw_handle(), 0) } {
        WAIT_OBJECT_0 => false,
        WAIT_TIMEOUT => true,
        _ => panic!(
            "waiting on fixture process {pid}: {}",
            std::io::Error::last_os_error()
        ),
    }
}

async fn group_gone((parent, worker): (u64, u64)) {
    bounded(
        "both observed managed process PIDs are actually gone",
        QUICK,
        async {
            while alive(parent).await || alive(worker).await {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        },
    )
    .await
}

fn json_output(output: Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|_| {
        panic!(
            "expected public JSON, got {:?}",
            String::from_utf8_lossy(&output.stdout)
        )
    })
}

fn method_names(requests: &[Value]) -> Vec<&str> {
    requests
        .iter()
        .map(|req| req["method"].as_str().unwrap())
        .collect()
}

async fn fake_model() -> Server {
    Server::listen(move |req| {
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.method, "POST");
        assert_eq!(req.body["stream"], true);
        assert_private(&req.body.to_string());
        let messages = req.body["messages"].as_array().unwrap();
        let Some(prompt) = messages.iter().rev()
            .find(|item| item["role"] == "user")
            .and_then(|item| item["content"].as_str())
            .filter(|p| matches!(*p, "allow" | "deny" | "interrupt" | AFTER_INTERRUPT))
        else {
            let chunk = json!({"id":"w2-metadata","object":"chat.completion.chunk","created":1,"model":"fixture",
                "choices":[{"index":0,"delta":{"role":"assistant","content":"Synthetic metadata"},"finish_reason":"stop"}]});
            return Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"));
        };
        let last = messages.iter().rev().find(|msg| msg["role"] != "system");
        let for_tool = last.is_some_and(|msg| msg["role"] == "tool");
        if !for_tool {
            let tools = req.body["tools"].as_array().unwrap();
            assert_eq!(tools.iter().filter(|item| item["function"]["name"] == DISPATCH).count(), 1);
            assert!(tools.iter().all(|item| !item["function"]["name"].as_str().unwrap_or_default().starts_with("mcp__")));
            let published = http::published_mcp_catalog(messages);
            {
                assert_eq!(published.len(), 1, "exact selected STDIO MCP target");
                assert_eq!(published[TOOL], json!({
                    "type":"object","properties":{"query":{"type":"string"}},
                    "required":["query"],"additionalProperties":false
                }));
            }
        } else if prompt == AFTER_INTERRUPT {
            let output = last.unwrap();
            assert_eq!(output["tool_call_id"], format!("provider-{prompt}"));
            let content: Value = serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
            assert_eq!(content["error"]["code"], "ApprovalRejected");
            assert_eq!(content["started"], false);
        }
        let (delta, finish) = if for_tool {
            (
                json!({"role":"assistant","content":"synthetic model finished"}),
                "stop",
            )
        } else {
            (
                json!({"role":"assistant","tool_calls":[{
                    "index":0,"id":format!("provider-{prompt}"),"type":"function",
                    "function":{"name":DISPATCH,"arguments":json!({"tool":TOOL,"arguments":{"query":prompt}}).to_string()}
                }]}),
                "tool_calls",
            )
        };
        let chunk = json!({
            "id":"w2-fixture", "object":"chat.completion.chunk","created":1,"model":"fixture",
            "choices":[{"index":0,"delta":delta,"finish_reason":finish}]
        });
        Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
    })
    .await
}

async fn start(client: &Client, prompt: &str) {
    let reply = bounded(
        "real app-server Start",
        QUICK,
        client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: format!("w2-{prompt}"),
            text: prompt.into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(reply["accepted"], true);
}

async fn decision(client: &Client, ask: &Value, decision: HumanDecision) {
    bounded(
        "real Ask decision",
        QUICK,
        client.request(Command::Approval {
            request_id: ask["request_id"].as_u64().unwrap(),
            decision,
        }),
    )
    .await
    .unwrap();
}

async fn ask(client: &mut Client, prompt: &str) -> Value {
    bounded("real Ask before any STDIO tools/call", QUICK, async {
        loop {
            match client
                .next_event()
                .await
                .expect("app-server EOF before Ask")
            {
                Frame::Approval { request } => {
                    assert_private(&request.to_string());
                    assert_eq!(request["tool"], DISPATCH);
                    assert_eq!(
                        request["arguments"],
                        json!({"tool":TOOL,"arguments":{"query":prompt}})
                    );
                    assert_eq!(request["scope"]["network"], true);
                    assert!(
                        request["scope"]["readwrite"]
                            .as_array()
                            .is_some_and(|paths| !paths.is_empty())
                    );
                    assert_eq!(request["scope"]["unrestricted"], false);
                    let reason = request["reason"].as_str().unwrap();
                    assert!(reason.contains("fixture") && reason.contains("lookup"));
                    return request;
                }
                Frame::ApprovalFailed { reason, .. } => {
                    panic!("app-server approval failed: {reason}")
                }
                Frame::Event { event, .. } => {
                    assert_private(&event.to_string());
                    assert_ne!(
                        event["type"], "turn_result",
                        "tool did not wait for manual Ask"
                    );
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    })
    .await
}

async fn terminal(client: &mut Client, outcome: &str) {
    bounded("real terminal app-server turn", QUICK, async {
        loop {
            match client
                .next_event()
                .await
                .expect("app-server EOF before turn_result")
            {
                Frame::Event { event, .. } => {
                    assert_private(&event.to_string());
                    if event["type"] == "turn_result" {
                        assert_eq!(event["outcome"], outcome);
                        return;
                    }
                }
                other => panic!("unexpected frame: {other:?}"),
            }
        }
    })
    .await
}

async fn close(client: Client) {
    let result = bounded(
        "normal app-server Close",
        QUICK,
        client.request(Command::Close),
    )
    .await
    .unwrap();
    assert_eq!(result["closed"], true);
    bounded("app-server child reaped", QUICK, client.close())
        .await
        .unwrap();
}

fn model_tool_reply(provider: &Server, prompt: &str) -> Value {
    let request = provider
        .requests()
        .into_iter()
        .find(|r| {
            let messages = r.body["messages"].as_array().unwrap();
            messages.last().is_some_and(|m| m["role"] == "tool")
                && messages
                    .iter()
                    .rev()
                    .find(|m| m["role"] == "user")
                    .is_some_and(|u| u["content"] == prompt)
        })
        .expect("history was not consumed by a genuine subsequent ModelRequest");
    let last = request.body["messages"].as_array().unwrap().last().unwrap();
    assert_eq!(last["tool_call_id"], format!("provider-{prompt}"));
    last["content"].clone()
}

fn assert_pair(rows: &[Value], approval: &Value, prompt: &str, error: bool) {
    let call = rows
        .iter()
        .filter(|r| r["event"] == "function_call_batch" && r["turn_id"] == approval["turn"])
        .flat_map(|r| r["calls"].as_array().unwrap())
        .find(|c| c["provider_call_id"] == format!("provider-{prompt}"))
        .expect("missing original durable call");
    assert_eq!(call["call_id"], approval["call"]);
    assert_eq!(call["tool_name"], DISPATCH);
    let outputs: Vec<_> = rows
        .iter()
        .filter(|r| r["event"] == "function_call_output" && r["call_id"] == call["call_id"])
        .collect();
    assert_eq!(outputs.len(), 1);
    assert_eq!(outputs[0]["is_error"], error);
    assert_eq!(outputs[0]["thread_id"], approval["thread_id"]);
    assert_eq!(outputs[0]["turn_id"], approval["turn"]);
}

#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "requires native MXC and an explicit MXC_TEST_HELPER"
)]
async fn cli_save_and_list_are_passive_and_explicit_probe_reclaims_the_real_group() {
    let case = Case::new(None).await;
    assert!(
        json_output(case.ok(&["list", "--json"], &[]).await)["servers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    case.add("normal", "none").await;
    let list = json_output(case.ok(&["list", "--json"], &[]).await);
    let row = &list["servers"][0];
    assert_eq!(row["id"], "fixture");
    assert_eq!(row["transport"], "stdio");
    assert_eq!(row["enabled"], false);
    assert_eq!(row["enabledTools"], json!([]));
    assert!(
        !case.evidence().exists(),
        "save and list must not start a process"
    );
    let bytes = fs::read(case.config()).unwrap();

    // Explicit check of a disabled saved entry is allowed. It must make no
    // config edit, send no tool execution, and complete actual group cleanup.
    let report = json_output(case.ok(&["check", "fixture", "--json"], &[]).await);
    assert_eq!(report["status"], "available");
    assert_eq!(report["cleanup"], "processGroupReclaimed");
    assert!(
        report["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| { tool["name"] == "lookup" && tool["schemaSupported"] == true })
    );
    assert_eq!(fs::read(case.config()).unwrap(), bytes);
    let probe = case.methods();
    assert_eq!(
        method_names(&probe),
        ["initialize", "notifications/initialized", "tools/list"]
    );
    assert_eq!(probe[0]["params"]["protocolVersion"], "2025-11-25");
    group_gone(case.group().await).await;

    case.enable().await;
    let list = json_output(case.ok(&["list", "--json"], &[]).await);
    assert_eq!(list["servers"][0]["enabled"], true);
    assert_eq!(list["servers"][0]["enabledTools"], json!(["lookup"]));
    case.ok(&["disable", "fixture"], &[]).await;
    case.ok(&["remove", "fixture"], &[]).await;
    assert!(
        json_output(case.ok(&["list", "--json"], &[]).await)["servers"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        case.launches().len(),
        1,
        "ordinary CLI operations are passive"
    );
    assert!(case.calls().is_empty());
}

#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "requires native MXC and an explicit MXC_TEST_HELPER"
)]
async fn default_shell_deny_still_allows_stdio_network_and_each_call_needs_real_ask() {
    let provider = fake_model().await;
    // Both the harness and the saved, OS-restricted peer use this test-owned
    // listener. The Shell default Deny does not apply to the peer.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let case = Case::new(Some(&provider)).await;
    case.add("normal", &address.to_string()).await;
    case.enable().await;
    let mut client = case.connect().await;
    assert!(
        !case.evidence().exists(),
        "idle app-server opening must not spawn STDIO"
    );

    start(&client, "deny").await;
    let denied = ask(&mut client, "deny").await;
    let group = case.group().await;
    assert!(alive(group.0).await && alive(group.1).await);
    let launches = case.launches();
    assert_eq!(launches.len(), 1);
    assert_eq!(launches[0]["networkOpen"], true);
    assert_eq!(
        method_names(&case.methods()),
        ["initialize", "notifications/initialized", "tools/list"]
    );
    assert!(
        case.calls().is_empty(),
        "self-reported readOnly is not authority"
    );
    decision(&client, &denied, HumanDecision::Deny).await;
    terminal(&mut client, "completed").await;
    assert!(case.calls().is_empty());
    assert!(
        !model_tool_reply(&provider, "deny")
            .as_str()
            .unwrap()
            .contains(OUTPUT)
    );

    start(&client, "allow").await;
    let allowed = ask(&mut client, "allow").await;
    assert_eq!(allowed["thread_id"], denied["thread_id"]);
    assert_ne!(allowed["request_id"], denied["request_id"]);
    assert_ne!(allowed["turn"], denied["turn"]);
    assert!(
        case.calls().is_empty(),
        "fresh call requires its own Ask decision"
    );
    decision(&client, &allowed, HumanDecision::Once).await;
    terminal(&mut client, "completed").await;
    let calls = case.calls();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0]["params"]["name"], "lookup");
    assert_eq!(calls[0]["params"]["arguments"], json!({"query":"allow"}));
    assert!(
        model_tool_reply(&provider, "allow")
            .as_str()
            .unwrap()
            .contains(OUTPUT)
    );

    close(client).await;
    group_gone(group).await;
    assert_eq!(case.launches().len(), 1);
    assert_eq!(case.calls().len(), 1, "normal exit may not replay a call");
    let rows = case.assert_safe_app_record(allowed["thread_id"].as_str().unwrap());
    assert_pair(&rows, &denied, "deny", true);
    assert_pair(&rows, &allowed, "allow", false);
}

#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "requires native MXC and an explicit MXC_TEST_HELPER"
)]
async fn interrupt_reaps_both_pids_and_next_turn_requires_new_approval() {
    let provider = fake_model().await;
    let case = Case::new(Some(&provider)).await;
    case.add("hold", "none").await;
    case.enable().await;
    let mut client = case.connect().await;
    start(&client, "interrupt").await;
    let approved = ask(&mut client, "interrupt").await;
    let group = case.group().await;
    decision(&client, &approved, HumanDecision::Once).await;
    bounded(
        "managed peer received in-flight approved invocation",
        QUICK,
        async {
            while case.calls().is_empty() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        },
    )
    .await;
    assert!(alive(group.0).await && alive(group.1).await);
    let interrupted = bounded(
        "real active turn Interrupt",
        QUICK,
        client.request(Command::Interrupt {
            turn: approved["turn"].as_u64().unwrap(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(interrupted["accepted"], true);
    terminal(&mut client, "cancelled").await;
    group_gone(group).await;
    assert_eq!(
        provider.requests().len(),
        1,
        "cancel did not trigger an extra model call"
    );
    assert_eq!(case.calls().len(), 1);

    // A new turn can rediscover the saved service, never reuse the interrupted grant.
    start(&client, AFTER_INTERRUPT).await;
    let fresh = ask(&mut client, AFTER_INTERRUPT).await;
    assert_ne!(fresh["request_id"], approved["request_id"]);
    assert_eq!(case.calls().len(), 1);
    decision(&client, &fresh, HumanDecision::Deny).await;
    terminal(&mut client, "completed").await;
    close(client).await;
    assert_eq!(case.calls().len(), 1);
    assert_eq!(case.launches().len(), 2);
    let requests = provider.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].body["tools"], requests[1].body["tools"]);
    assert_eq!(requests[0].body["tools"], requests[2].body["tools"]);
    case.assert_safe_app_record(approved["thread_id"].as_str().unwrap());
}

#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "requires native MXC and an explicit MXC_TEST_HELPER"
)]
async fn invalid_and_unsafe_transport_values_do_not_launch_and_raw_faults_stay_private() {
    let case = Case::new(None).await;
    let before = fs::read(case.config()).unwrap();
    #[cfg(target_os = "macos")]
    let shell = PathBuf::from("/bin/sh");
    #[cfg(windows)]
    let shell = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32/cmd.exe");
    for (switches, argv) in [
        (vec!["add", "fixture"], vec!["./relative-peer"]),
        (
            vec!["add", "fixture"],
            vec![shell.to_str().unwrap(), "--version"],
        ),
        (
            vec!["add", "fixture", "--env-var", "NODE_OPTIONS"],
            vec![case.peer.to_str().unwrap(), "normal", "none", PRIVATE_ARGV],
        ),
        (
            vec!["add", "fixture", "--cwd", ".."],
            vec![case.peer.to_str().unwrap(), "normal", "none", PRIVATE_ARGV],
        ),
    ] {
        assert!(!case.cli(&switches, &argv).await.status.success());
        assert_eq!(fs::read(case.config()).unwrap(), before);
        assert!(!case.evidence().exists());
    }

    // A plain executable basename is valid (PATH resolution is deferred
    // until an explicit launch); saving it remains passive and disabled.
    case.ok(&["add", "fixture"], &["relative-peer"]).await;
    let listed = json_output(case.cli(&["list", "--json"], &[]).await);
    assert_eq!(listed["servers"][0]["enabled"], false);
    assert!(!case.evidence().exists());
    case.ok(&["remove", "fixture"], &[]).await;

    // Structurally valid configuration, unsafe runtime trust location.
    // An unrestricted accidental spawn would write evidence before handshake.
    let mutable_peer = case.repo().join(case.peer.file_name().unwrap());
    fs::copy(&case.peer, &mutable_peer).unwrap();
    case.ok(
        &["add", "fixture"],
        &[
            mutable_peer.to_str().unwrap(),
            "normal",
            "none",
            PRIVATE_ARGV,
        ],
    )
    .await;
    let bytes = fs::read(case.config()).unwrap();
    let refused = json_output(case.cli(&["check", "fixture", "--json"], &[]).await);
    assert_eq!(refused["status"], "policyDenied");
    assert_eq!(refused["cleanup"], "notStarted");
    assert_eq!(fs::read(case.config()).unwrap(), bytes);
    assert!(
        !case.evidence().exists(),
        "writable executable silently ran outside the sandbox"
    );
    case.ok(&["remove", "fixture"], &[]).await;

    #[cfg(windows)]
    {
        // The managed transport must fail closed if its trusted helper is absent.
        case.add("normal", "none").await;
        let helper = case.root.join("bin/mxc/0.1.0/mxc-helper.exe");
        let parked = helper.with_extension("unused");
        fs::rename(&helper, &parked).unwrap();
        let refused = json_output(case.cli(&["check", "fixture", "--json"], &[]).await);
        assert_ne!(refused["status"], "available");
        assert_eq!(refused["cleanup"], "notStarted");
        assert!(!case.evidence().exists());
        fs::rename(parked, helper).unwrap();
        case.ok(&["remove", "fixture"], &[]).await;
    }

    // A valid owned program emitted an invalid stdout protocol line and a
    // stderr canary. User-facing probe output is sanitized and the group dies.
    case.add("bad-stdout", "none").await;
    let saved = fs::read(case.config()).unwrap();
    let bad = json_output(case.cli(&["check", "fixture", "--json"], &[]).await);
    assert_eq!(bad["status"], "unavailable");
    assert_eq!(bad["cleanup"], "processGroupReclaimed");
    assert!(
        bad["stderrTail"]
            .as_str()
            .unwrap()
            .contains("Fixture handshake failed")
    );
    assert_private(&bad.to_string());
    assert_eq!(fs::read(case.config()).unwrap(), saved);
    group_gone(case.group().await).await;
    assert_eq!(method_names(&case.methods()), ["initialize"]);
    assert!(case.calls().is_empty());
}
