//! Black-box W1 proof: real Clew app-server, real host admission and storage,
//! one synthetic model and one synthetic MCP Streamable HTTP loopback peer.
//! Run with CLEW_MCP_QA_TMPDIR pointing to a disposable fixture directory.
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
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{process::Command as Process, time::timeout};

const WIRE: &str = "2025-11-25";
const SESSION_CANARY: &str = "private-mcp-session-fixture-4d1";
const SERVICE_ERROR_CANARY: &str = "fixture transport diagnostic must stay private";
const TOOL: &str = "mcp__fixture__lookup";
const DISPATCH: &str = "call_mcp_tool";
const HIDDEN_TOOL: &str = "mcp__fixture__unselected";
const OUTPUT: &str = "W1_MCP_CALL_CONSUMED_BY_REAL_MODEL_REQUEST";
const DONE: &str = "Fixture turn finished";
const RESUME_ONLY: &str = "W1 resume: see the available tool without invoking it";

#[derive(Clone, Copy)]
enum Behavior {
    Ok,
    BusinessError,
    Paged,
    Disconnect,
    Unauthorized,
    Hold,
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": { "query": { "type": "string" } },
        "required": ["query"],
        "additionalProperties": false,
    })
}

fn definition(name: &str, input_schema: &Value) -> Value {
    json!({
        "name": name, "description": "Find a synthetic lookup value",
        "inputSchema": input_schema, "annotations": {"openWorldHint": true,"readOnlyHint":true}
    })
}

fn rpc(request: &Request, result: Value) -> Reply {
    Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":result}))
}

async fn mcp(behavior: Behavior) -> Server {
    mcp_with_schema(behavior, schema()).await
}

async fn mcp_with_schema(behavior: Behavior, input_schema: Value) -> Server {
    Server::listen(move |req| {
        assert_eq!(req.path, "/mcp");
        if req.method == "DELETE" {
            assert_mcp_session(req);
            return Reply::status("204 No Content", "");
        }
        if req.method == "GET" {
            return Reply::status("405 Method Not Allowed", "");
        }
        assert_eq!(req.method, "POST");
        assert_eq!(req.body["jsonrpc"], "2.0");
        let method = req.body["method"].as_str().unwrap();
        if method != "initialize" {
            assert_mcp_session(req);
        }
        match method {
            "initialize" => {
                assert_eq!(req.body["params"]["protocolVersion"], WIRE);
                assert!(!req.headers.contains_key("mcp-session-id"));
                rpc(req, json!({
                    "protocolVersion": WIRE,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "Clew synthetic MCP fixture", "version": "1"}
                }))
                .with_header("Mcp-Session-Id", SESSION_CANARY)
            }
            "notifications/initialized" | "notifications/cancelled" => {
                assert!(req.body.get("id").is_none());
                Reply::status("202 Accepted", "")
            }
            "tools/list" if req.body["params"]["cursor"].is_null() => {
                rpc(req, json!({"tools":[definition("unselected", &schema())],"nextCursor":"fixture-page-2"}))
            }
            "tools/list" => {
                assert_eq!(req.body["params"]["cursor"], "fixture-page-2");
                rpc(req, json!({"tools":[definition("lookup", &input_schema)]}))
            }
            "tools/call" => {
                assert_eq!(req.body["params"]["name"], "lookup", "unselected alias dispatched");
                assert!(req.body["params"]["arguments"]["query"].is_string());
                match behavior {
                    Behavior::Ok => rpc(req, json!({"content":[{"type":"text","text":OUTPUT}],"structuredContent":{"receipt":OUTPUT},"isError":false})),
                    Behavior::Paged if req.body["params"]["arguments"]["query"] == "small-page" => {
                        rpc(req, json!({"structuredContent":{"items":["first","small-result","last"],"nextCursor":"small-next"}}))
                    }
                    Behavior::Paged if req.body["params"]["arguments"]["query"] == "wire-too-large" => {
                        rpc(req, json!({"structuredContent":{"items":["z".repeat(16 * 1024 * 1024 + 1)]}}))
                    }
                    Behavior::Paged => {
                        let pad = "界".repeat(18000);
                        rpc(req, json!({
                            "structuredContent":{"items":["first",format!("{pad}MIDDLE_OF_OVERSIZED_PAGE{pad}"),"last"],"nextCursor":"page-next"},
                            "content":[{"type":"resource","resource":{"uri":"file:///PRIVATE_OVERFLOW_URI","mimeType":"text/plain","text":"allowed embedded text","_meta":{"credential":"PRIVATE_OVERFLOW_METADATA"}}}]
                        }))
                    }
                    Behavior::BusinessError => rpc(req, json!({"content":[{"type":"text","text":"synthetic business rejection"}],"isError":true})),
                    Behavior::Disconnect => Reply::Disconnect,
                    Behavior::Unauthorized => Reply::status("401 Unauthorized", SERVICE_ERROR_CANARY),
                    Behavior::Hold => Reply::Hold,
                }
            }
            _ => Reply::status("400 Bad Request", SERVICE_ERROR_CANARY),
        }
    })
    .await
}

