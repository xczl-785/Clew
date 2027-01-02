//! Default production app-server with a loopback model and MCP directory.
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
    process::Stdio,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{process::Command as Process, time::timeout};

const TARGET: &str = "mcp__fixture__target_z";
const KEYWORD: &str = "mcp__fixture__ambient_waves";
const MARKER: &str = "synthetic MCP discovery exercise";

fn rpc(req: &Request, result: Value) -> Reply {
    Reply::json(json!({"jsonrpc":"2.0","id":req.body["id"],"result":result}))
}

fn response(protocol: &str, step: usize, call: Option<(&str, Value)>) -> Reply {
    if protocol == "responses" {
        let item = match call {
            Some((name, args)) => json!({"type":"function_call","id":format!("item-{step}"),
                "call_id":format!("call-{step}"),"name":name,"arguments":args.to_string()}),
            None => json!({"type":"message","id":format!("item-{step}"),"role":"assistant",
                "content":[{"type":"output_text","text":"Fixture complete."}]}),
        };
        let event = json!({"type":"response.completed","response":{"id":format!("response-{step}"),
            "status":"completed","output":[item]}});
        return Reply::sse(format!("data: {event}\n\n"));
    }
    let (delta, finish) = match call {
        Some((name, args)) => (
            json!({"role":"assistant","tool_calls":[{"index":0,"type":"function",
            "id":format!("call-{step}"),"function":{"name":name,"arguments":args.to_string()}}]}),
            "tool_calls",
        ),
        None => (
            json!({"role":"assistant","content":"Fixture complete."}),
            "stop",
        ),
    };
    let chunk = json!({"id":format!("response-{step}"),"model":"fixture-model",
        "object":"chat.completion.chunk","created":1,"choices":[{"index":0,"delta":delta,"finish_reason":finish}]});
    Reply::sse(format!("data: {chunk}\n\ndata: [DONE]\n\n"))
}

