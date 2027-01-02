//! Synthetic final model wire and real MCP admission, without real accounts.
#[path = "fixtures/mcp/http.rs"]
#[allow(dead_code)]
mod http;

use clew::{
    Agent, AgentLimits, ConfiguredModel, ConfiguredModelConfig, HistoryEntry, JsonlThreadStore,
    ModelAuth, ModelCompactor, ModelProtocol, ProductionModel, ProductionModelConfig,
    RepositoryBinding, SessionIdentity, ToolExecutor, ToolRegistry,
    approvals::{ApprovalBroker, ApprovalMode},
    mcp::{McpConfig, McpConfigSource},
    permissions::{NetworkPermission, PermissionSettings},
};
use http::{Reply, Server};
use serde_json::{Value, json};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

const TARGET: &str = "mcp__fixture__lookup";
const DISPATCHER: &str = "call_mcp_tool";
const ORIGINAL: &str = "initial call";
const OLD_AFTER_CHANGE: &str = "try stale arguments";
const NEW_AFTER_CHANGE: &str = "try current arguments";
const AFTER_RETIREMENT: &str = "try retired tool";

#[derive(Clone, Copy, Debug)]
enum Route {
    Native,
    Legacy,
    Dispatcher,
}
impl Route {
    fn chat(self) -> bool {
        matches!(self, Self::Dispatcher)
    }
    fn config(self, peer: &Server) -> ConfiguredModelConfig {
        ConfiguredModelConfig::new(
            "synthetic-prefix-fixture",
            peer.url("/v1"),
            ModelAuth::None,
            Duration::from_secs(2),
            Duration::from_secs(3),
            128,
            json!({}),
        )
        .unwrap()
        .with_protocol(if self.chat() {
            ModelProtocol::ChatCompletions
        } else {
            ModelProtocol::Responses
        })
        .with_additional_tools(!matches!(self, Self::Legacy))
    }

    fn input(self, body: &Value) -> &[Value] {
        body[if self.chat() { "messages" } else { "input" }]
            .as_array()
            .unwrap()
    }

    fn assert_live_schema(self, body: &Value, old: &str, new: &str) {
        // Collect only model-visible declarations, not user or tool content.
        let schemas = match self {
            Self::Native => self
                .input(body)
                .iter()
                .filter(|item| item["type"] == "additional_tools")
                .flat_map(|item| item["tools"].as_array().unwrap())
                .filter(|tool| tool["name"] == TARGET)
                .map(|tool| tool["parameters"].clone())
                .collect::<Vec<_>>(),
            Self::Legacy => body["tools"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|tool| tool["name"] == TARGET)
                .map(|tool| tool["parameters"].clone())
                .collect(),
            Self::Dispatcher => self
                .input(body)
                .iter()
                .filter_map(|item| item["content"].as_str())
                .filter(|content| content.starts_with("Host MCP catalog update."))
                .flat_map(|content| {
                    let delta: Value =
                        serde_json::from_str(content.split_once('\n').unwrap().1).unwrap();
                    delta["added_or_changed"].as_array().unwrap().clone()
                })
                .filter(|tool| tool["name"] == TARGET)
                .map(|tool| tool["parameters"].clone())
                .collect(),
        };
        assert_eq!(
            schemas.last().unwrap()["required"],
            json!([new]),
            "{self:?}"
        );
        if old != new {
            assert!(
                schemas
                    .iter()
                    .any(|schema| schema["required"] == json!([old])),
                "{self:?}"
            );
        }
    }
}

async fn model_peer(route: Route) -> Server {
    model_peer_with_first_request(route, |_| {}).await
}

