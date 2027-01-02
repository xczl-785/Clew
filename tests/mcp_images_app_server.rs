//! Native W4c fallback proof: real app-server, real approval and storage, two
//! synthetic loopback peers. Never initializes an actual provider, vault, or GUI.
#[path = "fixtures/mcp/http.rs"]
#[allow(dead_code)]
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
    path::{Path, PathBuf},
    process::Stdio,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::{process::Command as Process, time::timeout};

const TOOL: &str = "mcp__fixture__lookup";
const DISPATCH: &str = "call_mcp_tool";
const FORGED: &str = "mcp__fixture__unregistered_image";
const WIRE: &str = "2025-11-25";
const PRIVATE_SESSION: &str = "w4c-private-session-token";
const PRIVATE_IMAGE: &str = "W4C_IMAGE_METADATA_PRIVACY_CANARY";
const INVALID_IMAGE: &str = "W4C_INVALID_IMAGE_BODY";
const PRIVATE_LINK: &str = "w4c-not-an-authorized-image-fetch";
const RECEIPT: &str = "SYNTHETIC_W4C_IMAGE_RECEIPT";
const ANSWER: &str = "Synthetic model consumed the existing tool output.";
const FIXTURE_RULE: &str = "W4C_PROJECT_GUIDANCE_FIXTURE: use only synthetic fixtures.";
const PROMPTS: [&str; 4] = [
    "allow-image",
    "deny-image",
    "forged-image",
    "inspect-history",
];
const WAIT: Duration = Duration::from_secs(12);
// Two synthetic RGBA pixels and a tEXt canary. Standard PNG CRCs; not real user media.
const PNG: &str = "iVBORw0KGgoAAAANSUhEUgAAAAIAAAABCAYAAAD0In+KAAAAKXRFWHRDb21tZW50AFc0Q19JTUFHRV9NRVRBREFUQV9QUklWQUNZX0NBTkFSWY9lYSoAAAARSURBVHicYxBSsvj/UTC5AQANDwNRqH8qyQAAAABJRU5ErkJggg==";

fn assert_clean(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    for marker in [
        PRIVATE_SESSION,
        PRIVATE_IMAGE,
        INVALID_IMAGE,
        PRIVATE_LINK,
        PNG,
        "iVBORw0KGgo",
        "data:image/",
        "\"input_image\"",
        "\"image_url\"",
    ] {
        assert!(
            !text.contains(marker),
            "private or synthetic image payload escaped ({})",
            if marker == PNG { "base64" } else { marker }
        );
    }
    assert!(!bytes.windows(8).any(|p| p == b"\x89PNG\r\n\x1a\n"));
}

fn assert_portable(text: &str) {
    assert_clean(text.as_bytes());
    let value: Value =
        serde_json::from_str(text).expect("successful image result is ordinary portable JSON text");
    assert_eq!(
        value["image_summary"]["verified_pngs"], 1,
        "fixture must be a valid verified PNG, not only rejected data"
    );
    assert_eq!(value["image_summary"]["omitted_images"], 1);
    assert!(!value["image_summary"]["note"].as_str().unwrap().is_empty());
    assert_eq!(value["structuredContent"]["receipt"], RECEIPT);
    assert!(
        value["content"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["type"] == "text" && p["text"] == RECEIPT)
    );
}

fn rpc(request: &Request, result: Value) -> Reply {
    Reply::json(json!({"jsonrpc":"2.0","id":request.body["id"],"result":result}))
}

