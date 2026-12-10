//! Real W4b App Server + Clew model-request path with synthetic loopback peers.
//! No user config, credentials, browser or model service is used.
#[path = "fixtures/mcp/http.rs"]
mod http;

use clew::app_server_client::{
    Client,
    wire::{Command, Frame, HumanDecision, VERSION},
};
use http::{Reply, Request, Server};
use serde_json::{Value, json};
use std::{
    fs,
    future::Future,
    path::PathBuf,
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{process::Command as Process, time::timeout};

const DISPATCH: &str = "call_mcp_tool";
const LIST: &str = "list_mcp_resources";
const READ: &str = "read_mcp_resource";
const SERVER: &str = "library";
const WIRE: &str = "2025-11-25";
const SESSION_1: &str = "fixture-private-session-one";
const SESSION_2: &str = "fixture-private-session-two";
const URI_MARKER: &str = "private-fixture-uri-marker";
const SERVER_META: &str = "fixture-metadata-not-a-trusted-instruction";
const PAGE_CURSOR: &str = "fixture-private-cursor";
const NAME: &str = "synthetic-note.txt";
const NATIVE_COMMAND_AVAILABLE: bool = cfg!(any(windows, target_os = "macos"));
const REVIEWER_ONLY: &str = "SYNTHETIC_REVIEWER_RATIONALE_NEVER_IN_MODEL_TOOL_BODY";
const CONTENT: &str = "Clew read the test note over the approved MCP connection.";
const FORGED: &str = "r_00000000000000000000000000000000";
const WAIT: Duration = Duration::from_secs(8);

fn private(value: &str) {
    for marker in [SESSION_1, SESSION_2, URI_MARKER, SERVER_META, PAGE_CURSOR] {
        assert!(
            !value.contains(marker),
            "unsafe service metadata reached a model, approval or stored output"
        );
    }
}

fn rpc(req: &Request, result: Value) -> Reply {
    Reply::json(json!({"jsonrpc":"2.0","id":req.body["id"],"result":result}))
}

async fn peer(uri: String, resources: bool, tools: bool) -> Server {
    let generation = AtomicUsize::new(0);
    Server::listen(move |req| {
        assert_eq!(req.path, "/mcp");
        let current = || match generation.load(Ordering::SeqCst) {
            1 => SESSION_1,
            2 => SESSION_2,
            _ => panic!("unexpected reconnect"),
        };
        let check_session = || {
            assert_eq!(req.headers["mcp-session-id"], current());
            assert_eq!(req.headers["mcp-protocol-version"], WIRE);
        };
        if req.method == "DELETE" {
            check_session();
            return Reply::status("204 No Content", "");
        }
        assert_eq!(req.method, "POST");
        assert_eq!(req.body["jsonrpc"], "2.0");
        let method = req.body["method"].as_str().unwrap();
        if method != "initialize" {
            check_session();
        }
        match method {
            "initialize" => {
                assert!(!req.headers.contains_key("mcp-session-id"));
                assert_eq!(req.body["params"]["protocolVersion"], WIRE);
                generation.fetch_add(1, Ordering::SeqCst);
                let mut caps = json!({});
                if resources {
                    caps["resources"] = json!({});
                }
                if tools {
                    caps["tools"] = json!({});
                }
                rpc(req, json!({"protocolVersion":WIRE,"capabilities":caps,
                    "serverInfo":{"name":"Clew synthetic resource peer","version":"1"}}))
                    .with_header("Mcp-Session-Id", current())
            }
            "notifications/initialized" | "notifications/cancelled" => Reply::status("202 Accepted", ""),
            "tools/list" if tools => rpc(req, json!({"tools":[{
                "name":"lookup","inputSchema":{"type":"object","properties":{},"additionalProperties":false}
            }]})),
            "resources/list" if resources && req.body["params"]["cursor"].is_null() => rpc(req, json!({
                "resources":[{"uri":format!("{uri}/first"),"name":"first-fixture.txt","mimeType":"text/plain"}],
                "nextCursor":PAGE_CURSOR
            })),
            "resources/list" if resources => {
                assert_eq!(req.body["params"]["cursor"], PAGE_CURSOR);
                rpc(req, json!({"resources":[{
                    "uri":uri,"name":NAME,"mimeType":"text/plain","description":SERVER_META,
                    "icons":[{"src":uri,"mimeType":"image/png"}]
                }]}))
            }
            "resources/read" if resources => {
                assert_eq!(req.body["params"]["uri"], uri);
                rpc(req, json!({"contents":[{"uri":uri,"mimeType":"text/plain","text":CONTENT,
                    "_meta":{"ignored_annotation":SERVER_META}}]}))
            }
            _ => panic!("unexpected fixture MCP operation: {method}"),
        }
    }).await
}

fn count(peer: &Server, method: &str) -> usize {
    peer.requests()
        .iter()
        .filter(|r| r.body["method"] == method)
        .count()
}

type Remembered = Arc<Mutex<Option<String>>>;

fn dynamic_arguments(prompt: &str, resource_id: &Remembered) -> (&'static str, Value) {
    let known = || {
        resource_id
            .lock()
            .unwrap()
            .clone()
            .expect("read must copy a real model-visible resource ID")
    };
    match prompt {
        "list-deny" | "list-allow" | "unavailable" => (LIST, json!({"server":SERVER})),
        "read-deny" | "read-allow" | "stale" => {
            (READ, json!({"server":SERVER,"resource_id":known()}))
        }
        "forged" => (READ, json!({"server":SERVER,"resource_id":FORGED})),
        "wrong-server" => (READ, json!({"server":"unregistered","resource_id":known()})),
        "raw-uri" => (
            READ,
            json!({"server":SERVER,"uri":"file:///synthetic-input-not-peer-uri"}),
        ),
        _ => panic!("unexpected synthetic input"),
    }
}

fn assert_auto_denial(content: &str) {
    let output: Value = serde_json::from_str(content).unwrap();
    assert_eq!(output["started"], false);
    assert_eq!(output["error"]["reason"], "Denied");
    assert_eq!(output["error"]["source"], "automatic");
    assert!(
        output["error"]["message"]
            .as_str()
            .unwrap()
            .contains("automatic review")
    );
    assert!(!content.contains(REVIEWER_ONLY));
}

async fn model(expected_resources: bool, resource_id: Remembered) -> Server {
    Server::listen(move |req| {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.body["stream"], true);
        private(&req.body.to_string());
        let messages = req.body["messages"].as_array().unwrap();
        if messages.iter().any(|part| part["role"] == "system" && part["content"]
            .as_str().is_some_and(|text| text.contains("You are the independent approval reviewer"))) {
            let decision = json!({"outcome":"deny","risk":"high","authorization":"unknown",
                "rationale":REVIEWER_ONLY}).to_string();
            let chunk = json!({"id":"fixture-automatic-review","object":"chat.completion.chunk","created":1,
                "model":"fixture","choices":[{"index":0,"delta":{"role":"assistant",
                "content":decision},"finish_reason":"stop"}]});
            return Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"));
        }
        assert!(!req.body.to_string().contains(REVIEWER_ONLY), "reviewer prose leaked to executing model");
        // World-state facts can follow the user's message or the tool output
        // as a system item. Route only the fixture's exact conversation prompts.
        let last = messages.iter().rev()
            .find(|part| matches!(part["role"].as_str(), Some("user" | "tool")));
        let prompt = messages.iter().rev().find(|part| part["role"] == "user")
            .and_then(|part| part["content"].as_str()).unwrap_or_default();
        if !matches!(prompt, "list-deny" | "list-allow" | "read-deny" | "read-allow"
            | "forged" | "wrong-server" | "raw-uri" | "stale" | "unavailable" | "auto-deny")
        {
            let chunk = json!({"id":"fixture-metadata","object":"chat.completion.chunk","created":1,"model":"fixture",
                "choices":[{"index":0,"delta":{"role":"assistant","content":"Resource fixture"},"finish_reason":"stop"}]});
            return Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"));
        }
        let last = last.expect("ordinary tool turn has a user or tool message");
        if prompt == "stale" {
            if NATIVE_COMMAND_AVAILABLE {
                let restored = messages.iter().find(|m| m["role"] == "tool"
                    && m["tool_call_id"] == "provider-auto-deny").expect("cold request must replay the paired refusal");
                assert_auto_denial(restored["content"].as_str().unwrap());
            }
            let human = messages.iter().find(|m| m["role"] == "tool"
                && m["tool_call_id"] == "provider-list-deny").expect("cold request retained original ForceAsk Call");
            let output: Value = serde_json::from_str(human["content"].as_str().unwrap()).unwrap();
            assert_eq!(output["started"], false);
            assert_eq!(output["error"]["approval_requirement"], "explicit_human");
        }
        // Only a later model tool message may carry this text, never a new
        // user message or elevated host instructions.
        assert!(messages.iter().filter(|m| m["role"] != "tool")
            .all(|m| !m.to_string().contains(CONTENT)));
        let (delta, finish) = if last["role"] == "tool" {
            assert_eq!(last["tool_call_id"], format!("provider-{prompt}"));
            if prompt == "list-allow" {
                let output: Value = serde_json::from_str(last["content"].as_str().unwrap()).unwrap();
                let entries = output["resources"].as_array().unwrap();
                assert_eq!(entries.len(), 2);
                let selected = entries.iter().find(|entry| entry["name"] == NAME).unwrap();
                let id = selected["id"].as_str().unwrap();
                assert_eq!(id.len(), 34);
                assert!(id.starts_with("r_") && id.as_bytes()[2..].iter().all(|byte|
                    byte.is_ascii_digit() || matches!(*byte, b'a'..=b'f')));
                assert_ne!(id, FORGED);
                *resource_id.lock().unwrap() = Some(id.into());
            }
            if prompt == "auto-deny" {
                assert_auto_denial(last["content"].as_str().unwrap());
            }
            if matches!(prompt, "list-deny" | "read-deny") {
                let output: Value = serde_json::from_str(last["content"].as_str().unwrap()).unwrap();
                assert_eq!(output["started"], false);
                assert_eq!(output["error"]["reason"], "Denied");
                assert_eq!(output["error"]["source"], "user");
                assert_eq!(output["error"]["approval_requirement"], "explicit_human");
            }
            if prompt == "read-allow" {
                assert!(last["content"].as_str().unwrap().contains(CONTENT));
            } else {
                assert!(!last["content"].as_str().unwrap().contains(CONTENT));
            }
            (json!({"role":"assistant","content":"Synthetic model consumed the native tool output."}), "stop")
        } else {
            assert_eq!(last["role"], "user");
            let tools = req.body["tools"].as_array().unwrap();
            assert_eq!(tools.iter().filter(|item| item["function"]["name"] == DISPATCH).count(), 1);
            let published = http::published_mcp_catalog(messages);
            for spec in [LIST, READ] {
                assert!(tools.iter().all(|item| item["function"]["name"] != spec),
                    "fixed dispatcher, not directly callable MCP resource operations");
                if expected_resources {
                    let schema = &published[spec];
                    assert_eq!(schema["additionalProperties"], false);
                    assert_eq!(schema["properties"]["server"]["enum"], json!([SERVER]));
                    assert!(schema["properties"].get("uri").is_none());
                } else {
                    assert!(!published.contains_key(spec), "unavailable resource facility was advertised");
                }
            }
            let (name, args) = if prompt == "auto-deny" {
                // Test what the executing model was actually told before calling.
                let visible = messages.iter().filter_map(|m| m["content"].as_str()).collect::<String>();
                assert!(visible.contains("apply_patch Delete File"));
                assert!(visible.contains("avoid force flags"));
                // No-op script even if the regression incorrectly allowed it; no file operation.
                ("run_command", json!({"command":"echo isolated-noop","sandbox_permissions":"use_additional",
                    "additional_permissions":{"network":true},"justification":"synthetic approval fixture"}))
            } else {
                let (name, args) = dynamic_arguments(prompt, &resource_id);
                (DISPATCH, json!({"tool":name,"arguments":args}))
            };
            (json!({"role":"assistant","tool_calls":[{"index":0,"id":format!("provider-{prompt}"),
                "type":"function","function":{"name":name,"arguments":args.to_string()}}]}),"tool_calls")
        };
        let chunk = json!({"id":"cba-resource-fixture","object":"chat.completion.chunk","created":1,"model":"fixture",
            "choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
        Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
    }).await
}

struct Case(PathBuf);
impl Case {
    fn new(model: &Server, mcp: &Server, resources: bool, tools: bool, network: &str) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::var_os("CLEW_MCP_QA_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        assert!(
            base.is_absolute(),
            "fixture path must be isolated and absolute"
        );
        let root = base.join(format!(
            "cba-mcp-resources-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let home = root.join("home/.clew");
        fs::create_dir_all(&home).unwrap();
        fs::create_dir(root.join("repo")).unwrap();
        fs::create_dir(root.join("temp")).unwrap();
        fs::write(home.join("config.json"), json!({
            "permissions":{"mode":"auto","network":network,"include_temp":false},
            "mcp":{"servers":{(SERVER):{"enabled":true,"transport":"streamable_http","url":mcp.url("/mcp"),
                "allow_resources":resources,"enabled_tools":if tools { vec!["lookup"] } else { vec![] }}}},
            "models":{"default_profile":"fixture",
                "services":{"fixture":{"base_url":model.url("/v1"),"auth":{"type":"none"}}},
                "profiles":{"fixture":{"service":"fixture","model":"fixture","protocol":"chat_completions",
                    "context_window_tokens":65536,"max_output_tokens":1024,
                    "output_reserve_tokens":1024,"compact_threshold_tokens":40960,
                    "connect_timeout_seconds":2,"wait_notice_seconds":1,"read_timeout_seconds":8,
                    "request_deadline_seconds":12
                }}}
        }).to_string()).unwrap();
        Self(root.canonicalize().unwrap())
    }

    fn process(&self, resume: Option<&str>) -> Process {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_clew"));
        let home = self.0.join("home");
        let temp = self.0.join("temp");
        let repo = self.0.join("repo");
        cmd.env_clear()
            .env("CLEW_LANG", "en")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join("no-global-git-config"))
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .args(["app-server", "--stdio"])
            .current_dir(&repo)
            .stderr(Stdio::null())
            .kill_on_drop(true);
        for key in [
            "HOME",
            "USERPROFILE",
            "XDG_DATA_HOME",
            "XDG_CONFIG_HOME",
            "LOCALAPPDATA",
            "APPDATA",
        ] {
            cmd.env(key, &home);
        }
        for key in ["TMPDIR", "TEMP", "TMP"] {
            cmd.env(key, &temp);
        }
        if let Some(id) = resume {
            cmd.args(["--resume", id]);
        } else {
            cmd.arg("--repo").arg(repo);
        }
        #[cfg(windows)]
        if let Some(dir) = std::env::var_os("SystemRoot") {
            cmd.env("SystemRoot", dir);
        }
        cmd
    }

    fn history(&self, thread: &str) -> Vec<Value> {
        let name = format!("{thread}.jsonl");
        let found: Vec<_> = fs::read_dir(self.0.join("home/.clew/threads"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path().join(&name))
            .filter(|p| p.is_file())
            .collect();
        assert_eq!(found.len(), 1, "resume must use original local history");
        let raw = fs::read_to_string(&found[0]).unwrap();
        private(&raw);
        raw.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn bounded<T>(label: &str, operation: impl Future<Output = T>) -> T {
    timeout(WAIT, operation)
        .await
        .unwrap_or_else(|_| panic!("fixture deadline: {label}"))
}

async fn connect(case: &Case, resume: Option<&str>) -> Client {
    let client = Client::spawn(case.process(resume), 48).unwrap();
    let hello = bounded(
        "actual desktop-shaped hello",
        client.request(Command::HelloIdentity { version: VERSION }),
    )
    .await
    .unwrap();
    assert_eq!(hello["repo"], case.0.join("repo").to_str().unwrap());
    assert_eq!(hello["thread"], json!(resume));
    assert!(hello["restored"].is_null());
    client
}

async fn start(client: &Client, prompt: &str) {
    let result = bounded(
        "start",
        client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: format!("fixture-{prompt}"),
            text: prompt.to_owned(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(result["accepted"], true);
}

async fn ask(client: &mut Client, tool: &str, args: Value) -> Value {
    let request = bounded("actual manual approval", async {
        loop {
            match client.next_event().await.unwrap() {
                Frame::Approval { request } => break request,
                Frame::ApprovalFailed { .. } => panic!("approval delivery failed"),
                Frame::Event { event, .. } if event["type"] == "turn_result" => {
                    panic!("resource RPC had no human approval under Auto")
                }
                _ => {}
            }
        }
    })
    .await;
    private(&request.to_string());
    assert_eq!(request["tool"], DISPATCH);
    assert_eq!(request["arguments"], json!({"tool":tool,"arguments":args}));
    assert_eq!(
        request["scope"],
        json!({"readwrite":[],"network":true,"unrestricted":false})
    );
    assert_eq!(request["additional_permissions"], false);
    assert!(request["reason"].as_str().unwrap().contains(SERVER));
    request
}

async fn decision(client: &Client, asker: &Value, decision: HumanDecision) {
    bounded(
        "separate human decision",
        client.request(Command::Approval {
            request_id: asker["request_id"].as_u64().unwrap(),
            decision,
        }),
    )
    .await
    .unwrap();
}

async fn terminal(client: &mut Client) -> bool {
    bounded("paired tool outcome and normal turn terminal", async {
        let mut outputs = Vec::new();
        loop {
            match client.next_event().await.expect("no terminal frame") {
                Frame::Event { event, .. } => {
                    private(&event.to_string());
                    if event["type"] == "tool_output" {
                        outputs.push(event["is_error"].as_bool().unwrap());
                    }
                    if event["type"] == "turn_result" {
                        assert_eq!(event["outcome"], "completed");
                        assert_eq!(outputs.len(), 1, "one Output per original Call");
                        break outputs[0];
                    }
                }
                Frame::Approval { .. } => {
                    panic!("unexpected second approval or forged target asked")
                }
                Frame::ApprovalInvalidated { .. } => panic!("unexpected approval withdrawal"),
                Frame::ApprovalFailed { .. } => panic!("failed approval event"),
                Frame::Response { .. } => panic!("client handles response correlation"),
            }
        }
    })
    .await
}

async fn close(client: Client) {
    assert_eq!(
        bounded("normal close", client.request(Command::Close))
            .await
            .unwrap()["closed"],
        true
    );
    bounded("sidecar reaped", client.close()).await.unwrap();
}

fn assert_pair(log: &[Value], thread: &str, request: &Value, prompt: &str, error: bool) {
    let (batch, call) = log
        .iter()
        .find_map(|row| {
            (row["event"] == "function_call_batch").then_some(())?;
            let c = row["calls"]
                .as_array()?
                .iter()
                .find(|call| call["provider_call_id"] == format!("provider-{prompt}"))?;
            Some((row, c))
        })
        .expect("missing durable Call with exact wire ID");
    assert_eq!(batch["thread_id"], thread);
    assert_eq!(batch["turn_id"], request["turn"]);
    assert_eq!(call["call_id"], request["call"]);
    assert_eq!(call["tool_name"], request["tool"]);
    assert_eq!(
        serde_json::from_str::<Value>(call["arguments"].as_str().unwrap()).unwrap(),
        request["arguments"]
    );
    let outputs: Vec<_> = log
        .iter()
        .filter(|row| {
            row["event"] == "function_call_output"
                && row["session_id"] == batch["session_id"]
                && row["call_id"] == call["call_id"]
        })
        .collect();
    assert_eq!(outputs.len(), 1);
    let out = outputs[0];
    assert_eq!(out["is_error"], error);
    assert_eq!(out["turn_id"], batch["turn_id"]);
    assert_eq!(out["step_id"], batch["step_id"]);
    assert!(out["sequence"].as_u64().unwrap() > batch["sequence"].as_u64().unwrap());
}

#[tokio::test]
async fn resource_only_service_uses_real_ask_and_owner_bound_handles_through_model_and_history() {
    let fake_url_target =
        Server::listen(|_| Reply::status("400 Bad Request", "must never open resource links"))
            .await;
    let service = peer(fake_url_target.url(&format!("/{URI_MARKER}")), true, false).await;
    let reference = Remembered::default();
    let model_peer = model(true, reference.clone()).await;
    let case = Case::new(&model_peer, &service, true, false, "allow");
    let mut client = connect(&case, None).await;
    assert_eq!(service.accepted(), 0, "idle/open app server is passive");

    if NATIVE_COMMAND_AVAILABLE {
        start(&client, "auto-deny").await;
        assert!(terminal(&mut client).await);
    }
    start(&client, "list-deny").await;
    let denied_list = ask(&mut client, LIST, json!({"server":SERVER})).await;
    assert_eq!(count(&service, "initialize"), 1);
    assert_eq!(
        count(&service, "tools/list"),
        0,
        "resources-only does not fake tool discovery"
    );
    assert_eq!(
        count(&service, "resources/list"),
        0,
        "initialize or model sampling must not list resources"
    );
    decision(&client, &denied_list, HumanDecision::Deny).await;
    assert!(terminal(&mut client).await);
    assert_eq!(count(&service, "resources/list"), 0);

    start(&client, "list-allow").await;
    let allowed_list = ask(&mut client, LIST, json!({"server":SERVER})).await;
    decision(&client, &allowed_list, HumanDecision::Once).await;
    assert!(!terminal(&mut client).await);
    let resource_id = reference
        .lock()
        .unwrap()
        .clone()
        .expect("real model consumed the listing");
    assert_eq!(
        count(&service, "resources/list"),
        2,
        "bounded list follows actual cursor on the same connection"
    );
    assert_eq!(count(&service, "resources/read"), 0);

    let args = json!({"server":SERVER,"resource_id":resource_id});
    start(&client, "read-deny").await;
    let denied_read = ask(&mut client, READ, args.clone()).await;
    decision(&client, &denied_read, HumanDecision::Deny).await;
    assert!(terminal(&mut client).await);
    assert_eq!(count(&service, "resources/read"), 0);

    start(&client, "read-allow").await;
    let allowed_read = ask(&mut client, READ, args).await;
    assert_eq!(count(&service, "resources/read"), 0);
    decision(&client, &allowed_read, HumanDecision::Once).await;
    assert!(!terminal(&mut client).await);
    assert_eq!(count(&service, "resources/read"), 1);
    for prompt in ["forged", "wrong-server", "raw-uri"] {
        start(&client, prompt).await;
        assert!(terminal(&mut client).await);
    }
    assert_eq!(count(&service, "resources/read"), 1);
    let thread = allowed_read["thread_id"].as_str().unwrap();
    close(client).await;
    assert_eq!(
        service
            .requests()
            .iter()
            .filter(|r| r.method == "DELETE")
            .count(),
        1
    );

    let mut resumed = connect(&case, Some(thread)).await;
    assert_eq!(
        count(&service, "initialize"),
        1,
        "history viewing cannot discover"
    );
    start(&resumed, "stale").await;
    assert!(terminal(&mut resumed).await);
    assert_eq!(count(&service, "initialize"), 2);
    assert_eq!(
        count(&service, "resources/list"),
        2,
        "restoring cannot list again"
    );
    assert_eq!(
        count(&service, "resources/read"),
        1,
        "a historical handle or read cannot be replayed"
    );
    close(resumed).await;
    assert_eq!(
        service
            .requests()
            .iter()
            .filter(|r| r.method == "DELETE")
            .count(),
        2
    );
    assert_eq!(
        fake_url_target.accepted(),
        0,
        "the resource URI is never opened by the host"
    );

    let log = case.history(thread);
    if NATIVE_COMMAND_AVAILABLE {
        let saved_review = log
            .iter()
            .find(|row| {
                row["event"] == "function_call_output" && row["approval"]["source"] == "automatic"
            })
            .expect("durable review receipt must remain present");
        assert_eq!(saved_review["is_error"], true);
        assert_eq!(saved_review["approval"]["start_admitted"], false);
        assert_eq!(saved_review["approval"]["rationale"], REVIEWER_ONLY);
        assert_auto_denial(saved_review["content"].as_str().unwrap());
    }
    for (ask, prompt, error) in [
        (&denied_list, "list-deny", true),
        (&allowed_list, "list-allow", false),
        (&denied_read, "read-deny", true),
        (&allowed_read, "read-allow", false),
    ] {
        assert_pair(&log, thread, ask, prompt, error);
    }
}

#[tokio::test]
async fn resource_tools_are_absent_without_explicit_opt_in_advertisement_or_network() {
    for (resource_permission, resource_capability, ordinary_tools, network) in [
        (false, true, true, "allow"),
        (true, false, true, "allow"),
        (true, true, false, "deny"),
    ] {
        let uri = format!("file:///{URI_MARKER}");
        let service = peer(uri, resource_capability, ordinary_tools).await;
        let model_peer = model(false, Remembered::default()).await;
        let case = Case::new(
            &model_peer,
            &service,
            resource_permission,
            ordinary_tools,
            network,
        );
        let mut client = connect(&case, None).await;
        start(&client, "unavailable").await;
        assert!(terminal(&mut client).await);
        close(client).await;
        assert_eq!(count(&service, "resources/list"), 0);
        assert_eq!(count(&service, "resources/read"), 0);
        if network == "deny" {
            assert_eq!(service.accepted(), 0);
        } else {
            assert_eq!(
                count(&service, "tools/list"),
                1,
                "ordinary configured tool still discovered"
            );
        }
    }
}