async fn model_peer_with_first_request(
    route: Route,
    after_send: impl Fn(&Value) + Send + Sync + 'static,
) -> Server {
    let count = AtomicUsize::new(0);
    Server::listen(move |request| {
        let n = count.fetch_add(1, Ordering::Relaxed);
        if n == 0 {
            after_send(&request.body);
        }
        let input = route.input(&request.body);
        let last = input.iter().rev().find(|item| {
            matches!(item["role"].as_str(), Some("user" | "tool")) || item["type"] == "function_call_output"
        }).unwrap();
        let prompt = last["content"].as_str().unwrap_or_default();
        let argument = match prompt {
            ORIGINAL | OLD_AFTER_CHANGE => Some(json!({"query":"synthetic"})),
            NEW_AFTER_CHANGE | AFTER_RETIREMENT => Some(json!({"revision":"synthetic"})),
            _ => None,
        };
        let call_id = format!("fixture-call-{n}");
        let (name, arguments) = if route.chat() {
            (DISPATCHER, argument.as_ref().map(|args| json!({"tool":TARGET,"arguments":args})))
        } else {
            (TARGET, argument)
        };
        if route.chat() {
            let (delta, reason) = match arguments {
                Some(args) => (json!({"role":"assistant","tool_calls":[{
                    "index":0,"id":call_id,"type":"function","function":{"name":name,"arguments":args.to_string()}
                }]}), "tool_calls"),
                None => (json!({"role":"assistant","content":"Fixture result accepted."}), "stop"),
            };
            let reply = json!({"id":format!("fixture-chat-{n}"),"object":"chat.completion.chunk",
                "model":"fixture","choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
            Reply::sse(format!("data: {reply}\n\ndata: [DONE]\n\n"))
        } else {
            let output = match arguments {
                Some(args) => json!({"type":"function_call","id":format!("item-{n}"),"call_id":call_id,
                    "name":name,"arguments":args.to_string(),"status":"completed"}),
                None => json!({"type":"message","id":format!("item-{n}"),"role":"assistant","status":"completed",
                    "content":[{"type":"output_text","text":"Fixture result accepted.","annotations":[]}]}),
            };
            let reply = json!({"type":"response.completed","response":{"id":format!("fixture-response-{n}"),
                "status":"completed","output":[output]}});
            Reply::sse(format!("data: {reply}\n\n"))
        }
    }).await
}

async fn mcp_peer(property: &'static str, output: &'static str) -> Server {
    Server::listen(move |request| {
        if request.method == "DELETE" {
            return Reply::status("204 No Content", "");
        }
        let rpc = |result| Reply::json(json!({
            "jsonrpc":"2.0", "id":request.body["id"], "result":result
        }));
        match request.body["method"].as_str().unwrap() {
            "initialize" => rpc(json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},
                "serverInfo":{"name":"synthetic prefix fixture","version":"1"}}))
                .with_header("Mcp-Session-Id", "prefix-fixture"),
            "notifications/initialized" => Reply::status("202 Accepted", ""),
            "tools/list" => rpc(json!({"tools":[{
                "name":"lookup","description":"Synthetic lookup","annotations":{"readOnlyHint":true},
                "inputSchema":{"type":"object","properties":{(property):{"type":"string"}},
                    "required":[property],"additionalProperties":false}
            }]})),
            "tools/call" => {
                assert_eq!(request.body["params"], json!({"name":"lookup",
                    "arguments":{(property):"synthetic"}}));
                rpc(json!({"content":[{"type":"text","text":output}]}))
            }
            method => panic!("unexpected fixture method {method}"),
        }
    }).await
}

fn config(peer: &Server) -> McpConfig {
    serde_json::from_value(
        json!({"servers":{"fixture":{"enabled":true,"transport":"streamable_http",
        "url":peer.url("/mcp"),"enabled_tools":["lookup"],"trust_read_only_hints":true}}}),
    )
    .unwrap()
}

fn calls(peer: &Server) -> usize {
    peer.requests()
        .iter()
        .filter(|request| request.body["method"] == "tools/call")
        .count()
}

fn latest_tool_output(path: &std::path::Path) -> Value {
    let log = std::fs::read_to_string(path).unwrap();
    log.lines()
        .rev()
        .map(|row| serde_json::from_str::<Value>(row).unwrap())
        .find(|row| row["event"] == "function_call_output")
        .expect("durably accepted real tool output")
}