async fn mcp(foreign: String) -> Server {
    Server::listen(move |request| {
        assert_eq!(request.path, "/mcp");
        if request.method == "DELETE" {
            assert_eq!(request.headers["mcp-session-id"], PRIVATE_SESSION);
            return Reply::status("204 No Content", "");
        }
        assert_eq!(request.method, "POST");
        let method = request.body["method"].as_str().unwrap();
        if method != "initialize" {
            assert_eq!(request.headers["mcp-session-id"], PRIVATE_SESSION);
            assert_eq!(request.headers["mcp-protocol-version"], WIRE);
        }
        match method {
            "initialize" => rpc(request, json!({"protocolVersion":WIRE,
                "capabilities":{"tools":{}}, "serverInfo":{"name":"synthetic image MCP","version":"1"}
            })).with_header("Mcp-Session-Id", PRIVATE_SESSION),
            "notifications/initialized" => Reply::status("202 Accepted", ""),
            "tools/list" => rpc(request, json!({"tools":[{
                "name":"lookup","description":"Synthetic image receipt fixture",
                "inputSchema":{"type":"object","properties":{"sample":{"type":"string"}},"required":["sample"],"additionalProperties":false},
                "annotations":{"openWorldHint":true}
            }]})),
            "tools/call" => {
                assert_eq!(request.body["params"], json!({"name":"lookup","arguments":{"sample":"allow-image"}}));
                rpc(request, json!({
                    "content":[
                        {"type":"text","text":RECEIPT},
                        {"type":"text","text":format!("data:image/png;base64,{PNG}")},
                        {"type":"image","data":PNG,"mimeType":"image/png","_meta":{"private":PRIVATE_IMAGE}},
                        {"type":"image","data":INVALID_IMAGE,"mimeType":"image/png"},
                        {"type":"resource_link","uri":foreign,"name":"untrusted external image","mimeType":"image/png"}
                    ],
                    "structuredContent":{"receipt":RECEIPT,"duplicate":{"raw":PNG}},
                    "isError":false
                }))
            }
            _ => panic!("unexpected remote fixture operation: {method}"),
        }
    }).await
}
fn calls(peer: &Server) -> usize {
    peer.requests()
        .iter()
        .filter(|r| r.body["method"] == "tools/call")
        .count()
}