async fn exercise(protocol: &'static str, count: usize) {
    let mut names: Vec<_> = (0..count - 2).map(|i| format!("related_{i:03}")).collect();
    names.extend(["target_z".to_owned(), "ambient_waves".to_owned()]);
    let tools: Vec<_> = names.iter().map(|name| {
        let description = if name == "ambient_waves" {
            "Inspect a soundwave oscillator".to_owned()
        } else if name == "target_z" {
            "Search for the expected exact item".to_owned()
        } else {
            format!("Very relevant description mentioning mcp__fixture__target_z target_z {}", "neutral ".repeat(90))
        };
        json!({"name":name,"description":description,"inputSchema":{"type":"object","properties":{},
            "additionalProperties":false},"annotations":{"readOnlyHint":true}})
    }).collect();
    if count > 64 {
        assert!(serde_json::to_vec(&tools).unwrap().len() > 64 * 1024);
    }
    let server = Server::listen(move |req| {
        if req.method == "DELETE" {
            return Reply::status("204 No Content", "");
        }
        if req.method == "GET" {
            return Reply::status("405 Method Not Allowed", "");
        }
        match req.body["method"].as_str().unwrap() {
            "initialize" => rpc(
                req,
                json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},
                "serverInfo":{"name":"Large fixture","version":"1"}}),
            )
            .with_header("Mcp-Session-Id", "private-test-handle"),
            "notifications/initialized" => Reply::status("202 Accepted", ""),
            "tools/list" => rpc(req, json!({"tools":tools})),
            "tools/call" => {
                assert_eq!(req.body["params"]["name"], "target_z");
                rpc(
                    req,
                    json!({"content":[{"type":"text","text":"EXACT_TARGET_EXECUTED"}]}),
                )
            }
            other => panic!("unexpected method {other}"),
        }
    })
    .await;
    let samples = Arc::new(AtomicUsize::new(0));
    let fold = count > 6;
    let not_loaded = format!("mcp__fixture__related_{:03}", (count - 3).min(4));
    let model = Server::listen({
        let samples = samples.clone();
        let not_loaded = not_loaded.clone();
        move |req| {
            if req.body["stream"] != true || !req.body.to_string().contains(MARKER) {
                return response(protocol, 700, None);
            }
            let step = samples.fetch_add(1, Ordering::Relaxed);
            let model_text = req.body.to_string();
            let specs = req.body["tools"].as_array().unwrap();
            let offered = |name: &str| {
                specs
                    .iter()
                    .filter(|spec| spec["name"] == name || spec["function"]["name"] == name)
                    .count()
            };
            assert!(offered("read_file") == 1, "core tool lost");
            assert_eq!(offered("tool_search"), usize::from(fold));
            assert!(!model_text.contains("private-test-handle"));
            let dispatch = |alias| {
                if protocol == "responses" {
                    (alias, json!({}))
                } else {
                    ("call_mcp_tool", json!({"tool":alias,"arguments":{}}))
                }
            };
            let call = if !fold {
                match step {
                    0 => {
                        assert!(
                            model_text.contains(&not_loaded),
                            "small catalog must be directly visible"
                        );
                        Some(dispatch(TARGET))
                    }
                    1 => {
                        assert!(model_text.contains("EXACT_TARGET_EXECUTED"));
                        None
                    }
                    _ => panic!("unexpected small catalog iteration {step}"),
                }
            } else {
                if step <= 3 {
                    assert!(
                        !model_text.contains(&not_loaded),
                        "undeclared full catalog leaked"
                    );
                }
                match step {
                    0 => {
                        assert!(!model_text.contains(TARGET));
                        assert!(model_text.contains("MCP service directory changes"));
                        Some(("tool_search", json!({"query":TARGET})))
                    }
                    1 => {
                        assert!(model_text.contains(TARGET));
                        let canonical = req.body[if protocol == "responses" {
                            "input"
                        } else {
                            "messages"
                        }]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find_map(|msg| {
                            let payload = if protocol == "responses" {
                                &msg["output"]
                            } else {
                                &msg["content"]
                            };
                            let parsed: Value = serde_json::from_str(payload.as_str()?).ok()?;
                            parsed
                                .get("matches")?
                                .as_array()?
                                .first()?
                                .get("tool")?
                                .as_str()
                                .map(str::to_owned)
                        })
                        .unwrap();
                        assert_eq!(canonical, TARGET);
                        Some(("tool_search", json!({"query":"soundwave oscillator"})))
                    }
                    2 => {
                        assert!(model_text.contains(KEYWORD));
                        assert!(model_text.contains(TARGET));
                        assert_eq!(offered(TARGET), usize::from(protocol == "responses"));
                        assert_eq!(offered(KEYWORD), usize::from(protocol == "responses"));
                        Some(("tool_search", json!({"query":TARGET})))
                    }
                    3 => {
                        assert_eq!(offered(TARGET), usize::from(protocol == "responses"));
                        assert_eq!(offered(KEYWORD), usize::from(protocol == "responses"));
                        // A model guessing an admitted but not loaded raw alias
                        // cannot bypass the actual request's declaration gate.
                        Some((not_loaded.as_str(), json!({})))
                    }
                    4 => Some(dispatch(TARGET)),
                    5 => {
                        assert!(model_text.contains("EXACT_TARGET_EXECUTED"));
                        None
                    }
                    _ => panic!("unexpected deferred catalog iteration {step}"),
                }
            };
            response(protocol, step, call)
        }
    })
    .await;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    for dir in ["home/.clew", "repo", "temp"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let config = root.join("home/.clew/config.json");
    fs::write(&config, json!({
        "permissions":{"mode":"ask","include_temp":false},
        "mcp":{"servers":{"fixture":{"enabled":true,"transport":"streamable_http",
            "trust_read_only_hints":true,"url":server.url("/mcp")}}},
        "models":{"default_profile":"fixture",
            "services":{"fixture":{"backend":"custom","base_url":model.url("/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":protocol,
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960}}}
    }).to_string()).unwrap();
    let mut client = fresh_client(&root);
    timeout(Duration::from_secs(15), async {
        client
            .request(Command::Hello { version: VERSION })
            .await
            .unwrap();
        client
            .request(Command::Start {
                desktop_user: false,
                skills: vec![],
                input_id: "discovery".into(),
                text: MARKER.into(),
            })
            .await
            .unwrap();
        loop {
            if let Frame::Event { event, .. } = client.next_event().await.unwrap()
                && event["type"] == "turn_result"
            {
                assert_eq!(event["outcome"], "completed", "{protocol} {count}: {event}");
                break;
            }
        }
        client.close().await.unwrap();
    })
    .await
    .unwrap();
    let _ = model.requests();
    assert_eq!(samples.load(Ordering::Relaxed), if fold { 6 } else { 2 });
    assert_eq!(
        server
            .requests()
            .iter()
            .filter(|request| request.body["method"] == "tools/call")
            .count(),
        1
    );
}

fn fresh_client(root: &std::path::Path) -> Client {
    let mut proc = Process::new(env!("CARGO_BIN_EXE_clew"));
    proc.args(["app-server", "--stdio", "--repo"])
        .arg(root.join("repo"))
        .arg("--config")
        .arg(root.join("home/.clew/config.json"))
        .current_dir(root.join("repo"))
        .env("HOME", root.join("home"))
        .env("USERPROFILE", root.join("home"))
        .env("LOCALAPPDATA", root.join("home"))
        .env("XDG_DATA_HOME", root.join("home"))
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("TMPDIR", root.join("temp"))
        .env("CLEW_LANG", "en")
        .stderr(Stdio::null())
        .kill_on_drop(true);
    Client::spawn(proc, 256).unwrap()
}

#[tokio::test]
async fn production_stdio_plugin_inspection_and_one_time_repair_approval() {
    for approve in [false, true] {
        plugin_repair(approve).await;
    }
}

async fn plugin_repair(approve: bool) {
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    for dir in ["home/.clew", "repo", "temp"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let app = clew::local_data_root::LocalDataRoot::new(root.join("home/.clew"));
    let builtin = clew::plugins::by_id("context7").unwrap();
    let directory = builtin.directory(&app);
    let samples = Arc::new(AtomicUsize::new(0));
    let model = Server::listen({
        let samples = samples.clone();
        move |req| {
            let protocol = "chat_completions";
            if req.body["stream"] != true || !req.body.to_string().contains(MARKER) {
                return response(protocol, 700, None);
            }
            let step = samples.fetch_add(1, Ordering::Relaxed);
            let tools = req.body["tools"].as_array().unwrap();
            assert_eq!(tools.iter().filter(|tool| tool["function"]["name"]=="manage_plugins").count(),1);
            let messages = req.body["messages"].as_array().unwrap();
            let outputs: Vec<Value> = messages.iter().filter(|m| m["role"]=="tool")
                .map(|m|serde_json::from_str(m["content"].as_str().unwrap()).unwrap()).collect();
            let request = match step {
                0 => Some(json!({"action":"inspect","plugin_id":"context7"})),
                1 => {
                    let status = &outputs[0];
                    assert_eq!(status["plugin"]["enabled"],false);
                    assert_eq!(status["plugin"]["installed"],true);
                    Some(json!({"action":"repair","plugin_id":"context7","revision":status["revision"]}))
                }
                2 => {
                    if approve {
                        assert_eq!(outputs[1]["plugin"]["enabled"],false);
                        assert_eq!(outputs[1]["plugin"]["plugin_id"],"context7");
                    } else {
                        assert_eq!(outputs[1]["started"],false);
                    }
                    None
                }
                _ => panic!("unexpected plugin call"),
            };
            response(protocol,step,request.map(|args|("manage_plugins",args)))
        }
    }).await;
    fs::write(app.config_path(), json!({
        "permissions":{"mode":"ask","include_temp":false},
        "plugins":{"installed":{"context7":{"enabled":false}}},
        "models":{"default_profile":"fixture",
            "services":{"fixture":{"backend":"custom","base_url":model.url("/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":"chat_completions",
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960}}}
    }).to_string()).unwrap();
    let mut client = fresh_client(&root);
    timeout(Duration::from_secs(30), async {
        client
            .request(Command::Hello { version: VERSION })
            .await
            .unwrap();
        client
            .request(Command::Start {
                desktop_user: false,
                skills: vec![],
                input_id: "repair".into(),
                text: MARKER.into(),
            })
            .await
            .unwrap();
        let mut approvals = 0;
        loop {
            match client.next_event().await.unwrap() {
                Frame::Approval { request } => {
                    assert!(request.to_string().contains("manage_plugins"));
                    assert!(request.to_string().contains("context7"));
                    assert!(!directory.join("plugin.json").exists());
                    assert_eq!(approvals, 0);
                    let decision = if approve {
                        HumanDecision::Once
                    } else {
                        HumanDecision::Deny
                    };
                    approvals += 1;
                    client
                        .request(Command::Approval {
                            request_id: request["request_id"].as_u64().unwrap(),
                            decision,
                        })
                        .await
                        .unwrap();
                }
                Frame::Event { event, .. } if event["type"] == "turn_result" => {
                    assert_eq!(event["outcome"], "completed", "{event}");
                    break;
                }
                _ => {}
            }
        }
        assert_eq!(approvals, 1);
        client.close().await.unwrap();
    })
    .await
    .unwrap();
    assert_eq!(samples.load(Ordering::Relaxed), 3);
    assert_eq!(builtin.skill_present(&app), approve);
    assert_eq!(builtin.mcp_present(&app), approve);
}

#[tokio::test]
async fn production_stdio_direct_and_deferred_catalogs() {
    for protocol in ["chat_completions", "responses"] {
        exercise(protocol, 6).await;
        exercise(protocol, 7).await;
        exercise(protocol, 110).await;
    }
}

#[tokio::test]
async fn cold_resume_restores_unchanged_loaded_mcp_tools_and_skips_revoked_or_drifted() {
    changed_catalog_between_turns(true).await;
}

#[tokio::test]
async fn live_turn_retires_revoked_tools_and_can_search_updated_definitions_again() {
    changed_catalog_between_turns(false).await;
}

async fn changed_catalog_between_turns(cold_resume: bool) {
    use std::sync::atomic::AtomicBool;

    const KEEP: &str = "mcp__fixture__keep_me";
    const REVOKE: &str = "mcp__fixture__revoke_me";
    const DRIFT: &str = "mcp__fixture__drift_me";
    const TURN1_PROMPT: &str = "cold-resume-turn-1";
    const TURN2_PROMPT: &str = "cold-resume-turn-2";

    let drifted = Arc::new(AtomicBool::new(false));
    let mcp_server = Server::listen({
        let drifted = drifted.clone();
        move |req| {
            if req.method == "DELETE" {
                return Reply::status("204 No Content", "");
            }
            if req.method == "GET" {
                return Reply::status("405 Method Not Allowed", "");
            }
            match req.body["method"].as_str().unwrap() {
                "initialize" => rpc(
                    req,
                    json!({
                        "protocolVersion": "2025-11-25",
                        "capabilities": {"tools": {}},
                        "serverInfo": {"name": "Resume fixture", "version": "1"}
                    }),
                ),
                "notifications/initialized" => Reply::status("202 Accepted", ""),
                "tools/list" => {
                    let drift_desc = if drifted.load(Ordering::SeqCst) {
                        "Drifted description after server update"
                    } else {
                        "Original drift tool description"
                    };
                    let mut tools = vec![
                        json!({
                            "name": "keep_me",
                            "description": "Stable read tool",
                            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
                            "annotations": {"readOnlyHint": true}
                        }),
                        json!({
                            "name": "revoke_me",
                            "description": "Tool to be revoked before resume",
                            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
                            "annotations": {"readOnlyHint": true}
                        }),
                        json!({
                            "name": "drift_me",
                            "description": drift_desc,
                            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
                            "annotations": {"readOnlyHint": true}
                        }),
                    ];
                    for i in 0..6 {
                        tools.push(json!({
                            "name": format!("filler_{i:02}"),
                            "description": format!("Filler tool {i}"),
                            "inputSchema": {"type": "object", "properties": {}, "additionalProperties": false},
                            "annotations": {"readOnlyHint": true}
                        }));
                    }
                    rpc(req, json!({"tools": tools}))
                }
                "tools/call" => {
                    assert_eq!(req.body["params"]["name"], "keep_me");
                    rpc(
                        req,
                        json!({"content": [{"type": "text", "text": "KEEP_ME_EXECUTED"}]}),
                    )
                }
                other => panic!("unexpected method {other}"),
            }
        }
    })
    .await;

    let phase = Arc::new(AtomicUsize::new(1));
    let turn1_step = Arc::new(AtomicUsize::new(0));
    let turn2_step = Arc::new(AtomicUsize::new(0));
    let model = Server::listen({
        let phase = phase.clone();
        let turn1_step = turn1_step.clone();
        let turn2_step = turn2_step.clone();
        move |req| {
            let body_text = req.body.to_string();
            if req.body["stream"] != true
                || (!body_text.contains(TURN1_PROMPT) && !body_text.contains(TURN2_PROMPT))
            {
                return response("chat_completions", 900, None);
            }
            if phase.load(Ordering::SeqCst) == 1 {
                let step = turn1_step.fetch_add(1, Ordering::SeqCst);
                let call = match step {
                    0 => Some(("tool_search", json!({"query": KEEP, "limit": 1}))),
                    1 => Some(("tool_search", json!({"query": REVOKE, "limit": 1}))),
                    2 => Some(("tool_search", json!({"query": DRIFT, "limit": 1}))),
                    3 => {
                        assert!(body_text.contains(KEEP));
                        assert!(body_text.contains(REVOKE));
                        assert!(body_text.contains(DRIFT));
                        None
                    }
                    _ => panic!("unexpected turn 1 step {step}"),
                };
                return response("chat_completions", step, call);
            }

            let step = turn2_step.fetch_add(1, Ordering::SeqCst);
            let messages = req.body["messages"].as_array().unwrap();
            let call = match step {
                0 => {
                    // Find the latest WorldState MCP catalog delta emitted on resume:
                    // keep_me was restored so it must NOT be removed, while revoke_me and
                    // drift_me must be removed from the active tool catalog.
                    let last_catalog_delta = messages
                        .iter()
                        .rev()
                        .filter_map(|m| m["content"].as_str())
                        .find(|text| text.contains("removed"))
                        .expect("expected catalog delta removing revoked/drifted tools");
                    assert!(
                        !last_catalog_delta.contains(KEEP),
                        "restored keep_me must not be removed: {last_catalog_delta}"
                    );
                    assert!(
                        last_catalog_delta.contains(REVOKE),
                        "revoked tool must be removed: {last_catalog_delta}"
                    );
                    assert!(
                        last_catalog_delta.contains(DRIFT),
                        "drifted tool must be removed: {last_catalog_delta}"
                    );
                    // Invoke keep_me directly WITHOUT calling tool_search again!
                    Some(("call_mcp_tool", json!({"tool": KEEP, "arguments": {}})))
                }
                1 => {
                    assert!(body_text.contains("KEEP_ME_EXECUTED"));
                    // Revoked tool must be rejected by the host.
                    Some(("call_mcp_tool", json!({"tool": REVOKE, "arguments": {}})))
                }
                2 => {
                    let last_tool_msg =
                        messages.iter().rev().find(|m| m["role"] == "tool").unwrap()["content"]
                            .as_str()
                            .unwrap();
                    assert!(
                        last_tool_msg.contains("error"),
                        "revoked tool must fail: {last_tool_msg}"
                    );
                    // Schema-changed tool must not have been restored and must fail.
                    Some(("call_mcp_tool", json!({"tool": DRIFT, "arguments": {}})))
                }
                3 => {
                    let last_tool_msg =
                        messages.iter().rev().find(|m| m["role"] == "tool").unwrap()["content"]
                            .as_str()
                            .unwrap();
                    assert!(
                        last_tool_msg.contains("error"),
                        "drifted tool must fail: {last_tool_msg}"
                    );
                    Some(("tool_search", json!({"query": DRIFT, "limit": 1})))
                }
                4 => {
                    let result = messages.iter().rev().find(|m| m["role"] == "tool").unwrap();
                    assert!(
                        result["content"].as_str().unwrap().contains("loaded"),
                        "{result}"
                    );
                    assert!(body_text.contains("Drifted description after server update"));
                    None
                }
                _ => panic!("unexpected turn 2 step {step}"),
            };
            response("chat_completions", 100 + step, call)
        }
    })
    .await;

    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().canonicalize().unwrap();
    for dir in ["home/.clew", "repo", "temp"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let config_path = root.join("home/.clew/config.json");
    let write_config = |denied: Vec<&str>| {
        fs::write(
            &config_path,
            json!({
                "permissions": {"mode": "ask", "include_temp": false},
                "mcp": {"servers": {"fixture": {
                    "enabled": true,
                    "transport": "streamable_http",
                    "url": mcp_server.url("/mcp"),
                    "trust_read_only_hints": true,
                    "denied_tools": denied
                }}},
                "models": {
                    "default_profile": "fixture",
                    "services": {"fixture": {"backend": "custom", "base_url": model.url("/v1"), "auth": {"type": "none"}}},
                    "profiles": {"fixture": {
                        "service": "fixture",
                        "model": "fixture-model",
                        "protocol": "chat_completions",
                        "context_window_tokens": 65536,
                        "max_output_tokens": 1024,
                        "output_reserve_tokens": 1024,
                        "compact_threshold_tokens": 40960
                    }}
                }
            })
            .to_string(),
        )
        .unwrap();
    };
    write_config(vec![]);

    let spawn_client = |resume_thread: Option<&str>| {
        let mut proc = Process::new(env!("CARGO_BIN_EXE_clew"));
        proc.args(["app-server", "--stdio"]);
        if let Some(thread_id) = resume_thread {
            proc.args(["--resume", thread_id]);
        } else {
            proc.arg("--repo").arg(root.join("repo"));
        }
        proc.arg("--config")
            .arg(&config_path)
            .current_dir(root.join("repo"))
            .env("HOME", root.join("home"))
            .env("USERPROFILE", root.join("home"))
            .env("LOCALAPPDATA", root.join("home"))
            .env("XDG_DATA_HOME", root.join("home"))
            .env("NO_PROXY", "127.0.0.1")
            .env("no_proxy", "127.0.0.1")
            .env("TMPDIR", root.join("temp"))
            .env("CLEW_LANG", "en")
            .stderr(Stdio::null())
            .kill_on_drop(true);
        Client::spawn(proc, 256).unwrap()
    };

    // Search and load keep_me, revoke_me and drift_me.
    let mut client1 = spawn_client(None);
    timeout(Duration::from_secs(15), async {
        client1
            .request(Command::Hello { version: VERSION })
            .await
            .unwrap();
        client1
            .request(Command::Start {
                desktop_user: false,
                skills: vec![],
                input_id: "turn-1".into(),
                text: TURN1_PROMPT.into(),
            })
            .await
            .unwrap();
        loop {
            if let Frame::Event { event, .. } = client1.next_event().await.unwrap()
                && event["type"] == "turn_result"
            {
                assert_eq!(event["outcome"], "completed", "{event}");
                break;
            }
        }
    })
    .await
    .unwrap();

    let thread_id = fs::read_dir(root.join("home/.clew/threads"))
        .unwrap()
        .flatten()
        .flat_map(|repo_dir| fs::read_dir(repo_dir.path()).ok().into_iter().flatten())
        .flatten()
        .find_map(|entry| {
            let path = entry.path();
            (path.extension().and_then(|e| e.to_str()) == Some("jsonl"))
                .then(|| path.file_stem().unwrap().to_str().unwrap().to_owned())
        })
        .expect("persisted thread jsonl");

    // Mutate config (revoke revoke_me) and MCP server (drift drift_me schema/description)
    // before either reusing the active session or resuming in a new process.
    let client2 = if cold_resume {
        client1.close().await.unwrap();
        None
    } else {
        Some(client1)
    };
    write_config(vec!["revoke_me"]);
    drifted.store(true, Ordering::SeqCst);
    phase.store(2, Ordering::SeqCst);

    timeout(Duration::from_secs(15), async {
        let mut client2 = match client2 {
            Some(client) => client,
            None => {
                let client = spawn_client(Some(&thread_id));
                client
                    .request(Command::Hello { version: VERSION })
                    .await
                    .unwrap();
                client
            }
        };
        client2
            .request(Command::Start {
                desktop_user: false,
                skills: vec![],
                input_id: "turn-2".into(),
                text: TURN2_PROMPT.into(),
            })
            .await
            .unwrap();
        loop {
            if let Frame::Event { event, .. } = client2.next_event().await.unwrap()
                && event["type"] == "turn_result"
            {
                assert_eq!(event["outcome"], "completed", "{event}");
                break;
            }
        }
        client2.close().await.unwrap();
    })
    .await
    .unwrap();

    assert_eq!(turn1_step.load(Ordering::SeqCst), 4);
    assert_eq!(turn2_step.load(Ordering::SeqCst), 5);
    let calls: Vec<_> = mcp_server
        .requests()
        .into_iter()
        .filter(|req| req.body["method"] == "tools/call")
        .map(|req| req.body["params"]["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(calls, vec!["keep_me"]);
}