fn assert_mcp_session(req: &Request) {
    assert_eq!(req.headers["mcp-session-id"], SESSION_CANARY);
    assert_eq!(req.headers["mcp-protocol-version"], WIRE);
}

fn mcp_posts(server: &Server) -> Vec<Value> {
    server
        .requests()
        .into_iter()
        .filter(|r| r.method == "POST")
        .map(|r| r.body)
        .collect()
}
fn calls(server: &Server) -> Vec<Value> {
    mcp_posts(server)
        .into_iter()
        .filter(|r| r["method"] == "tools/call")
        .collect()
}
fn starts(server: &Server) -> usize {
    mcp_posts(server)
        .iter()
        .filter(|r| r["method"] == "initialize")
        .count()
}

async fn model(expected: Option<&'static str>, invoke: &'static str) -> Server {
    model_with_schema(expected, invoke, schema()).await
}

async fn model_with_schema(
    expected: Option<&'static str>,
    invoke: &'static str,
    input_schema: Value,
) -> Server {
    Server::listen(move |req| {
        assert_eq!(req.method, "POST");
        assert_eq!(req.path, "/v1/chat/completions");
        assert_eq!(req.body["stream"], true, "real Clew default streaming shape");
        let messages = req.body["messages"].as_array().unwrap();
        let for_tool = messages.iter().rev().find(|m| m["role"] != "system").is_some_and(|m| m["role"] == "tool");
        let names: Vec<_> = req.body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|item| item["function"]["name"].as_str())
            .collect();
        // Custom Chat keeps a fixed top-level dispatcher. Exact MCP targets
        // and their original schemas are incremental host World State data.
        assert_eq!(names.iter().filter(|name| **name == DISPATCH).count(), 1);
        assert!(!names.iter().any(|name| name.starts_with("mcp__")));
        let mut published = std::collections::BTreeMap::new();
        for message in messages {
            if message["role"] != "system" { continue; }
            let Some(content) = message["content"].as_str() else { continue; };
            if !content.starts_with("Host MCP catalog update.") { continue; }
            let delta: Value = serde_json::from_str(content.split_once('\n').unwrap().1).unwrap();
            for removed in delta["removed"].as_array().unwrap() {
                published.remove(removed.as_str().unwrap());
            }
            for item in delta["added_or_changed"].as_array().unwrap() {
                published.insert(item["name"].as_str().unwrap().to_owned(), item["parameters"].clone());
            }
        }
        match expected {
            Some(alias) if !for_tool => {
                assert_eq!(published.len(), 1, "exact selected MCP target in host World State");
                assert_eq!(published.get(alias), Some(&input_schema), "original schema survives dispatcher projection");
            }
            Some(alias) => assert!(published.keys().all(|name| name == alias), "retired catalog may disappear but cannot gain unselected aliases"),
            None => assert!(published.is_empty(), "denied/disabled target is not published"),
        }
        let user = messages.iter().rev().find(|m| m["role"] == "user").unwrap();
        let prompt = user["content"].as_str().unwrap();
        let (delta, finish) = if for_tool || prompt == RESUME_ONLY {
            (json!({"role":"assistant","content":DONE}), "stop")
        } else {
            (
                json!({"role":"assistant","tool_calls":[{
                    "index":0,"id":format!("provider-{prompt}"),"type":"function",
                    "function":{"name":DISPATCH,"arguments":json!({"tool":invoke,"arguments":{"query":prompt}}).to_string()}
                }]}),
                "tool_calls",
            )
        };
        let chunk = json!({
            "id":"fixture-model", "object":"chat.completion.chunk","created":1,
            "model":"fixture", "choices":[{"index":0,"delta":delta,"finish_reason":finish}]
        });
        Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
    })
    .await
}

struct Case {
    root: PathBuf,
}