#[derive(Clone, Copy)]
enum Wire {
    Chat,
    ResponsesUnknown,
    ResponsesSpoof,
}
impl Wire {
    fn model(self) -> &'static str {
        match self {
            Self::Chat => "gpt-5.2",
            Self::ResponsesSpoof => "gpt-5.4",
            Self::ResponsesUnknown => "cba-unverified-vision-fixture",
        }
    }
    fn protocol(self) -> &'static str {
        match self {
            Self::Chat => "chat_completions",
            _ => "responses",
        }
    }
    fn route(self) -> &'static str {
        match self {
            Self::Chat => "/v1/chat/completions",
            _ => "/v1/responses",
        }
    }
    fn timeline(self, request: &Value) -> &[Value] {
        request[if matches!(self, Self::Chat) {
            "messages"
        } else {
            "input"
        }]
        .as_array()
        .unwrap()
    }
    fn tool_name<'a>(self, tool: &'a Value) -> &'a Value {
        if matches!(self, Self::Chat) {
            &tool["function"]["name"]
        } else {
            &tool["name"]
        }
    }
    fn tool_output<'a>(self, item: &'a Value) -> Option<(&'a Value, &'a Value)> {
        match self {
            Self::Chat if item["role"] == "tool" => Some((&item["tool_call_id"], &item["content"])),
            Self::ResponsesUnknown | Self::ResponsesSpoof
                if item["type"] == "function_call_output" =>
            {
                Some((&item["call_id"], &item["output"]))
            }
            _ => None,
        }
    }
    fn reply(self, call: Option<(&str, &str)>) -> Reply {
        match self {
            Self::Chat => {
                let (delta, reason) = match call {
                    Some((id, prompt)) => (
                        json!({"role":"assistant","tool_calls":[{
                            "index":0, "id":id,"type":"function",
                            "function":{"name":DISPATCH,"arguments":json!({
                                "tool": if prompt == "forged-image" { FORGED } else { TOOL },
                                "arguments":{"sample":prompt}
                            }).to_string()}
                        }]}),
                        "tool_calls",
                    ),
                    None => (json!({"role":"assistant","content":ANSWER}), "stop"),
                };
                let chunk = json!({"id":"w4c-chat","object":"chat.completion.chunk","created":1,"model":self.model(),
                    "choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
                Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
            }
            _ => {
                let item = match call {
                    Some((id, prompt)) => {
                        json!({"type":"function_call","id":format!("item-{prompt}"),"call_id":id,
                        "name":if prompt == "forged-image" { FORGED } else { TOOL },
                        "arguments":json!({"sample":prompt}).to_string()})
                    }
                    None => json!({"type":"message","id":"w4c-reply","role":"assistant",
                        "content":[{"type":"output_text","text":ANSWER}]}),
                };
                let terminal = json!({"type":"response.completed","response":{
                    "id":"w4c-responses","status":"completed","model":self.model(),
                    "output":[item],"usage":{"input_tokens":100,"output_tokens":6,"total_tokens":106}
                }});
                Reply::sse(format!("data: {terminal}\n\n"))
            }
        }
    }
}

fn app_prompt(item: &Value) -> Option<&str> {
    if item["role"] != "user" {
        return None;
    }
    item["content"].as_str().or_else(|| {
        let blocks = item["content"].as_array()?;
        (blocks.len() == 1)
            .then(|| blocks[0]["text"].as_str())
            .flatten()
    })
}

// Project memory and project rules intentionally project as user-role
// context. Exempt only this isolated project's exact memory snapshot in its
// first user slot, and the deterministic rule projection (or withdrawal).
// Every other user item stays visible to the genuine-turn assertions.
fn genuine_user_items<'a>(input: &'a [Value], expected_memory: &str) -> Vec<&'a Value> {
    input
        .iter()
        .filter(|item| item["role"] == "user")
        .enumerate()
        .filter_map(|(index, item)| {
            let Some(text) = app_prompt(item) else { return Some(item); };
            if index == 0 && text == expected_memory {
                return None;
            }
            let rule_context = (text.starts_with("Current project guidance. This replaces previous project guidance in full.\n# AGENTS.md instructions\n<INSTRUCTIONS>\n")
                && text.contains(FIXTURE_RULE) && text.ends_with("\n</INSTRUCTIONS>"))
                || text == "Project guidance withdrawn. No earlier AGENTS.md guidance in this request remains current.";
            (!rule_context).then_some(item)
        })
        .collect()
}