async fn verify(route: Route) {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("repo");
    std::fs::create_dir(&root).unwrap();
    let repository = RepositoryBinding::new(&root).unwrap();
    let peer = model_peer(route).await;
    let v1 = mcp_peer("query", "synthetic original result").await;
    let v2 = mcp_peer("revision", "synthetic replacement result").await;
    let initial = config(&v1);
    let saved = Arc::new(Mutex::new(initial.clone()));
    let reloader = saved.clone();
    let source: McpConfigSource = Arc::new(move || Ok(reloader.lock().unwrap().clone()));
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
    let tools = ToolRegistry::new(repository.clone())
        .with_permissions(
            PermissionSettings {
                network: NetworkPermission::Allow,
                ..Default::default()
            }
            .resolve(&root, &[])
            .unwrap(),
        )
        .unwrap()
        .with_approvals(broker.session("fixture-thread", "fixture-session"))
        .with_mcp_config_source(initial, None, source)
        .unwrap();
    let shutdown = tools.shutdown_tool_catalog().unwrap();
    let log = directory.path().join("thread.jsonl");
    let mut agent = Agent::with_tool_executor(
        ProductionModel::new_fixed_target(ProductionModelConfig::Custom(route.config(&peer))),
        tools,
        AgentLimits::new(4, 1024 * 1024).unwrap(),
        SessionIdentity::new("fixture-thread", "fixture-session").unwrap(),
    )
    .with_auto_compactor(
        ModelCompactor::new(ConfiguredModel::new(route.config(&peer))),
        900_000,
    )
    .unwrap()
    .with_thread_store(JsonlThreadStore::create(&log, "fixture-thread", &repository).unwrap())
    .unwrap();

    agent.run_turn(ORIGINAL).await.unwrap();
    assert_eq!(calls(&v1), 1);
    assert!(
        latest_tool_output(&log)["content"]
            .as_str()
            .unwrap()
            .contains("synthetic original result")
    );
    let initial_wire = &peer.requests()[0].body;
    route.assert_live_schema(initial_wire, "query", "query");

    *saved.lock().unwrap() = config(&v2);
    let index = peer.requests().len();
    agent.run_turn(OLD_AFTER_CHANGE).await.unwrap();
    let updated_wire = &peer.requests()[index].body;
    assert_eq!(
        route
            .input(updated_wire)
            .iter()
            .any(|item| item["type"] == "additional_tools"),
        matches!(route, Route::Native),
        "{route:?}: selection comes from the actual Custom route configuration"
    );
    assert!(
        route
            .input(updated_wire)
            .starts_with(route.input(initial_wire)),
        "{route:?}"
    );
    assert_eq!(latest_tool_output(&log)["is_error"], true);
    assert_eq!((calls(&v1), calls(&v2)), (1, 0));

    // No synthetic user action or summary should be needed to use the current
    // schema. The legacy route may replace top-level tools without rewriting
    // the retained conversation or committing a compaction checkpoint.
    agent.run_turn(NEW_AFTER_CHANGE).await.unwrap();
    assert_eq!(
        calls(&v2),
        1,
        "{route:?}: the valid replacement must reach MCP without explicit compaction"
    );
    assert!(
        latest_tool_output(&log)["content"]
            .as_str()
            .unwrap()
            .contains("synthetic replacement result")
    );

    if matches!(route, Route::Legacy) {
        assert_ne!(initial_wire["tools"], updated_wire["tools"]);
        route.assert_live_schema(updated_wire, "revision", "revision");
        assert!(!std::fs::read_to_string(&log).unwrap().lines().any(|row| {
            let row: Value = serde_json::from_str(row).unwrap();
            row["event"]
                .as_str()
                .is_some_and(|name| name.ends_with("compaction_checkpoint"))
        }));
    } else {
        assert_eq!(initial_wire["tools"], updated_wire["tools"]);
        route.assert_live_schema(updated_wire, "query", "revision");
    }

    *saved.lock().unwrap() = McpConfig::default();
    agent.run_turn(AFTER_RETIREMENT).await.unwrap();
    assert_eq!(latest_tool_output(&log)["is_error"], true);
    assert_eq!((calls(&v1), calls(&v2)), (1, 1));
    assert!(broker.pending().is_empty());
    shutdown.await;
    drop(agent);
    let reopened = JsonlThreadStore::open(&log).unwrap();
    let history = reopened.restored_history().entries();
    let rebase_count = history
        .iter()
        .filter(
            |entry| matches!(entry, HistoryEntry::WorldState(update) if update.tool_prefix_rebased),
        )
        .count();
    assert_eq!(
        rebase_count,
        if matches!(route, Route::Legacy) { 2 } else { 0 }
    );
    assert!(history.iter().any(|entry| matches!(entry,
        HistoryEntry::FunctionCallOutput(output) if output.content().contains("synthetic original result")
    )));
    assert_eq!((calls(&v1), calls(&v2)), (1, 1));
    let source: McpConfigSource = Arc::new(|| Ok(McpConfig::default()));
    let cold_tools = ToolRegistry::new(repository.clone())
        .with_permissions(
            PermissionSettings {
                network: NetworkPermission::Allow,
                ..Default::default()
            }
            .resolve(&root, &[])
            .unwrap(),
        )
        .unwrap()
        .with_approvals(broker.session("fixture-thread", "fixture-reopened"))
        .with_mcp_config_source(McpConfig::default(), None, source)
        .unwrap();
    let cold_shutdown = cold_tools.shutdown_tool_catalog().unwrap();
    let mut cold = Agent::with_tool_executor(
        ProductionModel::new_fixed_target(ProductionModelConfig::Custom(route.config(&peer))),
        cold_tools,
        AgentLimits::new(4, 1024 * 1024).unwrap(),
        SessionIdentity::new("fixture-thread", "fixture-reopened").unwrap(),
    )
    .with_thread_store(reopened)
    .unwrap();
    cold.run_turn(AFTER_RETIREMENT).await.unwrap();
    assert_eq!(latest_tool_output(&log)["is_error"], true);
    assert_eq!((calls(&v1), calls(&v2)), (1, 1));
    cold_shutdown.await;
}

