//! Default production app-server with a loopback model and MCP directory.
#[path = "fixtures/mcp/http.rs"]
mod http;

use clew::app_server_client::{
    Client,
    wire::{Command, Frame, VERSION},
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
const NOT_LOADED: &str = "mcp__fixture__related_004";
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
    let fold = count > 24;
    let model = Server::listen({
        let samples = samples.clone();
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
                            model_text.contains(NOT_LOADED),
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
                        !model_text.contains(NOT_LOADED),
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
                        Some((NOT_LOADED, json!({})))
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
            "url":server.url("/mcp")}}},
        "models":{"default_profile":"fixture",
            "services":{"fixture":{"backend":"custom","base_url":model.url("/v1"),"auth":{"type":"none"}}},
            "profiles":{"fixture":{"service":"fixture","model":"fixture-model","protocol":protocol,
                "context_window_tokens":65536,"max_output_tokens":1024,"output_reserve_tokens":1024,
                "compact_threshold_tokens":40960}}}
    }).to_string()).unwrap();
    let mut proc = Process::new(env!("CARGO_BIN_EXE_clew"));
    proc.args(["app-server", "--stdio", "--repo"])
        .arg(root.join("repo"))
        .arg("--config")
        .arg(&config)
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
    let mut client = Client::spawn(proc, 256).unwrap();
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

#[tokio::test]
async fn production_stdio_direct_and_deferred_catalogs() {
    for protocol in ["chat_completions", "responses"] {
        exercise(protocol, 24).await;
        exercise(protocol, 25).await;
        exercise(protocol, 110).await;
    }
}