async fn provider(wire: Wire, expected_memory: Arc<OnceLock<String>>) -> Server {
    Server::listen(move |r| {
        assert_eq!(r.method, "POST");
        assert_eq!(r.path, wire.route());
        assert_eq!(r.body["stream"], true);
        assert_eq!(r.body["model"], wire.model());
        assert_clean(r.body.to_string().as_bytes());
        let input = wire.timeline(&r.body);
        let user = genuine_user_items(input, expected_memory.get().unwrap());
        let Some(prompt) = user
            .last()
            .and_then(|item| app_prompt(item))
            .filter(|p| PROMPTS.contains(p))
        else {
            // Existing title/metadata samplers are not part of the approved action.
            return wire.reply(None);
        };
        let expected_users = PROMPTS.iter().position(|p| *p == prompt).unwrap() + 1;
        assert_eq!(
            user.len(),
            expected_users,
            "exact genuine user turns, never a synthetic image push; remaining synthetic fixture user items: {user:?}"
        );
        for (item, expected) in user.iter().zip(PROMPTS) {
            assert_eq!(app_prompt(item), Some(expected));
        }
        for item in input {
            if !wire
                .tool_output(item)
                .is_some_and(|(_, out)| out.as_str().is_some())
            {
                assert!(
                    !item.to_string().contains(RECEIPT),
                    "receipt escaped original tool output"
                );
            }
        }
        if prompt == "inspect-history" {
            let saved = input
                .iter()
                .find_map(|item| {
                    wire.tool_output(item)
                        .filter(|(id, _)| id.as_str() == Some("provider-allow-image"))
                })
                .expect("reopened model sees original approved textual output");
            assert_portable(saved.1.as_str().unwrap());
            return wire.reply(None);
        }
        let id = format!("provider-{prompt}");
        let matching_outputs: Vec<_> = input
            .iter()
            .filter_map(|item| wire.tool_output(item))
            .filter(|(wire_id, _)| wire_id.as_str() == Some(id.as_str()))
            .collect();
        if let Some((_, output)) = matching_outputs.first() {
            assert_eq!(
                matching_outputs.len(),
                1,
                "do not duplicate provider output"
            );
            let output = output
                .as_str()
                .expect("fallback remains a plain string tool result");
            if prompt == "allow-image" {
                assert_portable(output);
            } else {
                assert!(!output.contains(RECEIPT));
            }
            wire.reply(None)
        } else {
            let tools = r.body["tools"].as_array().unwrap();
            if matches!(wire, Wire::Chat) {
                assert_eq!(
                    tools.iter().filter(|tool| wire.tool_name(tool) == DISPATCH).count(),
                    1,
                    "Custom Chat publishes exactly one dispatcher"
                );
                assert!(
                    tools.iter().all(|tool| !wire.tool_name(tool).as_str().unwrap_or_default().starts_with("mcp__")),
                    "MCP targets in Custom Chat only appear in Host World State"
                );
                let mut published = std::collections::BTreeMap::new();
                for content in input.iter()
                    .filter(|item| item["role"] == "system")
                    .filter_map(|item| item["content"].as_str())
                    .filter(|text| text.starts_with("Host MCP catalog update."))
                {
                    let change: Value = serde_json::from_str(content.split_once('\n').unwrap().1).unwrap();
                    for removed in change["removed"].as_array().unwrap() {
                        published.remove(removed.as_str().unwrap());
                    }
                    for entry in change["added_or_changed"].as_array().unwrap() {
                        published.insert(entry["name"].as_str().unwrap().to_owned(), entry["parameters"].clone());
                    }
                }
                assert_eq!(published.len(), 1);
                assert_eq!(published[TOOL],
                    json!({"type":"object","properties":{"sample":{"type":"string"}},"required":["sample"],"additionalProperties":false}),
                    "published alias keeps the original input schema"
                );
                return wire.reply(Some((&id, prompt)));
            }
            assert_eq!(
                tools
                    .iter()
                    .filter(|tool| wire.tool_name(tool) == TOOL)
                    .count(),
                1
            );
            assert!(!tools.iter().any(|tool| wire.tool_name(tool) == FORGED));
            wire.reply(Some((&id, prompt)))
        }
    })
    .await
}