impl Case {
    fn new(model: &Server, mcp: &Server, enabled: bool, network: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let base = std::env::var_os("CLEW_MCP_QA_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        assert!(base.is_absolute());
        let root = base.join(format!(
            "cba-mcp-http-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed),
        ));
        let home = root.join("home");
        fs::create_dir_all(home.join(".clew")).unwrap();
        fs::create_dir(root.join("repo")).unwrap();
        fs::create_dir(root.join("temp")).unwrap();
        fs::write(
            home.join(".clew/config.json"),
            json!({
                "permissions":{"mode":"ask","network":network,"include_temp":false},
                "mcp":{"servers":{"fixture":{
                    "enabled":enabled,"transport":"streamable_http","url":mcp.url("/mcp"),
                    "enabled_tools":["lookup"]
                }}},
                "models":{"default_profile":"fixture",
                    "services":{"fixture":{"base_url":model.url("/v1"),"auth":{"type":"none"}}},
                    "profiles":{"fixture":{
                        "service":"fixture","model":"fixture","protocol":"chat_completions",
                        "context_window_tokens":65536,"max_output_tokens":1024,
                        "output_reserve_tokens":1024,"compact_threshold_tokens":40960,
                        "connect_timeout_seconds":2,"wait_notice_seconds":1,
                        "read_timeout_seconds":8,"request_deadline_seconds":12
                    }}
                }
            })
            .to_string(),
        )
        .unwrap();
        Self {
            root: root.canonicalize().unwrap(),
        }
    }

    fn process(&self, resume: Option<&str>) -> Process {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_clew"));
        let home = self.root.join("home");
        let temp = self.root.join("temp");
        let repo = self.root.join("repo");
        cmd.env_clear()
            .env("CLEW_LANG", "en")
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("XDG_DATA_HOME", &home)
            .env("XDG_CONFIG_HOME", &home)
            .env("LOCALAPPDATA", &home)
            .env("APPDATA", &home)
            .env("TMPDIR", &temp)
            .env("TEMP", &temp)
            .env("TMP", &temp)
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", home.join("no-global-git-config"))
            .args(["app-server", "--stdio"])
            .current_dir(&repo)
            .stderr(Stdio::null())
            .kill_on_drop(true);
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

    fn transcript(&self, thread: &str) -> Vec<Value> {
        let target = format!("{thread}.jsonl");
        let root = self.root.join("home/.clew/threads");
        let paths: Vec<_> = fs::read_dir(root)
            .unwrap()
            .flatten()
            .map(|e| e.path().join(&target))
            .filter(|p| p.is_file())
            .collect();
        assert_eq!(
            paths.len(),
            1,
            "original thread must have exactly one durable log"
        );
        let raw = fs::read_to_string(&paths[0]).unwrap();
        assert_private(&raw);
        raw.lines()
            .map(|row| serde_json::from_str(row).unwrap())
            .collect()
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn assert_private(body: &str) {
    assert!(!body.contains(SESSION_CANARY) && !body.contains(SERVICE_ERROR_CANARY));
}

async fn bounded<T>(description: &str, duration: Duration, future: impl Future<Output = T>) -> T {
    timeout(duration, future)
        .await
        .unwrap_or_else(|_| panic!("fixture deadline: {description}"))
}
const QUICK: Duration = Duration::from_secs(9);

async fn connect(case: &Case, resume: Option<&str>) -> Client {
    let client = Client::spawn(case.process(resume), 48).unwrap();
    let hello = bounded(
        "desktop-style hello_identity",
        QUICK,
        client.request(Command::HelloIdentity { version: VERSION }),
    )
    .await
    .unwrap();
    assert_eq!(hello["version"], VERSION);
    assert_eq!(hello["repo"], case.root.join("repo").to_str().unwrap());
    assert_eq!(hello["thread"], json!(resume));
    assert!(
        hello["restored"].is_null(),
        "renderer uses independent read history"
    );
    client
}
async fn start(client: &Client, prompt: &str) {
    let accepted = bounded(
        "start command",
        QUICK,
        client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: format!("fixture-input-{prompt}"),
            text: prompt.to_owned(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(accepted["accepted"], true);
}
async fn close(client: Client) {
    assert_eq!(
        bounded("close command", QUICK, client.request(Command::Close))
            .await
            .unwrap()["closed"],
        true
    );
    bounded("normal process exit", QUICK, client.close())
        .await
        .unwrap();
}
async fn approved_frame(client: &mut Client) -> Value {
    bounded("real manual approval", QUICK, async {
        loop {
            match client
                .next_event()
                .await
                .unwrap_or_else(|| panic!("EOF before real Ask"))
            {
                Frame::Approval { request } => return request,
                Frame::ApprovalFailed { reason, .. } => {
                    panic!("real Ask couldn't be delivered: {reason}")
                }
                Frame::Event { event, .. } if event["type"] == "turn_result" => {
                    panic!("Clew should Ask before execution under global Auto: {event}")
                }
                _ => {}
            }
        }
    })
    .await
}
async fn decide(client: &Client, request: &Value, decision: HumanDecision) {
    bounded(
        "real manual decision",
        QUICK,
        client.request(Command::Approval {
            request_id: request["request_id"].as_u64().unwrap(),
            decision,
        }),
    )
    .await
    .unwrap();
}
async fn terminal(client: &mut Client, budget: Duration) -> Vec<Value> {
    bounded("real terminal and tool facts", budget, async {
        let mut events = Vec::new();
        loop {
            match client.next_event().await.expect("EOF before turn_result") {
                Frame::Event { seq, event } => {
                    assert_private(&event.to_string());
                    let done = event["type"] == "turn_result";
                    if seq > 0 {
                        events.push(event);
                    }
                    if done {
                        return events;
                    }
                }
                Frame::Approval { request } => panic!("unexpected approval: {request}"),
                Frame::ApprovalInvalidated { request_id } => {
                    panic!("unexpected approval withdrawal: {request_id}")
                }
                Frame::ApprovalFailed { reason, .. } => {
                    panic!("approval transport failed: {reason}")
                }
                Frame::Response { .. } => panic!("the client should correlate responses"),
            }
        }
    })
    .await
}
fn tool_reply(model: &Server, prompt: &str) -> Value {
    let request = model
        .requests()
        .into_iter()
        .find(|r| {
            let messages = r.body["messages"].as_array().unwrap();
            messages
                .iter()
                .rev()
                .find(|m| m["role"] != "system")
                .is_some_and(|m| m["role"] == "tool")
                && messages
                    .iter()
                    .rev()
                    .find(|m| m["role"] == "user")
                    .is_some_and(|u| u["content"] == prompt)
        })
        .expect("turn never consumed its tool output in the second real model request");
    assert_private(&request.body.to_string());
    let item = request.body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "tool")
        .unwrap()
        .clone();
    assert_eq!(item["tool_call_id"], format!("provider-{prompt}"));
    item
}
fn pair(log: &[Value], thread: &str, request: &Value, prompt: &str, is_error: bool) {
    let (batch, call) = log
        .iter()
        .find_map(|row| {
            (row["event"] == "function_call_batch").then_some(())?;
            row["calls"]
                .as_array()?
                .iter()
                .find(|c| c["provider_call_id"] == format!("provider-{prompt}"))
                .map(|c| (row, c))
        })
        .expect("no durable Call for exact model tool_call_id");
    assert_eq!(batch["thread_id"], thread);
    assert_eq!(batch["turn_id"], request["turn"]);
    assert_eq!(call["call_id"], request["call"]);
    assert_eq!(call["tool_name"], DISPATCH);
    assert_eq!(
        serde_json::from_str::<Value>(call["arguments"].as_str().unwrap()).unwrap(),
        json!({"tool":TOOL,"arguments":{"query":prompt}})
    );
    let outputs: Vec<_> = log
        .iter()
        .filter(|out| out["event"] == "function_call_output" && out["call_id"] == call["call_id"])
        .collect();
    assert_eq!(
        outputs.len(),
        1,
        "must have one durable Output per original Call"
    );
    let output = outputs[0];
    assert_eq!(output["thread_id"], thread);
    assert_eq!(output["session_id"], batch["session_id"]);
    assert_eq!(output["turn_id"], batch["turn_id"]);
    assert_eq!(output["step_id"], batch["step_id"]);
    assert!(output["sequence"].as_u64() > batch["sequence"].as_u64());
    assert_eq!(output["is_error"], is_error);
    if !is_error {
        assert!(output["content"].as_str().unwrap().contains(OUTPUT));
    }
}
fn check_ask(req: &Value, prompt: &str) {
    assert_private(&req.to_string());
    assert_eq!(req["tool"], DISPATCH);
    assert_eq!(
        req["arguments"],
        json!({"tool":TOOL,"arguments":{"query":prompt}})
    );
    let reason = req["reason"].as_str().unwrap();
    assert!(reason.contains("fixture") && reason.contains("lookup"));
    assert!(
        !reason.contains("127.0.0.1"),
        "approval names the host-bound MCP identities, not its URL"
    );
    assert_eq!(req["scope"]["network"], true);
    assert_eq!(req["scope"]["unrestricted"], false);
    assert!(req["thread_id"].as_str().is_some() && req["turn"].as_u64().is_some());
}

#[tokio::test]
async fn http_mcp_discovery_manual_approval_and_history_with_shell_network_denied() {
    let peer = mcp(Behavior::Ok).await;
    let provider = model(Some(TOOL), TOOL).await;
    let case = Case::new(&provider, &peer, true, "deny");
    let mut client = connect(&case, None).await;
    assert_eq!(
        peer.accepted(),
        0,
        "opening an idle app-server must not discover remote tools"
    );

    assert!(client.request(Command::McpPublishedTools).await.is_err());
    assert_eq!(peer.accepted(), 0, "publication read cannot discover MCP");
    start(&client, "allow").await;
    let a = approved_frame(&mut client).await;
    let before = peer.requests().len();
    assert_eq!(
        client.request(Command::McpPublishedTools).await.unwrap()["tools"],
        json!([TOOL])
    );
    assert_eq!(
        peer.requests().len(),
        before,
        "active publication read makes no network request"
    );
    check_ask(&a, "allow");
    let thread = a["thread_id"].as_str().unwrap();
    let handshake = mcp_posts(&peer);
    assert_eq!(
        handshake
            .iter()
            .map(|r| r["method"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/list"
        ]
    );
    assert_eq!(handshake[3]["params"]["cursor"], "fixture-page-2");
    assert_eq!(
        calls(&peer).len(),
        0,
        "an open-world tool cannot call before a real host decision"
    );

    decide(&client, &a, HumanDecision::Once).await;
    let events = terminal(&mut client, QUICK).await;
    assert_eq!(events.last().unwrap()["outcome"], "completed");
    assert_eq!(calls(&peer).len(), 1);
    assert_eq!(
        calls(&peer)[0]["params"]["arguments"],
        json!({"query":"allow"})
    );
    assert!(
        tool_reply(&provider, "allow")["content"]
            .as_str()
            .unwrap()
            .contains(OUTPUT)
    );

    let before = peer.requests().len();
    assert_eq!(
        client.request(Command::McpPublishedTools).await.unwrap()["tools"],
        json!([TOOL])
    );
    assert_eq!(
        peer.requests().len(),
        before,
        "idle publication read makes no network request"
    );
    start(&client, "deny").await;
    let b = approved_frame(&mut client).await;
    assert_eq!(b["thread_id"], thread);
    assert_ne!(b["turn"], a["turn"]);
    assert_ne!(b["request_id"], a["request_id"]);
    check_ask(&b, "deny");
    assert_eq!(calls(&peer).len(), 1);
    let stale = bounded(
        "stale approval rejected",
        QUICK,
        client.request(Command::Approval {
            request_id: a["request_id"].as_u64().unwrap(),
            decision: HumanDecision::Once,
        }),
    )
    .await;
    assert!(stale.is_err());
    assert_eq!(calls(&peer).len(), 1);
    decide(&client, &b, HumanDecision::Deny).await;
    assert_eq!(
        terminal(&mut client, QUICK).await.last().unwrap()["outcome"],
        "completed"
    );
    assert_eq!(
        calls(&peer).len(),
        1,
        "rejected approval must not touch the MCP server"
    );
    assert!(
        !tool_reply(&provider, "deny")["content"]
            .as_str()
            .unwrap()
            .contains(OUTPUT)
    );
    assert_eq!(
        starts(&peer),
        1,
        "discovery does not repeat each model request or turn"
    );
    close(client).await;
    assert_eq!(
        peer.requests()
            .iter()
            .filter(|r| r.method == "DELETE")
            .count(),
        1,
        "normal close must reclaim the negotiated MCP session"
    );
    let log = case.transcript(thread);
    pair(&log, thread, &a, "allow", false);
    pair(&log, thread, &b, "deny", true);
    let mut resumed = connect(&case, Some(thread)).await;
    assert_eq!(
        starts(&peer),
        1,
        "reading/restoring old history must not open MCP"
    );
    start(&resumed, RESUME_ONLY).await;
    assert_eq!(
        terminal(&mut resumed, QUICK).await.last().unwrap()["outcome"],
        "completed"
    );
    assert_eq!(
        starts(&peer),
        2,
        "resumed root's first actual turn discovers with its own lifetime"
    );
    assert_eq!(
        calls(&peer).len(),
        1,
        "resuming never re-executes the historical call"
    );
    close(resumed).await;
    assert_eq!(
        peer.requests()
            .iter()
            .filter(|r| r.method == "DELETE")
            .count(),
        2
    );
    for captured in provider.requests() {
        assert_private(&captured.body.to_string());
        assert!(!captured.body.to_string().contains(&peer.url("/mcp")));
    }
    assert!(
        case.transcript(thread)
            .iter()
            .any(|r| r["content"] == RESUME_ONLY)
    );
    assert!(
        !peer.requests().iter().any(|r| r.method == "GET"),
        "W1 does not open a standalone GET stream"
    );
}

#[tokio::test]
async fn http_mcp_pattern_is_preserved_and_checked_before_approval() {
    let mut patterned = schema();
    patterned["properties"]["query"]["pattern"] = json!("^[a-zA-Z0-9_-]+$");
    let peer = mcp_with_schema(Behavior::Ok, patterned.clone()).await;
    let provider = model_with_schema(Some(TOOL), TOOL, patterned).await;
    let case = Case::new(&provider, &peer, true, "allow");
    let mut client = connect(&case, None).await;

    start(&client, "invalid query").await;
    let invalid = terminal(&mut client, QUICK).await;
    assert!(
        invalid
            .iter()
            .any(|event| event["type"] == "tool_output" && event["is_error"] == true),
        "a non-matching argument must produce a local tool error without approval"
    );
    assert!(calls(&peer).is_empty());

    start(&client, "valid_query-2").await;
    let ask = approved_frame(&mut client).await;
    check_ask(&ask, "valid_query-2");
    assert!(
        calls(&peer).is_empty(),
        "matching arguments still require approval"
    );
    decide(&client, &ask, HumanDecision::Once).await;
    assert_eq!(
        terminal(&mut client, QUICK).await.last().unwrap()["outcome"],
        "completed"
    );
    let recorded_calls = calls(&peer);
    assert_eq!(recorded_calls.len(), 1);
    assert_eq!(
        recorded_calls[0]["params"]["arguments"],
        json!({"query":"valid_query-2"})
    );
    assert_eq!(
        starts(&peer),
        1,
        "both calls use the same discovered snapshot"
    );
    assert!(
        tool_reply(&provider, "valid_query-2")["content"]
            .as_str()
            .unwrap()
            .contains(OUTPUT)
    );
    close(client).await;
}

#[tokio::test]
async fn disabled_server_and_unknown_alias_are_non_executing_with_shell_network_denied() {
    for (enabled, network, expected, invoked) in [
        (false, "deny", None, TOOL),
        (true, "deny", Some(TOOL), HIDDEN_TOOL),
    ] {
        let peer = mcp(Behavior::Ok).await;
        let provider = model(expected, invoked).await;
        let case = Case::new(&provider, &peer, enabled, network);
        let mut client = connect(&case, None).await;
        start(&client, "not-selected").await;
        let events = terminal(&mut client, QUICK).await;
        assert!(
            events
                .iter()
                .any(|e| e["type"] == "tool_output" && e["is_error"] == true)
        );
        assert!(tool_reply(&provider, "not-selected")["content"].is_string());
        assert_eq!(calls(&peer).len(), 0);
        if expected.is_none() {
            assert_eq!(
                peer.accepted(),
                0,
                "server disabled: no socket, handshake or list"
            );
        } else {
            assert_eq!(starts(&peer), 1);
        }
        close(client).await;
    }
}

#[tokio::test]
async fn business_failure_or_disconnection_never_replays_the_call() {
    for behavior in [
        Behavior::BusinessError,
        Behavior::Disconnect,
        Behavior::Unauthorized,
    ] {
        let peer = mcp(behavior).await;
        let provider = model(Some(TOOL), TOOL).await;
        let case = Case::new(&provider, &peer, true, "allow");
        let mut client = connect(&case, None).await;
        start(&client, "remote-failure").await;
        let ask = approved_frame(&mut client).await;
        check_ask(&ask, "remote-failure");
        decide(&client, &ask, HumanDecision::Once).await;
        assert!(
            terminal(&mut client, QUICK)
                .await
                .iter()
                .any(|e| e["type"] == "tool_output" && e["is_error"] == true)
        );
        let reply = tool_reply(&provider, "remote-failure");
        assert!(reply["content"].is_string());
        if matches!(behavior, Behavior::BusinessError) {
            assert!(
                reply["content"]
                    .as_str()
                    .unwrap()
                    .contains("synthetic business rejection")
            );
        }
        close(client).await;
        assert_eq!(
            calls(&peer).len(),
            1,
            "business error/transport loss must not replay an approved operation"
        );
        assert_eq!(
            starts(&peer),
            1,
            "an invocation failure cannot reopen discovery automatically"
        );
        let thread = ask["thread_id"].as_str().unwrap();
        pair(
            &case.transcript(thread),
            thread,
            &ask,
            "remote-failure",
            true,
        );
    }
}

async fn wait_for_call(peer: &Server) {
    bounded("MCP accepted genuine in-flight call", QUICK, async {
        while calls(peer).is_empty() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
}
async fn verify_held_socket_closed(peer: &Server) {
    bounded(
        "real MCP socket closed after turn/process teardown",
        QUICK,
        async {
            while peer.dropped_held() == 0 {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        },
    )
    .await;
}

#[tokio::test]
async fn cancelled_real_http_invocation_is_not_replayed_and_socket_is_reclaimed() {
    let peer = mcp(Behavior::Hold).await;
    let provider = model(Some(TOOL), TOOL).await;
    let case = Case::new(&provider, &peer, true, "allow");
    let mut client = connect(&case, None).await;
    start(&client, "cancel").await;
    let ask = approved_frame(&mut client).await;
    decide(&client, &ask, HumanDecision::Once).await;
    wait_for_call(&peer).await;
    let turn = ask["turn"].as_u64().unwrap();
    bounded(
        "interrupt existing turn",
        QUICK,
        client.request(Command::Interrupt { turn }),
    )
    .await
    .unwrap();
    assert_eq!(
        terminal(&mut client, QUICK).await.last().unwrap()["outcome"],
        "cancelled"
    );
    close(client).await;
    verify_held_socket_closed(&peer).await;
    assert_eq!(calls(&peer).len(), 1);
    assert_eq!(starts(&peer), 1);
    assert_eq!(
        provider.requests().len(),
        1,
        "cancel must not trigger another model turn"
    );
}

#[tokio::test]
async fn production_http_deadline_returns_a_tool_error_without_replay() {
    let peer = mcp(Behavior::Hold).await;
    let provider = model(Some(TOOL), TOOL).await;
    let case = Case::new(&provider, &peer, true, "allow");
    let mut client = connect(&case, None).await;
    start(&client, "timeout").await;
    let ask = approved_frame(&mut client).await;
    decide(&client, &ask, HumanDecision::Once).await;
    wait_for_call(&peer).await;
    // Deliberately wait for the unmodified production request deadline;
    // no test-only timeout, injected transport, or loopback response.
    assert!(
        terminal(&mut client, Duration::from_secs(75))
            .await
            .iter()
            .any(|e| e["type"] == "tool_output" && e["is_error"] == true)
    );
    let item = tool_reply(&provider, "timeout");
    let text = item["content"].as_str().unwrap();
    let reported: Value = serde_json::from_str(text).unwrap();
    assert_eq!(reported["error"]["code"], "McpTimeout");
    assert_eq!(reported["started"], true);
    assert_eq!(reported["result_unconfirmed"], true);
    close(client).await;
    verify_held_socket_closed(&peer).await;
    assert_eq!(calls(&peer).len(), 1);
    assert_eq!(starts(&peer), 1);
}

const READ_MCP_OUTPUT: &str = "read_mcp_output";
const MID_PAGE: &str = "MIDDLE_OF_OVERSIZED_PAGE";

async fn overflow_model() -> Server {
    Server::listen(|req| {
        let messages = req.body["messages"].as_array().unwrap();
        let last_user = messages.iter().rposition(|row| row["role"] == "user").unwrap();
        let prompt = messages[last_user]["content"].as_str().unwrap();
        let tool_results: Vec<Value> = messages[last_user..]
            .iter()
            .filter(|row| row["role"] == "tool")
            .map(|row| serde_json::from_str(row["content"].as_str().unwrap()).unwrap())
            .collect();
        let installed = |name| {
            req.body["tools"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["function"]["name"] == name)
        };
        let call = |name: &str, arguments: Value| {
            (json!({"role":"assistant","tool_calls":[{
                "index":0,"id":format!("fixture-{prompt}-{}", tool_results.len()),"type":"function",
                "function":{"name":name,"arguments":arguments.to_string()}
            }]}), "tool_calls")
        };
        let done = || (json!({"role":"assistant","content":DONE}), "stop");
        let (delta, finish) = match (prompt, tool_results.as_slice()) {
            ("small-page" | "oversized-page" | "wire-too-large", []) => {
                if installed(TOOL) {
                    call(TOOL, json!({"query":prompt}))
                } else {
                    assert!(installed(DISPATCH));
                    call(DISPATCH, json!({"tool":TOOL,"arguments":{"query":prompt}}))
                }
            }
            ("small-page", [result]) => {
                assert_eq!(result["structuredContent"]["items"][1], "small-result");
                assert!(result.get("path").is_none() && result.get("truncated").is_none());
                done()
            }
            ("oversized-page", [preview]) => {
                assert!(installed(READ_MCP_OUTPUT), "the model must receive the host reader");
                assert_eq!(preview["truncated"], true);
                assert!(preview["originalBytes"].as_u64().unwrap() > 100_000);
                assert!(preview.to_string().len() <= 2048);
                assert!(preview["preview"].as_str().unwrap().contains("page-next"));
                assert!(!preview["preview"].as_str().unwrap().contains(MID_PAGE));
                let path = preview["path"].as_str().unwrap();
                assert!(path.starts_with("mcp-output/"));
                assert!(!preview.to_string().contains("PRIVATE_OVERFLOW"));
                call(READ_MCP_OUTPUT, json!({"path":path,"limit_bytes":128}))
            }
            ("oversized-page", [preview, first]) => {
                assert_eq!(first["path"], preview["path"]);
                assert_eq!(first["offsetBytes"], 0);
                assert!(first["nextOffsetBytes"].as_u64().unwrap() > 0);
                assert!(!first["content"].as_str().unwrap().contains("PRIVATE_OVERFLOW"));
                // Skip to the central region never sent in the head/tail preview.
                let center = preview["originalBytes"].as_u64().unwrap() / 2;
                call(READ_MCP_OUTPUT, json!({"path":preview["path"],"offset_bytes":center-256,"limit_bytes":512}))
            }
            ("oversized-page", [_, _, middle]) => {
                assert!(middle["content"].as_str().unwrap().contains(MID_PAGE));
                assert!(middle["content"].as_str().unwrap().len() <= 512);
                done()
            }
            ("wire-too-large", [error]) => {
                assert_eq!(error["error"]["code"], "McpResponseTooLarge");
                assert_eq!(error["result_unconfirmed"], true);
                assert!(error.get("path").is_none());
                done()
            }
            ("expired-reference", []) => {
                let path = messages[..last_user]
                    .iter()
                    .filter(|entry| entry["role"] == "tool")
                    .filter_map(|entry| serde_json::from_str::<Value>(entry["content"].as_str()?).ok())
                    .find_map(|value| value["path"].as_str().map(str::to_owned))
                    .expect("historical preview retains only the virtual path");
                assert!(installed(READ_MCP_OUTPUT));
                call(READ_MCP_OUTPUT, json!({"path":path}))
            }
            ("expired-reference", [result]) => {
                assert_eq!(result["error"], "McpOutputUnavailable");
                assert!(!result.to_string().contains(MID_PAGE));
                done()
            }
            _ => panic!("unexpected overflow fixture transition {prompt} / {tool_results:?}"),
        };
        let chunk = json!({"id":"spill-fixture","object":"chat.completion.chunk","created":1,
            "model":"fixture","choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
        Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
    })
    .await
}

#[tokio::test]
async fn default_app_server_retains_large_projected_mcp_page_for_local_sliced_reads() {
    let peer = mcp(Behavior::Paged).await;
    let provider = overflow_model().await;
    // Ordinary user config, including ask approval and denied shell network;
    // no temp write permission or enlarged tool-result budget granted.
    let case = Case::new(&provider, &peer, true, "deny");
    let mut client = connect(&case, None).await;
    let mut thread = String::new();
    for (idx, prompt) in ["small-page", "oversized-page", "wire-too-large"]
        .iter()
        .enumerate()
    {
        start(&client, prompt).await;
        let approval = approved_frame(&mut client).await;
        assert_eq!(calls(&peer).len(), idx, "no MCP traffic before Ask");
        thread = approval["thread_id"].as_str().unwrap().to_string();
        decide(&client, &approval, HumanDecision::Once).await;
        let events = terminal(&mut client, QUICK).await;
        assert_eq!(events.last().unwrap()["outcome"], "completed");
        assert_eq!(
            calls(&peer).len(),
            idx + 1,
            "sliced read must not rerun MCP"
        );
    }
    close(client).await;

    let transcript = case.transcript(&thread);
    let encoded = serde_json::to_string(&transcript).unwrap();
    assert!(!encoded.contains("PRIVATE_OVERFLOW_METADATA"));
    assert!(!encoded.contains("PRIVATE_OVERFLOW_URI"));
    assert!(
        encoded.contains(MID_PAGE),
        "only explicitly read bytes join ordinary History"
    );
    let tool_output_bytes: usize = transcript
        .iter()
        .filter(|row| row["event"] == "function_call_output")
        .filter_map(|row| row["content"].as_str())
        .map(str::len)
        .sum();
    assert!(
        tool_output_bytes < 8_192,
        "whole page must not enter History: {tool_output_bytes} bytes"
    );
    assert!(
        fs::read_dir(case.root.join("temp"))
            .unwrap()
            .flatten()
            .all(|entry| !entry.file_name().to_string_lossy().contains("mcp-output")),
        "no path-named output files survive owner close"
    );

    let mut resumed = connect(&case, Some(&thread)).await;
    start(&resumed, "expired-reference").await;
    let events = terminal(&mut resumed, QUICK).await;
    assert_eq!(events.last().unwrap()["outcome"], "completed");
    assert_eq!(
        calls(&peer).len(),
        3,
        "stale output ref never re-runs old MCP call"
    );
    close(resumed).await;
}