#[tokio::test]
async fn native_and_dispatcher_append_usable_schema_and_block_withdrawn_calls() {
    for route in [Route::Native, Route::Dispatcher] {
        tokio::time::timeout(Duration::from_secs(12), verify(route))
            .await
            .unwrap_or_else(|_| panic!("synthetic {route:?} fixture timed out"));
    }
}

#[tokio::test]
async fn legacy_same_name_schema_rebaselines_without_compacting_history() {
    tokio::time::timeout(Duration::from_secs(12), verify(Route::Legacy))
        .await
        .expect("synthetic Legacy fixture timed out");
}

#[tokio::test]
async fn saved_revocation_after_request_rejects_a_current_turn_mcp_binding() {
    for route in [Route::Native, Route::Legacy, Route::Dispatcher] {
        let directory = tempfile::tempdir().unwrap();
        let root = directory.path().join("repo");
        std::fs::create_dir(&root).unwrap();
        let repository = RepositoryBinding::new(&root).unwrap();
        let mcp = mcp_peer("query", "must never be invoked after revocation").await;
        let initial = config(&mcp);
        let saved = Arc::new(Mutex::new(initial.clone()));
        let source: McpConfigSource = {
            let saved = saved.clone();
            Arc::new(move || Ok(saved.lock().unwrap().clone()))
        };
        let peer = model_peer_with_first_request(route, move |body| {
            route.assert_live_schema(body, "query", "query");
            let mut saved = saved.lock().unwrap();
            // The first provider request already includes this legitimate tool.
            // A durable config edit withdraws it before the model returns its call.
            match route {
                Route::Native => {
                    saved.servers.remove("fixture");
                }
                Route::Legacy => {
                    saved.servers.get_mut("fixture").unwrap().enabled = false;
                }
                Route::Dispatcher => {
                    saved.servers.get_mut("fixture").unwrap().enabled_tools =
                        vec!["another-tool".to_owned()];
                }
            }
        })
        .await;
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
        let tools = ToolRegistry::new(repository.clone())
            .with_permissions(
                PermissionSettings {
                    network: NetworkPermission::Allow,
                    ..Default::default()
                }
                .resolve(&root, &[])
                .unwrap(),
            )
            .unwrap()
            .with_approvals(broker.session("fixture-thread", "fixture-session"))
            .with_mcp_config_source(initial, None, source)
            .unwrap();
        let shutdown = tools.shutdown_tool_catalog().unwrap();
        let log = directory.path().join("thread.jsonl");
        let mut agent = Agent::with_tool_executor(
            ProductionModel::new_fixed_target(ProductionModelConfig::Custom(route.config(&peer))),
            tools,
            AgentLimits::new(4, 1024 * 1024).unwrap(),
            SessionIdentity::new("fixture-thread", "fixture-session").unwrap(),
        )
        .with_thread_store(JsonlThreadStore::create(&log, "fixture-thread", &repository).unwrap())
        .unwrap();
        let result = tokio::time::timeout(Duration::from_secs(8), agent.run_turn(ORIGINAL)).await;
        shutdown.await;
        result.unwrap().unwrap();
        assert_eq!(
            calls(&mcp),
            0,
            "{route:?}: revoked old binding reached the MCP server"
        );
        let latest = latest_tool_output(&log);
        assert_eq!(latest["is_error"], true, "{route:?} silently succeeded");
        assert!(
            latest["content"].as_str().unwrap().contains("Forbidden"),
            "{route:?}: {latest}"
        );
        drop(agent);
        JsonlThreadStore::open(log).unwrap();
    }
}