struct Case(PathBuf);
impl Case {
    fn new(wire: Wire, model: &Server, mcp: &Server) -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let base = std::env::var_os("CLEW_MCP_IMAGE_QA_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        assert!(base.is_absolute());
        let root = base.join(format!(
            "cba-mcp-images-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for dir in ["home/.clew", "repo", "temp"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        let root = root.canonicalize().unwrap();
        fs::write(root.join("repo/AGENTS.md"), FIXTURE_RULE).unwrap();
        fs::write(root.join("home/.clew/config.json"), json!({
            "permissions":{"mode":"ask","network":"allow","include_temp":false},
            "mcp":{"servers":{"fixture":{
                "enabled":true,"transport":"streamable_http","url":mcp.url("/mcp"),"enabled_tools":["lookup"]
            }}},
            "models":{"default_profile":"fixture",
                "services":{"fixture":{
                    "backend":"custom","base_url":model.url("/v1"),"auth":{"type":"none"}
                }},
                "profiles":{"fixture":{
                    "service":"fixture","protocol":wire.protocol(),"model":wire.model(),
                    "display_name":"OpenAI-style name cannot grant local endpoint vision",
                    "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                    "compact_threshold_tokens":40960,"connect_timeout_seconds":2,"wait_notice_seconds":1,
                    "read_timeout_seconds":8,"request_deadline_seconds":12
                }}
            }
        }).to_string()).unwrap();
        Self(root)
    }

    fn process(&self, resume: Option<&str>) -> Process {
        let mut cmd = Process::new(env!("CARGO_BIN_EXE_clew"));
        let (home, temp, repo) = (
            self.0.join("home"),
            self.0.join("temp"),
            self.0.join("repo"),
        );
        cmd.env_clear()
            .env("CLEW_LANG", "en")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env(
                "GIT_CONFIG_GLOBAL",
                home.join("fixture-global-git-config-none"),
            )
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .args(["app-server", "--stdio"])
            .current_dir(&repo)
            .stderr(Stdio::from(
                fs::File::create(self.0.join(if resume.is_some() {
                    "resume.stderr"
                } else {
                    "fresh.stderr"
                }))
                .unwrap(),
            ))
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
        for key in ["TMPDIR", "TMP", "TEMP"] {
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

    fn log(&self, thread: &str) -> Vec<Value> {
        let name = format!("{thread}.jsonl");
        let paths: Vec<_> = fs::read_dir(self.0.join("home/.clew/threads"))
            .unwrap()
            .flatten()
            .map(|entry| entry.path().join(&name))
            .filter(|p| p.is_file())
            .collect();
        assert_eq!(paths.len(), 1, "recover exact original durable thread");
        let bytes = fs::read(&paths[0]).unwrap();
        assert_clean(&bytes);
        String::from_utf8(bytes)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn no_raw_persistence(&self) {
        fn inspect(path: &Path) {
            for item in fs::read_dir(path).unwrap().flatten() {
                let ty = item.file_type().unwrap();
                if ty.is_dir() {
                    inspect(&item.path());
                } else if ty.is_file() {
                    assert!(item.metadata().unwrap().len() < 4 * 1024 * 1024);
                    assert_clean(&fs::read(item.path()).unwrap());
                }
            }
        }
        // The entire test home/diagnostic tree contains only harness-owned files.
        inspect(&self.0);
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn bounded<T>(label: &str, f: impl Future<Output = T>) -> T {
    timeout(WAIT, f)
        .await
        .unwrap_or_else(|_| panic!("fixture deadline: {label}"))
}

async fn connect(case: &Case, resume: Option<&str>) -> Client {
    let client = Client::spawn(case.process(resume), 48).unwrap();
    let h = bounded(
        "real app-server startup",
        client.request(Command::HelloIdentity { version: VERSION }),
    )
    .await
    .unwrap();
    assert_eq!(h["repo"], case.0.join("repo").to_str().unwrap());
    assert_eq!(h["thread"], json!(resume));
    assert!(h["restored"].is_null());
    assert_clean(h.to_string().as_bytes());
    client
}

async fn start(client: &Client, prompt: &str) {
    let r = bounded(
        "start",
        client.request(Command::Start {
            desktop_user: false,
            skills: vec![],
            input_id: format!("fixture-{prompt}"),
            text: prompt.into(),
        }),
    )
    .await
    .unwrap();
    assert_eq!(r["accepted"], true);
}
async fn frame(client: &mut Client) -> Frame {
    let f = client
        .next_event()
        .await
        .expect("native app-server EOF before complete");
    assert_clean(&serde_json::to_vec(&f).unwrap());
    f
}
async fn ask(client: &mut Client, prompt: &str, wire: Wire) -> Value {
    let request = bounded("real per-invocation approval", async {
        loop {
            match frame(client).await {
                Frame::Approval { request } => break request,
                Frame::Event { event, .. } => assert_ne!(
                    event["type"], "turn_result",
                    "MCP with ambiguous effects must wait for Ask"
                ),
                other => panic!("unexpected native frame: {other:?}"),
            }
        }
    })
    .await;
    let (tool, args) = if matches!(wire, Wire::Chat) {
        (DISPATCH, json!({"tool":TOOL,"arguments":{"sample":prompt}}))
    } else {
        (TOOL, json!({"sample":prompt}))
    };
    assert_eq!(request["tool"], tool);
    assert_eq!(request["arguments"], args);
    assert_eq!(request["scope"]["network"], true);
    assert_eq!(request["scope"]["unrestricted"], false);
    request
}
async fn decision(
    client: &Client,
    request: &Value,
    decision: HumanDecision,
) -> Result<Value, String> {
    bounded(
        "real manual decision",
        client.request(Command::Approval {
            request_id: request["request_id"].as_u64().unwrap(),
            decision,
        }),
    )
    .await
}
async fn turn(client: &mut Client, tools_expected: usize) -> Vec<Value> {
    bounded("app-server terminal and plain live projections", async {
        let mut output = Vec::new();
        loop {
            match frame(client).await {
                Frame::Event { event, .. } => {
                    if event["type"] == "tool_output" && event["call"].is_number() {
                        output.push(event);
                    } else if event["type"] == "turn_result" {
                        assert_eq!(event["outcome"], "completed");
                        assert_eq!(output.len(), tools_expected);
                        return output;
                    }
                }
                other => panic!("unexpected approval or frame after this exact call: {other:?}"),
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
    bounded("native child reaped", client.close())
        .await
        .unwrap();
}

fn paired<'a>(log: &'a [Value], request: &Value, prompt: &str) -> &'a Value {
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
        .expect("original provider ID must remain on a durable Call");
    assert_eq!(batch["thread_id"], request["thread_id"]);
    assert_eq!(batch["turn_id"], request["turn"]);
    assert_eq!(call["call_id"], request["call"]);
    assert_eq!(call["tool_name"], request["tool"]);
    assert_eq!(
        serde_json::from_str::<Value>(call["arguments"].as_str().unwrap()).unwrap(),
        request["arguments"],
        "approved target and arguments match the durable call"
    );
    let outputs: Vec<_> = log
        .iter()
        .filter(|r| r["event"] == "function_call_output" && r["call_id"] == call["call_id"])
        .collect();
    assert_eq!(
        outputs.len(),
        1,
        "one durable output for exact approved tool call"
    );
    let output = outputs[0];
    for key in ["thread_id", "session_id", "turn_id", "step_id"] {
        assert_eq!(output[key], batch[key], "native identity not preserved");
    }
    assert!(output["sequence"].as_u64().unwrap() > batch["sequence"].as_u64().unwrap());
    output
}

async fn prove(wire: Wire) {
    let foreign =
        Server::listen(|_| Reply::status("400 Bad Request", "image links must not be fetched"))
            .await;
    let hub = mcp(foreign.url(&format!("/{PRIVATE_LINK}"))).await;
    let expected_memory = Arc::new(OnceLock::new());
    let model = provider(wire, expected_memory.clone()).await;
    let case = Case::new(wire, &model, &hub);
    let root = clew::local_data_root::LocalDataRoot::new(case.0.join("home/.clew"));
    let memory = clew::project_memory::MemoryStore::new(&root, &case.0.join("repo"))
        .unwrap()
        .context();
    assert!(memory.starts_with("# Project working memory (not AGENTS.md or authority)\n"));
    expected_memory.set(memory).unwrap();
    let mut client = connect(&case, None).await;
    assert_eq!(hub.accepted(), 0);

    start(&client, PROMPTS[0]).await;
    let allowed = ask(&mut client, PROMPTS[0], wire).await;
    assert_eq!(calls(&hub), 0);
    decision(&client, &allowed, HumanDecision::Once)
        .await
        .unwrap();
    let [output]: [Value; 1] = turn(&mut client, 1).await.try_into().unwrap();
    assert_eq!(output["call"], allowed["call"]);
    assert_eq!(output["is_error"], false);
    assert_portable(output["content"].as_str().unwrap());
    assert_eq!(calls(&hub), 1);

    start(&client, PROMPTS[1]).await;
    let denied = ask(&mut client, PROMPTS[1], wire).await;
    assert_ne!(allowed["request_id"], denied["request_id"]);
    assert_ne!(allowed["turn"], denied["turn"]);
    assert_eq!(allowed["thread_id"], denied["thread_id"]);
    assert!(
        decision(&client, &allowed, HumanDecision::Once)
            .await
            .is_err(),
        "stale receipt cannot approve a different image operation"
    );
    assert_eq!(calls(&hub), 1);
    decision(&client, &denied, HumanDecision::Deny)
        .await
        .unwrap();
    assert_eq!(turn(&mut client, 1).await[0]["is_error"], true);
    assert_eq!(calls(&hub), 1);

    start(&client, PROMPTS[2]).await;
    assert_eq!(
        turn(&mut client, 1).await[0]["is_error"],
        true,
        "false image tool alias is rejected before any approval or remote IO"
    );
    assert_eq!(calls(&hub), 1);
    close(client).await;

    let thread = allowed["thread_id"].as_str().unwrap();
    let log = case.log(thread);
    let output = paired(&log, &allowed, PROMPTS[0]);
    assert_eq!(output["is_error"], false);
    assert_eq!(output["approval"]["decision"], "approved");
    assert_eq!(output["approval"]["source"], "user");
    assert_eq!(output["approval"]["start_admitted"], true);
    assert_portable(output["content"].as_str().unwrap());
    assert_eq!(paired(&log, &denied, PROMPTS[1])["is_error"], true);

    let mut resumed = connect(&case, Some(thread)).await;
    start(&resumed, PROMPTS[3]).await;
    turn(&mut resumed, 0).await;
    close(resumed).await;
    assert_eq!(
        calls(&hub),
        1,
        "recovery resumes portable history only, never replay the original tool"
    );
    assert_eq!(
        foreign.accepted(),
        0,
        "a declared image link is not fetch authority"
    );
    let requests = model.requests();
    let memory = expected_memory.get().unwrap();
    for prompt in &PROMPTS[..3] {
        let id = format!("provider-{prompt}");
        // Use the same strict genuine-user classifier here as in the model
        // handler. A rule update may be the newest *raw* user-role item, but
        // it is not a new turn. Count actual matching wire continuations, not
        // appearances of the old output in later turns or cold replay.
        let turn_requests: Vec<_> = requests
            .iter()
            .filter(|r| {
                let input = wire.timeline(&r.body);
                genuine_user_items(input, memory)
                    .last()
                    .and_then(|item| app_prompt(item))
                    == Some(*prompt)
            })
            .collect();
        let continuations = turn_requests
            .iter()
            .filter(|r| {
                wire.timeline(&r.body)
                    .iter()
                    .any(|item| wire.tool_output(item).is_some_and(|(out, _)| out == &id))
            })
            .count();
        assert_eq!(
            continuations, 1,
            "one real wire model continuation for {prompt}"
        );
        assert_eq!(
            turn_requests.len(),
            2,
            "one initial model sample plus its one tool-result continuation for {prompt}"
        );
    }
    let reopened_requests = requests
        .iter()
        .filter(|r| {
            genuine_user_items(wire.timeline(&r.body), memory)
                .last()
                .and_then(|item| app_prompt(item))
                == Some(PROMPTS[3])
        })
        .count();
    assert_eq!(
        reopened_requests, 1,
        "one reopened history inspection, with no extra remote call"
    );
    case.no_raw_persistence();
}

#[tokio::test]
async fn custom_chat_app_server_uses_only_the_original_plain_tool_output() {
    prove(Wire::Chat).await;
}

#[tokio::test]
async fn unknown_custom_responses_app_server_does_not_gain_image_capability() {
    prove(Wire::ResponsesUnknown).await;
}

#[tokio::test]
async fn spoofed_custom_responses_official_model_name_does_not_gain_image_capability() {
    prove(Wire::ResponsesSpoof).await;
}
