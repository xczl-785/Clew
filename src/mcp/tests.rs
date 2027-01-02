use super::*;
#[path = "reload_tests.rs"]
mod reload_tests;
use crate::permissions::NetworkPermission;
use rmcp::model::RequestId;

#[test]
fn validates_only_explicit_anonymous_endpoints() {
    let mut config = McpConfig::default();
    assert!(!config.has_enabled_servers());
    config.servers.insert(
        "fixture".into(),
        McpServerConfig {
            trust_read_only_hints: false,
            invalid_config: None,
            denied_tools: None,
            plugin_headers: None,
            owner: crate::mcp::McpOwner::Manual,
            enabled: true,
            transport: McpTransport::StreamableHttp,
            url: String::new(),
            description: None,
            enabled_tools: vec!["lookup".into()],
            allow_resources: false,
        },
    );
    for allowed in [
        "http://127.0.0.1:8080/mcp",
        "http://localhost:8080/mcp",
        "http://[::1]:8080/mcp",
        "https://mcp.example.org/mcp",
    ] {
        config.servers.get_mut("fixture").unwrap().url = allowed.into();
        assert!(config.validate().is_ok());
    }
    for denied in [
        "http://192.168.0.1/mcp",
        "http://2130706433/mcp",
        "http://0177.0.0.1/mcp",
        "https://@mcp.example.org/mcp",
        "https://mcp.example.org/mcp?private_token=fake",
        "https://mcp.example.org/mcp#fragment",
        "https://a:b@mcp.example.org/mcp",
        "file:///mcp",
    ] {
        config.servers.get_mut("fixture").unwrap().url = denied.into();
        assert!(
            config.servers["fixture"].endpoint("fixture").is_err(),
            "{denied}"
        );
        assert!(config.validate().is_ok());
        assert!(!format!("{config:?}").contains(denied));
    }
    config.servers.get_mut("fixture").unwrap().url = "http://127.0.0.1/mcp".into();
    config
        .servers
        .get_mut("fixture")
        .unwrap()
        .enabled_tools
        .clear();
    assert!(
        config
            .servers
            .values()
            .any(|row| row.endpoint("fixture").is_err())
    );
    let unknown = r#"{"servers":{"fixture":{"transport":"stdio","url":"http://127.0.0.1/mcp"}}}"#;
    assert!(
        serde_json::from_str::<McpConfig>(unknown).unwrap().servers["fixture"]
            .invalid_config
            .is_some()
    );
    let duplicate = r#"{"servers":{"fixture":{"transport":"streamable_http","url":"http://127.0.0.1/mcp"},"fixture":{"transport":"streamable_http","url":"http://127.0.0.1/mcp"}}}"#;
    assert!(serde_json::from_str::<McpConfig>(duplicate).is_err());
}

#[test]
fn freezes_supported_schema_and_does_not_admit_incompatible_arguments() {
    let valid = json!({"type": "object", "properties": {
        "items": {"type":"array","items":{"type":"integer"},"minItems":1},
        "name": {"type":"string","maxLength":2}
    }, "required":["items","name"], "additionalProperties":false});
    let validator = schema::compile(&valid).unwrap();
    assert!(
        validator
            .arguments(r#"{"name":"甲乙","items":[1,3.0]}"#)
            .is_ok()
    );
    for arguments in [
        r#"{"name":"abc","items":[1]}"#,
        r#"{"name":"ab","items":[1.2]}"#,
        r#"{"items":[1]}"#,
        r#"{"name":"ab","items":[1],"tool":"remote_override"}"#,
    ] {
        assert_eq!(
            validator.arguments(arguments),
            Err(McpError::InvalidArguments)
        );
    }
    let unsupported = json!({"type":"object","patternProperties":{"[":{"type":"string"}}});
    assert!(matches!(
        schema::compile(&unsupported),
        Err(McpError::InvalidSchema)
    ));
    let cyclic = json!({"type":"object", "$ref": "https://mcp.example.org/schema"});
    assert!(matches!(
        schema::compile(&cyclic),
        Err(McpError::InvalidSchema)
    ));
    assert_eq!(config::alias("fixture", "lookup"), "mcp__fixture__lookup");
    assert_ne!(config::alias("a_", "b"), config::alias("a", "_b"));
    assert_ne!(
        config::alias("fixture", "tool.name"),
        config::alias("fixture", "tool_name")
    );
}

use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
};

#[derive(Debug)]
struct Request {
    method: String,
    headers: String,
    body: Value,
}

async fn read_request(socket: &mut TcpStream) -> Request {
    let mut buf = Vec::new();
    let end = loop {
        let mut chunk = [0; 4096];
        let n = socket.read(&mut chunk).await.unwrap();
        assert!(n > 0, "test fixture expects a complete request");
        buf.extend_from_slice(&chunk[..n]);
        if let Some(start) = buf.windows(4).position(|win| win == b"\r\n\r\n") {
            break start + 4;
        }
    };
    let headers = String::from_utf8(buf[..end].to_vec()).unwrap();
    let len = headers
        .lines()
        .find_map(|line| {
            let (key, value) = line.split_once(':')?;
            key.eq_ignore_ascii_case("content-length")
                .then(|| value.trim().parse::<usize>().unwrap())
        })
        .unwrap_or(0);
    let mut body = buf[end..].to_vec();
    while body.len() < len {
        let mut chunk = vec![0u8; len - body.len()];
        socket.read_exact(&mut chunk).await.unwrap();
        body.extend(chunk);
    }
    let method = headers.split_whitespace().next().unwrap().to_string();
    Request {
        method,
        headers: headers.to_ascii_lowercase(),
        body: if body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&body).unwrap()
        },
    }
}

fn response(status: &str, headers: &str, body: impl AsRef<str>) -> String {
    let body = body.as_ref();
    format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n{body}",
        body.len()
    )
}

fn json_response(request: &Request, result: Value) -> String {
    response(
        "200 OK",
        "Content-Type: application/json\r\n",
        json!({"jsonrpc":"2.0","id":request.body["id"],"result":result}).to_string(),
    )
}

fn init_response(request: &Request) -> String {
    assert_eq!(request.body["params"]["protocolVersion"], "2025-11-25");
    assert_eq!(request.body["params"]["capabilities"], json!({}));
    response(
        "200 OK",
        "Content-Type: application/json\r\nMcp-Session-Id: fixture-only\r\n",
        json!({"jsonrpc":"2.0","id":request.body["id"],"result":{
            "protocolVersion":"2025-06-18","capabilities":{"tools":{}},
            "serverInfo":{"name":"synth","version":"1"}
        }})
        .to_string(),
    )
}

async fn fixture(
    handler: impl Fn(&Request) -> Option<String> + Send + Sync + 'static,
) -> (
    McpConfig,
    mpsc::UnboundedReceiver<Request>,
    tokio::task::JoinHandle<()>,
) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let address = listener.local_addr().unwrap();
    let (requests, receiver) = mpsc::unbounded_channel();
    let handler = Arc::new(handler);
    let server = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let (requests, handler) = (requests.clone(), handler.clone());
            tokio::spawn(async move {
                let request = read_request(&mut socket).await;
                let reply = handler(&request);
                let _ = requests.send(request);
                match reply {
                    Some(reply) => {
                        let _ = socket.write_all(reply.as_bytes()).await;
                    }
                    // Wait until the client actually aborts the in-flight HTTP request.
                    None => {
                        let _ = socket.read_u8().await;
                    }
                }
            });
        }
    });
    let config = McpConfig {
        servers: BTreeMap::from([(
            "fixture".into(),
            McpServerConfig {
                trust_read_only_hints: false,
                invalid_config: None,
                denied_tools: None,
                plugin_headers: None,
                owner: crate::mcp::McpOwner::Manual,
                enabled: true,
                transport: McpTransport::StreamableHttp,
                url: format!("http://{address}/mcp"),
                description: None,
                enabled_tools: vec!["lookup".into()],
                allow_resources: false,
            },
        )]),
    };
    (config, receiver, server)
}

fn definition(name: &str) -> Value {
    json!({"name":name, "description":"Fixture lookup",
       "inputSchema":{"type":"object","properties":{"query":{"type":"string"}},
           "required":["query"],"additionalProperties":false}})
}

async fn recv(receiver: &mut mpsc::UnboundedReceiver<Request>) -> Request {
    tokio::time::timeout(Duration::from_secs(3), receiver.recv())
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn live_config_enables_an_empty_session_then_retires_only_changed_servers() {
    let handler = |request: &Request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            other => panic!("unexpected request {other}"),
        })
    };
    let (first, mut first_requests, first_server) = fixture(handler).await;
    let (second, mut second_requests, second_server) = fixture(handler).await;
    let start = McpConfig::default();
    let repo = std::env::current_dir().unwrap();
    let permissions = EffectivePermissions::repository_read_only(repo);
    assert_eq!(permissions.network(), NetworkPermission::Deny);
    let owner = McpSession::new_with_permissions(start.clone(), permissions).unwrap();
    let saved = Arc::new(Mutex::new(start));
    let source: McpConfigSource = Arc::new({
        let saved = saved.clone();
        move || Ok(saved.lock().unwrap().clone())
    });
    let broker = crate::approvals::ApprovalBroker::new(crate::approvals::ApprovalMode::Ask, 2);
    let (_, version) = broker.mode_snapshot();
    let cancellation = TurnCancellation::new();
    owner.reload(&source, &broker, version, &cancellation).await;
    assert!(owner.specifications().is_empty());

    let first_config = first.servers["fixture"].clone();
    let second_config = second.servers["fixture"].clone();
    saved.lock().unwrap().servers = BTreeMap::from([
        ("alpha".into(), first_config),
        ("beta".into(), second_config),
    ]);
    owner.reload(&source, &broker, version, &cancellation).await;
    let old_alpha = owner
        .resolve("mcp__alpha__lookup")
        .expect("newly enabled alpha");
    let beta = owner
        .resolve("mcp__beta__lookup")
        .expect("newly enabled beta");
    for requests in [&mut first_requests, &mut second_requests] {
        for method in ["initialize", "notifications/initialized", "tools/list"] {
            assert_eq!(recv(requests).await.body["method"], method);
        }
    }

    saved.lock().unwrap().servers.remove("alpha");
    owner.reload(&source, &broker, version, &cancellation).await;
    assert_eq!(recv(&mut first_requests).await.method, "DELETE");
    assert!(owner.bound_connection(&old_alpha).is_none());
    assert!(owner.bound_connection(&beta).is_some());
    owner.reload(&source, &broker, version, &cancellation).await;
    assert!(second_requests.try_recv().is_err());

    owner.suspend_reload();
    owner
        .load_pinned_catalog(&source, &broker, version, &cancellation)
        .await;
    assert!(owner.resolve("mcp__alpha__lookup").is_none());
    assert!(owner.resolve("mcp__beta__lookup").is_some());
    assert!(first_requests.try_recv().is_err());
    for method in ["initialize", "notifications/initialized", "tools/list"] {
        assert_eq!(recv(&mut second_requests).await.body["method"], method);
    }
    owner.shutdown().await;
    assert_eq!(recv(&mut second_requests).await.method, "DELETE");
    first_server.abort();
    second_server.abort();
}

#[test]
fn default_mcp_review_requires_conservative_complete_hints() {
    assert!(requires_mcp_approval(None));
    for (hints, expected) in [
        (json!({}), true),
        (json!({"destructiveHint":true,"readOnlyHint":true}), true),
        (json!({"readOnlyHint":true}), false),
        (json!({"destructiveHint":false}), true),
        (json!({"openWorldHint":false}), true),
        (
            json!({"destructiveHint":false,"openWorldHint":false}),
            false,
        ),
    ] {
        assert_eq!(
            requires_mcp_approval(Some(&serde_json::from_value(hints).unwrap())),
            expected
        );
    }
}

#[tokio::test]
async fn next_turn_declares_a_newly_saved_mcp_tool_and_delivers_its_approved_result() {
    use crate::approvals::ApprovalMode;
    for (mode, read_only) in [
        (ApprovalMode::Ask, false),
        (ApprovalMode::Auto, false),
        (ApprovalMode::FullAccess, false),
        (ApprovalMode::Ask, true),
    ] {
        verify_new_mcp_tool_call(mode, read_only, false, false).await;
    }
}

#[tokio::test]
async fn legacy_window_preserves_top_level_tools_when_it_begins_appending_mcp_declarations() {
    verify_new_mcp_tool_call(
        crate::approvals::ApprovalMode::FullAccess,
        false,
        true,
        false,
    )
    .await;
}

#[tokio::test]
async fn fixed_dispatch_exposes_saved_mcp_with_a_stable_model_tool_prefix() {
    verify_new_mcp_tool_call(crate::approvals::ApprovalMode::Ask, false, false, true).await;
}

#[tokio::test]
async fn reopened_legacy_thread_adopts_current_mcp_and_replays_its_persisted_tool_baseline() {
    use crate::approvals::{ApprovalBroker, ApprovalMode};
    use crate::{
        Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
        ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent,
        ToolRegistry,
    };

    const THREAD: &str = "legacy-mcp-thread";
    const ALIAS: &str = "mcp__fixture__lookup";

    #[derive(Default)]
    struct FixtureModel {
        requests: Vec<ModelRequest>,
        incremental: bool,
        call_tool: bool,
    }
    impl Model for FixtureModel {
        fn supports_incremental_tool_declarations(&self) -> bool {
            self.incremental
        }

        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.requests.push(request);
            if self.call_tool && self.requests.len() == 1 {
                return Ok(ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("resumed-mcp"),
                    ALIAS,
                    r#"{"query":"resumed"}"#,
                )));
            }
            Ok(ModelResponse::final_text("done"))
        }
    }

    let repository = RepositoryBinding::new(std::env::current_dir().unwrap()).unwrap();
    let unique = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!(
        "cba-legacy-mcp-{}-{unique}.jsonl",
        std::process::id()
    ));
    let limits = || AgentLimits::new(4, 1024 * 1024).unwrap();
    let mut old_agent = Agent::with_tool_executor(
        FixtureModel::default(),
        ToolRegistry::new(repository.clone()),
        limits(),
        SessionIdentity::new(THREAD, "before-upgrade").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::create(&path, THREAD, &repository).unwrap())
    .unwrap();
    old_agent.run_turn("before upgrade").await.unwrap();
    drop(old_agent);

    let (config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => {
                assert_eq!(
                    request.body["params"]["arguments"],
                    json!({"query":"resumed"})
                );
                json_response(
                    request,
                    json!({"content":[{"type":"text","text":"reopened-proof"}]}),
                )
            }
            other => panic!("unexpected request {other}"),
        })
    })
    .await;
    let make_agent = |session: &'static str, config: McpConfig, call_tool| {
        let permissions = EffectivePermissions::repository_read_only(repository.root().to_owned())
            .with_action_grants(&[], true)
            .unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 2);
        let saved = config.clone();
        let tools = ToolRegistry::new(repository.clone())
            .with_permissions(permissions)
            .unwrap()
            .with_approvals(broker.session(THREAD, session))
            .with_mcp_config_source(config, None, Arc::new(move || Ok(saved.clone())))
            .unwrap();
        Agent::with_tool_executor(
            FixtureModel {
                incremental: true,
                call_tool,
                ..FixtureModel::default()
            },
            tools,
            limits(),
            SessionIdentity::new(THREAD, session).unwrap(),
        )
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap()
    };

    let mut resumed = make_agent("first-restore", config, true);
    let shutdown = resumed.shutdown_tool_catalog().unwrap();
    resumed.run_turn("use the tool").await.unwrap();
    let first = resumed.into_model().requests;
    let [call, output] = first.as_slice() else {
        panic!("expected one tool call and its follow-up sample");
    };
    assert_eq!(call.conversation_thread_id(), Some(THREAD));
    assert!(call.tools().iter().any(|tool| tool.name() == ALIAS));
    assert!(output.history().iter().any(|entry| matches!(
        entry, HistoryEntry::FunctionCallOutput(result)
        if !result.is_error() && result.content().contains("reopened-proof")
    )));
    shutdown.await;
    for method in [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/call",
    ] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert_eq!(recv(&mut requests).await.method, "DELETE");

    let mut restored = make_agent("second-restore", McpConfig::default(), false);
    restored.run_turn("continue after removal").await.unwrap();
    let second = restored.into_model().requests;
    let continued = &second[0];
    assert_eq!(continued.tools(), call.tools());
    assert_eq!(
        &continued.history()[..output.history().len()],
        output.history()
    );
    assert!(continued.history().iter().any(|entry| matches!(
        entry, HistoryEntry::WorldState(update)
        if update.tool_catalog_delta.as_ref().is_some_and(|delta| delta.removed.iter().any(|name| name == ALIAS))
    )));
    assert!(requests.try_recv().is_err());
    server.abort();
    std::fs::remove_file(path).unwrap();
}

async fn verify_new_mcp_tool_call(
    mode: crate::approvals::ApprovalMode,
    read_only: bool,
    starts_legacy: bool,
    dispatch: bool,
) {
    use crate::approvals::{
        ApprovalBroker, ApprovalMode, ApprovalRequest, ApprovalReviewer, Decision,
    };
    use crate::{
        Agent, AgentLimits, HistoryEntry, Model, ModelError, ModelRequest, ModelResponse,
        ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent, ToolExecutor,
        ToolRegistry,
    };

    const ALIAS: &str = "mcp__fixture__lookup";
    struct CountingReviewer(Arc<AtomicUsize>);
    impl ApprovalReviewer for CountingReviewer {
        fn review<'a>(
            &'a self,
            request: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Decision> {
            assert_eq!(request.action.tool_name(), ALIAS);
            assert_eq!(request.mode, ApprovalMode::Auto);
            self.0.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Decision::Approved })
        }
    }
    struct IncrementalModel {
        requests: Vec<ModelRequest>,
        starts_legacy: bool,
        dispatch: bool,
    }
    impl Model for IncrementalModel {
        fn supports_incremental_tool_declarations(&self) -> bool {
            !self.dispatch && (!self.starts_legacy || !self.requests.is_empty())
        }
        fn supports_mcp_tool_dispatch(&self) -> bool {
            self.dispatch
        }
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.requests.push(request);
            if self.requests.len() == 2 || (self.dispatch && self.requests.len() == 4) {
                Ok(ModelResponse::tool_calls([ToolCallIntent::new(
                    ProviderCallId::new(if self.requests.len() == 2 {
                        "after-enabling"
                    } else {
                        "after-removal"
                    }),
                    if self.dispatch {
                        crate::tools::MCP_DISPATCH_TOOL
                    } else {
                        ALIAS
                    },
                    if self.dispatch {
                        r#"{"tool":"mcp__fixture__lookup","arguments":{"query":"after-enable"}}"#
                    } else {
                        r#"{"query":"after-enable"}"#
                    },
                )])
                .unwrap())
            } else {
                Ok(ModelResponse::final_text("done"))
            }
        }
    }

    let (config, mut requests, server) = fixture(move |request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => {
                let mut tool = definition("lookup");
                if read_only {
                    tool["annotations"] = json!({"readOnlyHint":true});
                }
                json_response(request, json!({"tools":[tool]}))
            }
            "tools/call" => {
                assert_eq!(
                    request.body["params"],
                    json!({"name":"lookup","arguments":{"query":"after-enable"}})
                );
                json_response(
                    request,
                    json!({"content":[{"type":"text","text":"reload-proof"}]}),
                )
            }
            other => panic!("unexpected request {other}"),
        })
    })
    .await;
    let saved = Arc::new(Mutex::new(McpConfig::default()));
    let source: McpConfigSource = Arc::new({
        let saved = saved.clone();
        move || Ok(saved.lock().unwrap().clone())
    });
    let directory = std::env::current_dir().unwrap();
    let repository = RepositoryBinding::new(&directory).unwrap();
    let permissions = EffectivePermissions::repository_read_only(repository.root().to_owned())
        .with_action_grants(&[], true)
        .unwrap();
    let broker = ApprovalBroker::new(mode, 2);
    let reviews = Arc::new(AtomicUsize::new(0));
    if mode == ApprovalMode::Auto {
        broker.set_reviewer(Some(Arc::new(CountingReviewer(reviews.clone()))));
    }
    let identity = SessionIdentity::new("reload-thread", "reload-session").unwrap();
    let tools = ToolRegistry::new(repository)
        .with_permissions(permissions)
        .unwrap()
        .with_approvals(broker.session("reload-thread", "reload-session"))
        .with_mcp_config_source(McpConfig::default(), None, source)
        .unwrap();
    let shutdown = tools.shutdown_tool_catalog().unwrap();
    let mut agent = Agent::with_tool_executor(
        IncrementalModel {
            requests: Vec::new(),
            starts_legacy,
            dispatch,
        },
        tools,
        AgentLimits::new(4, 1024 * 1024).unwrap(),
        identity,
    );
    agent.run_turn("before configure").await.unwrap();
    assert!(requests.try_recv().is_err());
    let mut config = config;
    config
        .servers
        .get_mut("fixture")
        .unwrap()
        .trust_read_only_hints = read_only;
    *saved.lock().unwrap() = config;

    tokio::time::timeout(Duration::from_secs(5), async {
        let run = agent.run_turn("after configure");
        if mode == ApprovalMode::Ask && !read_only {
            let approve = async {
                loop {
                    if let Some(request) = broker.pending().first() {
                        if dispatch {
                            assert_eq!(request.action.tool_name(), crate::tools::MCP_DISPATCH_TOOL);
                            assert_eq!(request.action.arguments()["tool"], ALIAS);
                        } else {
                            assert_eq!(request.action.tool_name(), ALIAS);
                        }
                        assert!(!request.forced_ask);
                        broker
                            .respond(request.request_id, Decision::Approved)
                            .unwrap();
                        break;
                    }
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
            };
            tokio::join!(run, approve).0.unwrap();
        } else {
            run.await.unwrap();
        }
    })
    .await
    .unwrap();
    assert_eq!(
        reviews.load(Ordering::SeqCst),
        usize::from(mode == ApprovalMode::Auto)
    );
    assert!(broker.pending().is_empty());
    for method in [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/call",
    ] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert!(requests.try_recv().is_err());
    if dispatch {
        *saved.lock().unwrap() = McpConfig::default();
        tokio::time::timeout(Duration::from_secs(5), agent.run_turn("try after removal"))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(recv(&mut requests).await.method, "DELETE");
        assert!(requests.try_recv().is_err());
        assert!(broker.pending().is_empty());
    }
    let requests = agent.into_model().requests;
    let [before, declared, output, remaining @ ..] = requests.as_slice() else {
        panic!("expected at least three samples");
    };
    assert_eq!(
        before.incremental_tool_declarations(),
        !starts_legacy && !dispatch
    );
    assert_eq!(declared.incremental_tool_declarations(), !dispatch);
    assert_eq!(output.incremental_tool_declarations(), !dispatch);
    if starts_legacy || dispatch {
        assert!(before.uses_top_level_tools());
        assert!(declared.uses_top_level_tools());
        assert!(output.uses_top_level_tools());
        assert!(!before.tools().is_empty());
        assert_eq!(declared.tools(), before.tools());
        assert_eq!(output.tools(), before.tools());
    }
    if dispatch {
        assert!(
            before
                .tools()
                .iter()
                .any(|spec| spec.name() == crate::tools::MCP_DISPATCH_TOOL)
        );
        assert!(output.tools().iter().all(|spec| spec.name() != ALIAS));
        let [withdrawn, rejected] = remaining else {
            panic!("expected two additional samples for a withdrawn call");
        };
        assert_eq!(withdrawn.tools(), before.tools());
        assert_eq!(rejected.tools(), before.tools());
        assert!(withdrawn.history().iter().any(|entry| matches!(
            entry, HistoryEntry::WorldState(update)
            if update.tool_catalog_delta.as_ref().is_some_and(|delta| delta.removed.iter().any(|name| name == ALIAS))
        )));
        assert!(
            rejected
                .history()
                .iter()
                .rev()
                .find_map(|entry| match entry {
                    HistoryEntry::FunctionCallOutput(result) => Some(result.is_error()),
                    _ => None,
                })
                .unwrap()
        );
    } else {
        assert!(remaining.is_empty());
    }
    assert_eq!(
        &declared.history()[..before.history().len()],
        before.history()
    );
    let declarations = declared
        .history()
        .iter()
        .skip(before.history().len())
        .filter_map(|entry| match entry {
            HistoryEntry::WorldState(update) => update.tool_catalog_delta.as_ref(),
            _ => None,
        });
    let added: Vec<_> = declarations
        .flat_map(|delta| &delta.added_or_changed)
        .map(|spec| spec.name.as_str())
        .collect();
    assert_eq!(added, [ALIAS]);
    assert!(output.history().iter().any(
        |entry| matches!(entry, HistoryEntry::FunctionCallOutput(output)
        if !output.is_error() && output.content().contains("reload-proof"))
    ));
    shutdown.await;
    server.abort();
}

#[tokio::test]
async fn saved_config_supersedes_a_discovery_before_it_can_publish() {
    let saved = Arc::new(Mutex::new(McpConfig::default()));
    let switch = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let handler = {
        let saved = saved.clone();
        move |request: &Request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" => {
                    if switch.swap(false, Ordering::SeqCst) {
                        *saved.lock().unwrap() = McpConfig::default();
                    }
                    json_response(request, json!({"tools":[definition("lookup")]}))
                }
                other => panic!("unexpected request {other}"),
            })
        }
    };
    let (config, mut requests, server) = fixture(handler).await;
    let permissions = EffectivePermissions::repository_read_only(std::env::current_dir().unwrap())
        .with_action_grants(&[], true)
        .unwrap();
    let owner = McpSession::new_with_permissions(McpConfig::default(), permissions).unwrap();
    *saved.lock().unwrap() = config.clone();
    let source: McpConfigSource = Arc::new({
        let saved = saved.clone();
        move || Ok(saved.lock().unwrap().clone())
    });
    let broker = crate::approvals::ApprovalBroker::new(crate::approvals::ApprovalMode::Ask, 2);
    let (_, version) = broker.mode_snapshot();
    let cancellation = TurnCancellation::new();
    owner.reload(&source, &broker, version, &cancellation).await;
    assert!(owner.specifications().is_empty());
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Inactive);
    for method in ["initialize", "notifications/initialized", "tools/list"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert_eq!(recv(&mut requests).await.method, "DELETE");

    *saved.lock().unwrap() = config;
    owner.reload(&source, &broker, version, &cancellation).await;
    assert!(owner.resolve("mcp__fixture__lookup").is_some());
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Ready);
    assert_eq!(recv(&mut requests).await.body["method"], "initialize");
    owner.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn full_access_during_discovery_retires_the_candidate_without_network_cleanup() {
    use crate::approvals::{ApprovalBroker, ApprovalMode};

    let (config, mut requests, server) = fixture(|request| match request.body["method"].as_str() {
        Some("initialize") => Some(init_response(request)),
        Some("notifications/initialized") => Some(response("202 Accepted", "", "")),
        Some("tools/list") => None,
        _ => panic!("unexpected cleanup after permission revocation"),
    })
    .await;
    let permissions = EffectivePermissions::repository_read_only(std::env::current_dir().unwrap())
        .with_action_grants(&[], true)
        .unwrap();
    let owner = McpSession::new_with_permissions(McpConfig::default(), permissions).unwrap();
    let source: McpConfigSource = Arc::new(move || Ok(config.clone()));
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
    let cancellation = TurnCancellation::new();
    let version = broker.mode_snapshot().1;
    tokio::join!(
        owner.reload(&source, &broker, version, &cancellation),
        async {
            for method in ["initialize", "notifications/initialized", "tools/list"] {
                assert_eq!(recv(&mut requests).await.body["method"], method);
            }
            broker.set_mode(ApprovalMode::FullAccess).unwrap();
        }
    );
    assert!(owner.specifications().is_empty());
    owner.shutdown().await;
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn reload_rejects_a_previously_unconfirmed_native_server_with_same_argv() {
    let directory = std::env::current_dir().unwrap();
    let executable = directory.join("fixture-native-target-not-present.exe");
    let config: McpConfig = serde_json::from_value(json!({"servers":{"renamed":{
        "enabled":true,"transport":"stdio","command":executable,"enabled_tools":["lookup"]
    }}}))
    .unwrap();
    let identity = config.servers["renamed"]
        .endpoint("renamed")
        .unwrap()
        .stdio_identity()
        .unwrap();
    let permissions = EffectivePermissions::repository_read_only(directory);
    let owner = McpSession::new_with_permissions(McpConfig::default(), permissions).unwrap();
    owner
        .0
        .state
        .lock()
        .unwrap()
        .live
        .blocked_stdio
        .insert(identity);
    let source: McpConfigSource = Arc::new(move || Ok(config.clone()));
    let broker = crate::approvals::ApprovalBroker::new(crate::approvals::ApprovalMode::Ask, 2);
    owner
        .reload(
            &source,
            &broker,
            broker.mode_snapshot().1,
            &TurnCancellation::new(),
        )
        .await;
    assert!(owner.specifications().is_empty());
    assert_eq!(
        owner.runtime_status(&source),
        McpRuntimeStatus::Failed {
            code: "McpCleanupUnconfirmed"
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn discovers_bounded_pages_calls_exact_original_through_worker_and_awaits_delete() {
    let (config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            assert!(request.headers.contains("mcp-session-id: fixture-only"));
            assert!(request.headers.contains("mcp-protocol-version: 2025-06-18"));
            return Some(response("200 OK", "", ""));
        }
        let method = request.body["method"].as_str().unwrap();
        if method != "initialize" {
            assert!(request.headers.contains("mcp-session-id: fixture-only"));
            assert!(request.headers.contains("mcp-protocol-version: 2025-06-18"));
        }
        assert!(
            request
                .headers
                .contains("accept: application/json, text/event-stream")
        );
        Some(match method {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" if request.body["params"]["cursor"].is_null() => json_response(
                request,
                json!({"tools":[definition("hidden")],"nextCursor":"page-2"}),
            ),
            "tools/list" => {
                assert_eq!(request.body["params"]["cursor"], "page-2");
                json_response(request, json!({"tools":[definition("lookup")]}))
            }
            "tools/call" => {
                assert_eq!(
                    request.body["params"],
                    json!({"name":"lookup","arguments":{"query":"synth"}})
                );
                let notification = json!({"jsonrpc":"2.0","method":"notifications/message",
                    "params":{"data":"remote log NOT a result"}});
                let result = json!({"jsonrpc":"2.0","id":request.body["id"],"result":{
                    "content":[{"type":"text","text":"visible fixture"}],
                    "structuredContent":{"answer":42},
                    "_meta":{"private":"intentionally omitted"}
                }});
                response(
                    "200 OK",
                    "Content-Type: text/event-stream; charset=utf-8\r\n",
                    format!(": keepalive\r\ndata: {notification}\r\n\r\ndata: {result}\r\n\r\n"),
                )
            }
            _ => panic!("unexpected fixture request"),
        })
    })
    .await;
    let session = McpSession::new(config.clone()).unwrap();
    let cancel = TurnCancellation::new();
    assert!(session.specifications().is_empty());
    session.discover(&cancel).await.unwrap();
    let specs = session.specifications();
    assert_eq!(specs.len(), 1);
    assert_eq!(specs[0].name(), "mcp__fixture__lookup");
    let tool = session.resolve(specs[0].name()).unwrap();
    assert_eq!(tool.server_id(), "fixture");
    assert_eq!(tool.tool_name(), "lookup");
    let different = McpSession::new(config).unwrap();
    let rejected = different
        .call_async(&tool, r#"{"query":"synth"}"#, &cancel)
        .await;
    assert!(rejected.content().contains("McpStaleTool"));

    let worker_session = session.clone();
    let worker =
        std::thread::spawn(move || worker_session.call(&tool, r#"{"query":"synth"}"#, &cancel));
    for method in [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/list",
        "tools/call",
    ] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    let output = worker.join().unwrap();
    assert!(!output.is_error(), "{}", output.content());
    assert_eq!(
        serde_json::from_str::<Value>(output.content()).unwrap(),
        json!({
            "structuredContent":{"answer":42},"content":[{"type":"text","text":"visible fixture"}]
        })
    );
    session.shutdown().await;
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(session.specifications().is_empty());
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn cancel_retires_only_published_catalog_and_does_not_resend_the_call() {
    let invocations = Arc::new(AtomicUsize::new(0));
    let wire_invocations = invocations.clone();
    let (config, mut requests, server) = fixture(move |request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" | "notifications/cancelled" => {
                response("202 Accepted", "", "")
            }
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => {
                wire_invocations.fetch_add(1, Ordering::SeqCst);
                return None;
            }
            _ => panic!("unexpected fixture request"),
        })
    })
    .await;
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    for _ in 0..3 {
        recv(&mut requests).await;
    }
    let tool = session.resolve("mcp__fixture__lookup").unwrap();
    let caller = session.clone();
    let remote_tool = tool.clone();
    let remote_cancel = cancel.clone();
    let call = tokio::spawn(async move {
        caller
            .call_async(&remote_tool, r#"{"query":"one"}"#, &remote_cancel)
            .await
    });
    assert_eq!(recv(&mut requests).await.body["method"], "tools/call");
    cancel.cancel();
    let result = call.await.unwrap();
    assert!(result.is_error());
    assert!(result.content().contains("McpCancelled"));
    assert!(result.content().contains(r#""result_unconfirmed":true"#));
    assert_eq!(
        recv(&mut requests).await.body["method"],
        "notifications/cancelled"
    );
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(session.specifications().is_empty());
    let stale = session
        .call_async(&tool, r#"{"query":"two"}"#, &TurnCancellation::new())
        .await;
    assert!(stale.content().contains("McpStaleTool"));
    session.shutdown().await;
    assert_eq!(invocations.load(Ordering::SeqCst), 1);
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn catalog_all_conflicts_rejects_selection_without_rediscovering() {
    let (config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(
                request,
                json!({"tools":[definition("lookup"),definition("lookup")]}),
            ),
            _ => panic!("unexpected fixture request"),
        })
    })
    .await;
    let session = McpSession::new(config).unwrap();
    let cancellation = TurnCancellation::new();
    assert_eq!(
        session.discover(&cancellation).await,
        Err(McpError::Catalog)
    );
    assert_eq!(
        session.discover(&cancellation).await,
        Err(McpError::Catalog)
    );
    assert!(session.specifications().is_empty());
    session.shutdown().await;
    for method in ["initialize", "notifications/initialized", "tools/list"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[test]
fn rejects_unmatched_rpc_and_never_returns_remote_error_detail() {
    let id = RequestId::Number(11);
    let err = transport::test_response_error(
        r#"{"jsonrpc":"2.0","id":11,"error":{"code":-32000,"message":"fake-confidential","data":{"token":"fake-token"}}}"#,
        &id,
    );
    assert_eq!(err, McpError::RemoteError);
    assert_eq!(
        transport::test_response_error(r#"{"jsonrpc":"2.0","id":12,"result":{"content":[]}}"#, &id),
        McpError::Protocol
    );
    let result = err.tool_failure(true, true);
    assert!(!result.content().contains("fake-confidential"));
    assert!(!result.content().contains("fake-token"));
}

#[test]
fn flat_stdio_config_is_explicit_without_rewriting_w1_http() {
    let executable = if cfg!(windows) {
        "C:/cba-fixture/bin/service.exe"
    } else {
        "/opt/cba-fixture/bin/service"
    };
    let config: McpConfig = serde_yaml_ng::from_str(&format!(
        "servers:\n  local:\n    transport: stdio\n    command: {executable}\n    args: [literal argument]\n    cwd: subdirectory\n    env_vars: [CLEW_FIXTURE_SYNTHETIC]\n  remote:\n    transport: streamable_http\n    url: http://127.0.0.1:9876/mcp\n",
    )).unwrap();
    assert!(config.validate().is_ok());
    assert!(!config.has_enabled_servers());
    let flat = serde_json::to_value(&config).unwrap();
    assert_eq!(flat["servers"]["local"]["transport"], "stdio");
    assert_eq!(
        flat["servers"]["local"]["args"],
        json!(["literal argument"])
    );
    assert!(flat["servers"]["local"].get("url").is_none());
    assert_eq!(flat["servers"]["remote"]["transport"], "streamable_http");
    assert_eq!(
        flat["servers"]["remote"]["url"],
        "http://127.0.0.1:9876/mcp"
    );
    assert_eq!(config, serde_json::from_value(flat).unwrap());
    assert!(!format!("{config:?}").contains("literal argument"));
    for text in [
        r#"{"transport":"stdio","command":"/bin/sh","args":["-c","anything"]}"#,
        r#"{"transport":"stdio","command":"/bin/fixture","cwd":"../outside"}"#,
        r#"{"transport":"stdio","command":"/bin/fixture","env_vars":["DYLD_INSERT_LIBRARIES"]}"#,
        r#"{"transport":"stdio","command":"/bin/fixture","env_vars":["SAME","SAME"]}"#,
    ] {
        let server: McpServerConfig = serde_json::from_str(text).unwrap();
        assert!(matches!(
            server.endpoint("local"),
            Err(McpError::InvalidConfig)
        ));
    }
    let mixed =
        r#"{"transport":"stdio","command":"/usr/bin/fixture","url":"https://fixture.example/mcp"}"#;
    assert!(serde_json::from_str::<McpServerConfig>(mixed).is_ok());
}

#[cfg(windows)]
#[test]
fn windows_stdio_config_rejects_shells_and_case_insensitive_environment_aliases() {
    for (command, env) in [
        ("C:/Windows/System32/CmD.ExE", vec![]),
        ("C:/apps/PwSh.ExE", vec![]),
        ("C:/apps/fixture.exe", vec!["Path"]),
        ("C:/apps/fixture.exe", vec!["systemRoot"]),
        ("C:/apps/fixture.exe", vec!["Node_Options"]),
        ("C:/apps/fixture.exe", vec!["KEY", "Key"]),
    ] {
        let server: McpServerConfig = serde_json::from_value(json!({
            "transport": "stdio",
            "command": command,
            "env_vars": env,
        }))
        .unwrap();
        assert!(matches!(
            server.endpoint("local"),
            Err(McpError::InvalidConfig)
        ));
    }
}

#[tokio::test]
async fn explicit_disabled_probe_reads_actual_catalog_without_calling_or_enabling() {
    use crate::permissions::{NetworkPermission, PermissionSettings};
    let (config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(
                request,
                json!({"tools": [
                    definition("lookup"),
                    {"name":"not_supported","inputSchema":{"type":"unsupported"}}
                ]}),
            ),
            _ => panic!("probe must not invoke a tool"),
        })
    })
    .await;
    let mut target = config.servers["fixture"].clone();
    target.enabled = false;
    target.enabled_tools.clear();
    let test_workspace = std::env::current_dir().unwrap();
    let blocked = PermissionSettings {
        network: NetworkPermission::Deny,
        include_temp: false,
        ..PermissionSettings::default()
    }
    .resolve(&test_workspace, &[])
    .unwrap();
    for permissions in [None, Some(&blocked)] {
        let result =
            McpSession::probe_saved("fixture", &target, permissions, &TurnCancellation::new())
                .await;
        assert_eq!(result.status, McpProbeStatus::Available);
        assert_eq!(result.cleanup, McpProbeCleanup::TransportClosed);
        assert_eq!(
            result.tools,
            [
                McpProbeTool {
                    description: Some("Fixture lookup".into()),
                    name: "lookup".into(),
                    schema_supported: true,
                    schema_diagnostic: None
                },
                McpProbeTool {
                    description: None,
                    name: "not_supported".into(),
                    schema_supported: false,
                    schema_diagnostic: Some(SchemaDiagnostic {
                        code: "schema_object_required",
                        path: "/type".into()
                    })
                },
            ]
        );
        for method in ["initialize", "notifications/initialized", "tools/list"] {
            assert_eq!(recv(&mut requests).await.body["method"], method);
        }
        assert_eq!(recv(&mut requests).await.method, "DELETE");
        assert!(requests.try_recv().is_err());
    }
    assert!(!target.enabled);
    assert!(target.enabled_tools.is_empty());
    server.abort();
}

#[tokio::test]
async fn repository_free_probe_cannot_launch_stdio_or_google() {
    let executable = std::env::current_exe().unwrap();
    for (id, owner, transport) in [
        (
            "fixture",
            McpOwner::Manual,
            McpTransport::Stdio(McpStdioConfig {
                managed: None,
                command: executable.to_str().unwrap().to_owned(),
                args: Vec::new(),
                cwd: None,
                env_vars: Vec::new(),
                env_literals: Default::default(),
            }),
        ),
        (
            google::SERVER,
            McpOwner::Plugin(google::OWNER.into()),
            McpTransport::GoogleWorkspace(GoogleBinding {
                id: "fixture".into(),
                drive: true,
                ..Default::default()
            }),
        ),
    ] {
        let target = McpServerConfig {
            trust_read_only_hints: false,
            invalid_config: None,
            denied_tools: None,
            owner,
            enabled: false,
            transport,
            url: String::new(),
            description: None,
            enabled_tools: Vec::new(),
            allow_resources: false,
            plugin_headers: None,
        };
        let result = McpSession::probe_saved(id, &target, None, &TurnCancellation::new()).await;
        assert_eq!(result.status, McpProbeStatus::PolicyDenied);
        assert_eq!(result.code, Some(McpError::LaunchDenied.code()));
        assert_eq!(result.cleanup, McpProbeCleanup::NotStarted);
    }
}

fn init_resources(request: &Request, capabilities: Value) -> String {
    response(
        "200 OK",
        "Content-Type: application/json\r\nMcp-Session-Id: fixture-only\r\n",
        json!({"jsonrpc":"2.0","id":request.body["id"],"result":{
            "protocolVersion":"2025-11-25","capabilities":capabilities,
            "serverInfo":{"name":"synth-resource","version":"1"}
        }})
        .to_string(),
    )
}

fn resources_only(config: &mut McpConfig) {
    let target = config.servers.get_mut("fixture").unwrap();
    target.enabled_tools.clear();
    target.allow_resources = true;
}

#[test]
fn resources_opt_in_defaults_off_and_enabled_requires_a_capability() {
    let old = r#"{"servers":{"fixture":{"transport":"streamable_http","url":"http://127.0.0.1/mcp","enabled_tools":["lookup"],"enabled":true}}}"#;
    let mut config: McpConfig = serde_json::from_str(old).unwrap();
    assert!(config.validate().is_ok());
    assert!(!config.servers["fixture"].allow_resources);
    assert!(
        serde_json::to_value(&config).unwrap()["servers"]["fixture"]["allow_resources"].is_null()
    );
    resources_only(&mut config);
    assert!(config.validate().is_ok());
    assert_eq!(
        serde_json::to_value(&config).unwrap()["servers"]["fixture"]["allow_resources"],
        true
    );
    config.servers.get_mut("fixture").unwrap().allow_resources = false;
    assert!(
        config
            .servers
            .values()
            .any(|row| row.endpoint("fixture").is_err())
    );
    config.servers.get_mut("fixture").unwrap().enabled = false;
    assert!(config.validate().is_ok());
}

#[tokio::test]
async fn resources_probe_is_passive_and_report_requires_successful_negotiation_and_cleanup() {
    use crate::permissions::{NetworkPermission, PermissionSettings};
    let (config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_resources(request, json!({"resources":{"listChanged":true}})),
            "notifications/initialized" => response("202 Accepted", "", ""),
            _ => panic!("resource-only probe never uses a catalog or calls a resource"),
        })
    })
    .await;
    let allowed = PermissionSettings {
        network: NetworkPermission::Allow,
        include_temp: false,
        ..PermissionSettings::default()
    }
    .resolve(&std::env::current_dir().unwrap(), &[])
    .unwrap();
    let mut target = config.servers["fixture"].clone();
    target.enabled = false;
    target.enabled_tools.clear();
    assert!(!target.allow_resources);
    let cancelled = TurnCancellation::new();
    cancelled.cancel();
    let failed = McpSession::probe_saved("fixture", &target, Some(&allowed), &cancelled).await;
    assert_eq!(failed.status, McpProbeStatus::Cancelled);
    assert!(
        serde_json::to_value(&failed)
            .unwrap()
            .get("resources")
            .is_none()
    );
    assert!(requests.try_recv().is_err());
    let report =
        McpSession::probe_saved("fixture", &target, Some(&allowed), &TurnCancellation::new()).await;
    assert_eq!(report.status, McpProbeStatus::Available);
    assert_eq!(report.cleanup, McpProbeCleanup::TransportClosed);
    assert_eq!(report.resources, Some(McpResourceCapability::Advertised));
    assert_eq!(
        serde_json::to_value(&report).unwrap()["resources"],
        "advertised"
    );
    assert!(report.tools.is_empty());
    for method in ["initialize", "notifications/initialized"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn resources_live_lease_is_opaque_exact_same_owner_and_invalid_after_relist() {
    const FIRST: &str = "file:///cba-synthetic-never-opened.txt";
    const SECOND: &str = "https://resource.invalid/private?fixture=fake";
    const IMAGE: &str = "test://binary";
    let (mut config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        let method = request.body["method"].as_str().unwrap();
        if method != "initialize" {
            assert!(request.headers.contains("mcp-session-id: fixture-only"));
            assert!(request.headers.contains("mcp-protocol-version: 2025-11-25"));
        }
        Some(match method {
            "initialize" => init_resources(request, json!({"resources": {}, "tools":{}})),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "resources/list" if request.body["params"]["cursor"].is_null() => json_response(
                request,
                json!({"resources":[
                    {"uri": FIRST, "name": "Safe synthetic note", "mimeType": "text/plain",
                     "description": SECOND, "icons":[{"src":SECOND}], "_meta":{"debug":SECOND}},
                    {"uri": IMAGE, "name": "Binary", "mimeType": "application/octet-stream"}
                ],"nextCursor":"private-page-marker"}),
            ),
            "resources/list" => {
                assert_eq!(request.body["params"], json!({"cursor":"private-page-marker"}));
                json_response(request, json!({"resources":[{"uri":SECOND,"name":SECOND}]}))
            }
            "resources/read" => {
                assert_eq!(request.body["params"], json!({"uri":FIRST}));
                json_response(
                    request,
                    json!({"contents":[{"uri":FIRST,"text":"Synthetic body","mimeType":"text/plain"}]}),
                )
            }
            _ => panic!("unexpected resource-only request {method}"),
        })
    })
    .await;
    resources_only(&mut config);
    let session = McpSession::new(config.clone()).unwrap();
    let cancellation = TurnCancellation::new();
    assert!(session.resource_servers().is_empty());
    session.discover(&cancellation).await.unwrap();
    assert!(session.specifications().is_empty());
    assert_eq!(session.resource_servers()[0].server_id(), "fixture");
    assert_eq!(
        session
            .resolve_resource_list("fixture")
            .unwrap()
            .transport_name(),
        "streamable_http"
    );
    for method in ["initialize", "notifications/initialized"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert!(
        requests.try_recv().is_err(),
        "no implicit list or read on discovery"
    );
    let guessed = format!("r_{}", "0".repeat(32));
    assert!(session.resolve_resource_read("fixture", &guessed).is_none());
    assert!(session.resolve_resource_read("fixture", FIRST).is_none());
    assert!(session.resolve_resource_list("other").is_none());
    let list = session.resolve_resource_list("fixture").unwrap();
    assert_eq!(
        list.approval_tag(),
        session
            .resolve_resource_list("fixture")
            .unwrap()
            .approval_tag()
    );
    let other = McpSession::new(config).unwrap();
    other.discover(&cancellation).await.unwrap();
    for method in ["initialize", "notifications/initialized"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert_ne!(
        list.approval_tag(),
        other
            .resolve_resource_list("fixture")
            .unwrap()
            .approval_tag()
    );
    let stale = other.execute_resource(&list, &cancellation).await;
    assert_mcp_failure(&stale, "McpStaleResource", false, false);
    assert!(requests.try_recv().is_err());

    let output = session.execute_resource(&list, &cancellation).await;
    assert!(!output.is_error(), "{}", output.content());
    for hidden in [FIRST, SECOND, IMAGE, "private-page-marker"] {
        assert!(!output.content().contains(hidden));
    }
    let rows: Value = serde_json::from_str(output.content()).unwrap();
    assert_eq!(rows["resources"][0]["name"], "Safe synthetic note");
    assert_eq!(rows["resources"][0]["readable"], true);
    assert_eq!(rows["resources"][1]["readable"], false);
    assert!(rows["resources"][2].get("name").is_none());
    assert!(rows.get("truncated").is_none());
    let id = rows["resources"][0]["id"].as_str().unwrap();
    let image = rows["resources"][1]["id"].as_str().unwrap();
    assert!(session.resolve_resource_read("fixture", image).is_none());
    assert!(other.resolve_resource_read("fixture", id).is_none());
    let read = session.resolve_resource_read("fixture", id).unwrap();
    assert_eq!(
        read.approval_tag(),
        session
            .resolve_resource_read("fixture", id)
            .unwrap()
            .approval_tag()
    );
    let text = session.execute_resource(&read, &cancellation).await;
    assert_eq!(
        serde_json::from_str::<Value>(text.content()).unwrap(),
        json!({"id":id,"text":"Synthetic body","mime_type":"text/plain"})
    );
    for method in ["resources/list", "resources/list", "resources/read"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert!(
        !session
            .execute_resource(&list, &cancellation)
            .await
            .is_error()
    );
    for method in ["resources/list", "resources/list"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert!(session.resolve_resource_read("fixture", id).is_none());
    assert_mcp_failure(
        &session.execute_resource(&read, &cancellation).await,
        "McpStaleResource",
        false,
        false,
    );
    assert!(requests.try_recv().is_err(), "retired handle never sent");
    session.shutdown().await;
    other.shutdown().await;
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(session.resource_servers().is_empty());
    server.abort();
}

fn assert_mcp_failure(result: &ToolResult, code: &str, started: bool, unconfirmed: bool) {
    assert!(result.is_error(), "{:?}", result);
    let error: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(error["error"]["code"], code);
    assert_eq!(error["started"], started);
    assert_eq!(error["result_unconfirmed"], unconfirmed);
}

#[tokio::test]
async fn resources_bounded_pages_never_expose_raw_cursors_or_query_more_than_budget() {
    let pages = Arc::new(AtomicUsize::new(0));
    let count = pages.clone();
    let (mut config, _, server) = fixture(move |request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_resources(request, json!({"resources": {}})),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "resources/list" => {
                let page = count.fetch_add(1, Ordering::SeqCst) + 1;
                json_response(request, json!({
                    "resources": [{"uri":format!("test://only/{page}"),"name":format!("Record {page}")}],
                    "nextCursor":format!("private-cursor-{page}")
                }))
            }
            _ => panic!("unexpected resource method"),
        })
    })
    .await;
    resources_only(&mut config);
    let session = McpSession::new(config).unwrap();
    let cancellation = TurnCancellation::new();
    session.discover(&cancellation).await.unwrap();
    let list = session.resolve_resource_list("fixture").unwrap();
    let output = session.execute_resource(&list, &cancellation).await;
    let result: Value = serde_json::from_str(output.content()).unwrap();
    assert_eq!(result["truncated"], true);
    assert_eq!(result["resources"].as_array().unwrap().len(), 8);
    assert_eq!(pages.load(Ordering::SeqCst), 8);
    assert!(!output.content().contains("private-cursor"));
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn resources_reject_mismatched_binary_and_oversized_results_and_retire_leases() {
    for (contents, code) in [
        (
            json!([{"uri":"test://different","text":"mismatched"}]),
            "McpProtocolError",
        ),
        (
            json!([{"uri":"test://bound","mimeType":"image/svg+xml","text":"not supported"}]),
            "McpUnsupportedOutput",
        ),
        (
            json!([{"uri":"test://bound","text":"z".repeat(32 * 1024)}]),
            "McpOutputTooLarge",
        ),
    ] {
        let (mut config, mut requests, server) = fixture(move |request| {
            if request.method == "DELETE" {
                return Some(response("200 OK", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_resources(request, json!({"resources": {}})),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "resources/list" => json_response(
                    request,
                    json!({"resources":[{"uri":"test://bound","name":"Fixture"}]}),
                ),
                "resources/read" => json_response(request, json!({"contents":contents})),
                _ => panic!("unexpected resource method"),
            })
        })
        .await;
        resources_only(&mut config);
        let session = McpSession::new(config).unwrap();
        let cancellation = TurnCancellation::new();
        session.discover(&cancellation).await.unwrap();
        let list = session.resolve_resource_list("fixture").unwrap();
        let output = session.execute_resource(&list, &cancellation).await;
        let result: Value = serde_json::from_str(output.content()).unwrap();
        let id = result["resources"][0]["id"].as_str().unwrap();
        let read = session.resolve_resource_read("fixture", id).unwrap();
        let result = session.execute_resource(&read, &cancellation).await;
        assert_mcp_failure(&result, code, true, false);
        for raw in ["test://", "mismatched", "smuggled"] {
            assert!(!result.content().contains(raw));
        }
        assert!(session.resource_servers().is_empty());
        assert!(session.resolve_resource_list("fixture").is_none());
        assert!(session.resolve_resource_read("fixture", id).is_none());
        session.shutdown().await;
        for method in [
            "initialize",
            "notifications/initialized",
            "resources/list",
            "resources/read",
        ] {
            assert_eq!(recv(&mut requests).await.body["method"], method);
        }
        assert_eq!(recv(&mut requests).await.method, "DELETE");
        assert!(requests.try_recv().is_err());
        server.abort();
    }
}

// Independent synthetic 1×1 RGBA PNG (no user assets or image network access).
const MCP_PNG_FIXTURE: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==";

#[test]
fn typed_png_tool_projection_caps_attempts_and_excludes_raw_portable_data() {
    use rmcp::model::CallToolResult;
    let raw_image_url = format!("data:image/png;base64,{MCP_PNG_FIXTURE}");
    let image = json!({"type":"image", "mimeType":"image/png", "data":MCP_PNG_FIXTURE});
    let invalid = "mcp-synthetic-invalid-png";
    let wire: CallToolResult = serde_json::from_value(json!({
        "content": [
            {"type":"text","text":"normal tool text"},
            {"type":"text","text":MCP_PNG_FIXTURE},
            {"type":"text","text":format!("  {raw_image_url}\n")},
            {"type":"image","mimeType":"image/unsupported","data":"mcp-synthetic-not-jpeg"},
            {"type":"image","mimeType":"image/png","data":invalid},
            image,
            image
        ],
        "structuredContent": {
            "safe": 42, "duplicates": [MCP_PNG_FIXTURE, {"other":raw_image_url}],
            (MCP_PNG_FIXTURE): "should-not-survive-duplicate-image-key",
        }
    }))
    .unwrap();
    let output = transport::project(wire).unwrap();
    assert_eq!(
        output.mcp_images().len(),
        1,
        "invalid PNG counts as an attempt"
    );
    assert_eq!(
        (
            output.mcp_images()[0].width(),
            output.mcp_images()[0].height()
        ),
        (1, 1)
    );
    let value: Value = serde_json::from_str(output.content()).unwrap();
    assert_eq!(value["content"][0]["text"], "normal tool text");
    assert_eq!(value["structuredContent"]["safe"], 42);
    assert_eq!(value["image_summary"]["verified_pngs"], 1);
    assert_eq!(value["image_summary"]["omitted_images"], 3);
    assert!(
        value["image_summary"]["note"]
            .as_str()
            .unwrap()
            .contains("omitted from this text record")
    );
    for raw in [
        MCP_PNG_FIXTURE,
        "data:image/png",
        "mcp-synthetic-not-jpeg",
        invalid,
        "should-not-survive-duplicate-image-key",
    ] {
        assert!(!output.content().contains(raw));
        assert!(!format!("{output:?}").contains(raw));
    }
}

#[test]
fn typed_png_tool_projection_limits_attachments_and_keeps_a_portable_image_only_result() {
    use rmcp::model::{CallToolResult, ContentBlock};
    let image = ContentBlock::image(MCP_PNG_FIXTURE, "image/png");
    let accepted = transport::project(CallToolResult::success(vec![
        image.clone(),
        image.clone(),
        image,
    ]))
    .unwrap();
    assert!(!accepted.is_error());
    assert_eq!(accepted.mcp_images().len(), 2);
    let metadata: Value = serde_json::from_str(accepted.content()).unwrap();
    assert_eq!(metadata["image_summary"]["verified_pngs"], 2);
    assert_eq!(metadata["image_summary"]["omitted_images"], 1);
    assert!(metadata.get("content").is_none());
    assert!(!accepted.content().contains(MCP_PNG_FIXTURE));

    let invalid = "fake-png-result";
    let rejected = transport::project(CallToolResult::success(vec![ContentBlock::image(
        invalid,
        "image/png",
    )]))
    .unwrap();
    assert!(!rejected.is_error());
    assert!(rejected.mcp_images().is_empty());
    let metadata: Value = serde_json::from_str(rejected.content()).unwrap();
    assert_eq!(metadata["image_summary"]["verified_pngs"], 0);
    assert_eq!(metadata["image_summary"]["omitted_images"], 1);
    assert!(!rejected.content().contains(invalid));
}

#[tokio::test]
async fn resources_typed_png_uses_exact_opaque_approved_lease_and_response_mime() {
    const LISTED: &str = "file:///never-opened-cba-resource-png";
    const WIRE: &str = "test://mime-on-read";
    const SVG: &str = "test://known-unreadable-svg";
    const INVALID: &str = "test://invalid-png";
    const CONFLICT: &str = "test://conflicting-mime";
    let (mut config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("200 OK", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_resources(request, json!({"resources":{}})),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "resources/list" => json_response(
                request,
                json!({"resources":[
                    {"uri":LISTED, "name":"Known PNG", "mimeType":"image/png"},
                    {"uri":WIRE, "name":"Inferred Kind"},
                    {"uri":SVG, "name":"Known SVG", "mimeType":"image/svg+xml"},
                    {"uri":INVALID, "name":"Unverifiable PNG", "mimeType":"image/png"},
                    {"uri":CONFLICT, "name":"Conflicting MIME", "mimeType":"image/png"}
                ]}),
            ),
            "resources/read" => {
                let raw_uri = request.body["params"]["uri"].as_str().unwrap();
                assert_eq!(request.body["params"], json!({"uri":raw_uri}));
                let content = match raw_uri {
                    LISTED => json!({"uri":LISTED, "blob":MCP_PNG_FIXTURE}),
                    WIRE => json!({"uri":WIRE, "mimeType":"image/png", "blob":MCP_PNG_FIXTURE}),
                    INVALID => json!({"uri":INVALID, "blob":"fixture-not-really-png"}),
                    CONFLICT => {
                        json!({"uri":CONFLICT, "mimeType":"image/jpeg", "blob":MCP_PNG_FIXTURE})
                    }
                    _ => panic!("unapproved or known unsupported resource unexpectedly read"),
                };
                json_response(request, json!({"contents":[content]}))
            }
            _ => panic!("must not fetch or use other resource methods"),
        })
    })
    .await;
    resources_only(&mut config);
    let session = McpSession::new(config).unwrap();
    let cancellation = TurnCancellation::new();
    session.discover(&cancellation).await.unwrap();
    for method in ["initialize", "notifications/initialized"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert!(requests.try_recv().is_err());
    let list = session.resolve_resource_list("fixture").unwrap();
    let catalog = session.execute_resource(&list, &cancellation).await;
    let data: Value = serde_json::from_str(catalog.content()).unwrap();
    let rows = data["resources"].as_array().unwrap();
    assert_eq!(recv(&mut requests).await.body["method"], "resources/list");
    assert_eq!(rows[0]["readable"], true);
    assert_eq!(rows[1]["readable"], true);
    assert_eq!(rows[2]["readable"], false);
    assert!(catalog.mcp_images().is_empty());
    assert!(session.resolve_resource_read("fixture", LISTED).is_none());
    assert!(
        session
            .resolve_resource_read("fixture", rows[2]["id"].as_str().unwrap())
            .is_none()
    );
    assert!(requests.try_recv().is_err());

    for (index, uri, verified) in [(0, LISTED, 1), (1, WIRE, 1), (3, INVALID, 0)] {
        let id = rows[index]["id"].as_str().unwrap();
        let request = session.resolve_resource_read("fixture", id).unwrap();
        let output = session.execute_resource(&request, &cancellation).await;
        assert!(!output.is_error());
        assert_eq!(output.mcp_images().len(), verified);
        let observed = recv(&mut requests).await;
        assert_eq!(observed.body["method"], "resources/read");
        assert_eq!(observed.body["params"]["uri"], uri);
        assert_eq!(
            observed
                .headers
                .matches("mcp-session-id: fixture-only")
                .count(),
            1
        );
        let portable: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(portable["id"], id);
        assert_eq!(portable["image_summary"]["verified_pngs"], verified);
        assert_eq!(portable["image_summary"]["omitted_images"], 1 - verified);
        for raw in [MCP_PNG_FIXTURE, uri, "fixture-not-really-png", "data:image"] {
            assert!(!output.content().contains(raw));
        }
    }
    let conflict = session
        .resolve_resource_read("fixture", rows[4]["id"].as_str().unwrap())
        .unwrap();
    let output = session.execute_resource(&conflict, &cancellation).await;
    assert_mcp_failure(&output, "McpUnsupportedOutput", true, false);
    assert!(output.mcp_images().is_empty());
    assert_eq!(recv(&mut requests).await.body["params"]["uri"], CONFLICT);
    assert!(session.resource_servers().is_empty());
    session.shutdown().await;
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[tokio::test]
async fn queued_dispatch_rechecks_saved_binding_after_getting_the_mcp_owner() {
    let (config, mut requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => json_response(
                request,
                json!({"content":[{"type":"text","text":"verified fixture"}]}),
            ),
            _ => panic!("unexpected request in save-revocation fixture"),
        })
    })
    .await;
    let owner = McpSession::new(config.clone()).unwrap();
    let stop = TurnCancellation::new();
    owner.discover(&stop).await.unwrap();
    let ticket = owner.resolve("mcp__fixture__lookup").unwrap();
    let saved = Arc::new(Mutex::new(config.clone()));
    let source: McpConfigSource = {
        let saved = saved.clone();
        Arc::new(move || Ok(saved.lock().unwrap().clone()))
    };
    {
        let mut state = saved.lock().unwrap();
        let extra = state.servers["fixture"].clone();
        state.servers.insert("unrelated".into(), extra);
    }
    let ok = owner
        .call_with_saved_binding(
            &ticket,
            r#"{"query":"unrelated edit"}"#,
            &stop,
            Some(&source),
        )
        .await;
    assert!(
        !ok.is_error(),
        "independent edits do not revoke this binding"
    );

    let owner_busy = owner.0.operation.write().await;
    let later = owner.call_with_saved_binding(
        &ticket,
        r#"{"query":"must not start"}"#,
        &stop,
        Some(&source),
    );
    tokio::pin!(later);
    assert!(futures::poll!(later.as_mut()).is_pending());
    let prior_url = config.servers["fixture"].url.clone();
    saved
        .lock()
        .unwrap()
        .servers
        .get_mut("fixture")
        .unwrap()
        .url = format!("{prior_url}-different-binding");
    drop(owner_busy);
    let rejected = later.await;
    let rejected: Value = serde_json::from_str(rejected.content()).unwrap();
    assert_eq!(rejected["error"]["code"], "McpStaleTool");
    assert_eq!(rejected["started"], false);
    assert_eq!(rejected["result_unconfirmed"], false);
    owner.shutdown().await;
    let mut called = 0;
    let mut changed_binding_sent = false;
    while let Ok(request) = requests.try_recv() {
        if request.body["method"] == "tools/call" {
            called += 1;
            changed_binding_sent |=
                request.body["params"]["arguments"]["query"] == "must not start";
        }
    }
    server.abort();
    assert_eq!(called, 1);
    assert!(!changed_binding_sent);
}

#[tokio::test]
async fn protected_http_bearer_uses_the_saved_reference_and_only_exposes_the_allowlist() {
    struct Host;
    impl oauth::OAuthAuthContext for Host {
        fn access<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            unreachable!("not OAuth")
        }
        fn current<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: u64,
        ) -> futures::future::BoxFuture<'a, Result<bool, oauth::OAuthError>> {
            unreachable!("not OAuth")
        }
        fn protected_bearer<'a>(
            &'a self,
            id: &'a str,
            _: &'a url::Url,
            reference: &'a str,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            assert_eq!(id, "fixture");
            assert_eq!(reference, "mcp-bearer-fixture");
            Box::pin(async { oauth::OAuthAccess::new("ctx7sk-synthetic", 0).map(Some) })
        }
    }
    let handler = |request: &Request| {
        assert!(
            request
                .headers
                .contains("authorization: bearer ctx7sk-synthetic")
        );
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(
                request,
                json!({"tools":[definition("lookup"),definition("not_allowed")]}),
            ),
            unexpected => panic!("unexpected MCC request {unexpected}"),
        })
    };
    let (mut config, mut wire, server) = fixture(handler).await;
    let row = config.servers.get_mut("fixture").unwrap();
    row.transport = McpTransport::BearerHttp("mcp-bearer-fixture".into());
    row.owner = McpOwner::Plugin("fixture".into());
    let stored = serde_json::to_string(&config).unwrap();
    assert!(!stored.contains("ctx7sk-synthetic"));
    assert_eq!(serde_json::from_str::<McpConfig>(&stored).unwrap(), config);
    let host = Arc::new(Host);
    let probe = McpSession::probe_saved_with_auth(
        "fixture",
        &config.servers["fixture"],
        None,
        host.clone(),
        &TurnCancellation::new(),
    )
    .await;
    assert_eq!(probe.status, McpProbeStatus::Available);
    assert_eq!(
        probe.tools.len(),
        2,
        "diagnostic reports schemas without publishing them"
    );
    for _ in 0..3 {
        recv(&mut wire).await;
    }
    assert_eq!(recv(&mut wire).await.method, "DELETE");
    let permissions = EffectivePermissions::repository_read_only(std::env::current_dir().unwrap());
    assert_eq!(permissions.network(), NetworkPermission::Deny);
    let owner = McpSession::new_with_auth(config, permissions, host).unwrap();
    owner.discover(&TurnCancellation::new()).await.unwrap();
    assert_eq!(owner.specifications().len(), 1);
    for _ in 0..3 {
        recv(&mut wire).await;
    }
    server.abort();
}

fn github_header_row(readonly: bool) -> McpServerConfig {
    McpServerConfig {
        trust_read_only_hints: false,
        invalid_config: None,
        denied_tools: None,
        owner: McpOwner::Plugin("github".into()),
        enabled: true,
        transport: McpTransport::StreamableHttp,
        url: "https://api.githubcopilot.com/mcp/".into(),
        description: None,
        enabled_tools: vec!["lookup".into()],
        plugin_headers: Some(McpPluginHeaders {
            custom: Default::default(),
            readonly,
            toolsets: vec![McpGitHubToolset::Repos, McpGitHubToolset::PullRequests],
        }),
        allow_resources: false,
    }
}

#[test]
fn github_plugin_headers_are_typed_and_bound_to_the_exact_managed_endpoint() {
    let row = github_header_row(true);
    let wire = serde_json::to_value(&row).unwrap();
    assert_eq!(
        wire["plugin_headers"],
        json!({"readonly":true,"toolsets":["repos","pull_requests"]})
    );
    let restored: McpServerConfig = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(restored, row);
    let old = restored.endpoint("clew_github").unwrap();
    assert!(restored.endpoint("some_other_id").is_err());
    assert!(
        old.target
            != github_header_row(false)
                .endpoint("clew_github")
                .unwrap()
                .target
    );
    for (key, value) in [
        ("owner", json!("manual")),
        ("owner", json!("plugin:notion")),
        ("url", json!("https://api.githubcopilot.com/mcp/?changed=1")),
        ("url", json!("https://other.example/mcp/")),
        ("url", json!("http://api.githubcopilot.com/mcp/")),
        ("plugin_headers", json!({"readonly":true,"toolsets":[]})),
        (
            "plugin_headers",
            json!({"readonly":true,"toolsets":["repos","repos"]}),
        ),
    ] {
        let mut invalid = wire.clone();
        invalid[key] = value;
        let invalid: McpServerConfig = serde_json::from_value(invalid).unwrap();
        assert!(invalid.endpoint("clew_github").is_err(), "accepted {key}");
    }
    for non_schema in [
        json!({"readonly":true,"toolsets":["all"]}),
        json!({"readonly":true,"toolsets":["repos"],"authorization":"synthetic"}),
        json!({"readonly":"synthetic","toolsets":["repos"]}),
    ] {
        let mut invalid = wire.clone();
        invalid["plugin_headers"] = non_schema;
        assert!(serde_json::from_value::<McpServerConfig>(invalid).is_err());
    }
}

#[test]
fn mcp_accepts_many_manual_servers_without_granting_forged_catalog_trust() {
    let row = github_header_row(true);
    let mut servers = BTreeMap::from([("clew_github".into(), row.clone())]);
    let mut extra = row;
    extra.plugin_headers = None;
    for plugin in crate::plugins::CATALOG
        .iter()
        .filter(|plugin| plugin.id != "github")
    {
        extra.owner = McpOwner::Plugin(plugin.id.into());
        servers.insert(plugin.server.into(), extra.clone());
    }
    extra.owner = McpOwner::Manual;
    for id in 0..33 {
        servers.insert(format!("manual{id}"), extra.clone());
    }
    let config = McpConfig { servers };
    assert!(config.validate().is_ok());
    let stored = serde_json::to_value(&config).unwrap();
    let mut loaded = serde_json::from_value::<McpConfig>(stored).unwrap();
    loaded.validate().unwrap();
    loaded.servers.get_mut("manual0").unwrap().owner = McpOwner::Plugin("extra".into());
    // Count is not a trust boundary. Only the exact built-in binding is trusted;
    // changing a manual row's owner marker does not make it trusted.
    assert!(loaded.validate().is_ok());
    assert!(
        !loaded.servers["manual0"]
            .endpoint("manual0")
            .unwrap()
            .trust_read_only_hints
    );
    assert!(
        loaded.servers["clew_github"]
            .endpoint("clew_github")
            .unwrap()
            .trust_read_only_hints
    );
    let mut invalid = serde_json::to_value(&loaded).unwrap();
    invalid["servers"]["manual0"]["owner"] = json!("plugin:EXTRA");
    let repaired: McpConfig = serde_json::from_value(invalid.clone()).unwrap();
    assert!(repaired.validate().is_ok());
    assert!(repaired.servers["manual0"].endpoint("manual0").is_err());
    assert!(repaired.servers["manual1"].endpoint("manual1").is_ok());
    assert_eq!(serde_json::to_value(&repaired).unwrap(), invalid);
}

#[tokio::test]
async fn github_plugin_headers_are_sent_only_by_the_selected_http_transport() {
    use McpGitHubToolset::{Issues, PullRequests, Repos};
    struct Host;
    impl oauth::OAuthAuthContext for Host {
        fn access<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            unreachable!("not OAuth")
        }
        fn current<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: u64,
        ) -> futures::future::BoxFuture<'a, Result<bool, oauth::OAuthError>> {
            unreachable!("not OAuth")
        }
        fn protected_bearer<'a>(
            &'a self,
            id: &'a str,
            _: &'a url::Url,
            reference: &'a str,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            assert_eq!(id, "clew_github");
            assert_eq!(reference, "mcp-bearer-fixture");
            Box::pin(async { oauth::OAuthAccess::new("synthetic-fixture-only", 0).map(Some) })
        }
    }
    let github = crate::plugins::by_id("github").unwrap();
    for (toolsets, expected, readonly, bearer) in [
        (vec![Repos], "repos,context", true, false),
        (vec![Issues], "issues,context", true, true),
        (vec![PullRequests], "pull_requests,context", false, true),
        (vec![Repos, Issues], "repos,issues,context", false, false),
        (
            vec![Repos, PullRequests],
            "repos,pull_requests,context",
            true,
            false,
        ),
        (
            vec![Issues, PullRequests],
            "issues,pull_requests,context",
            false,
            true,
        ),
        (
            vec![Repos, Issues, PullRequests],
            "repos,issues,pull_requests,context",
            true,
            true,
        ),
    ] {
        let options = crate::plugins::PluginOptions {
            readonly: Some(readonly),
            toolsets: Some(toolsets.clone()),
            ..Default::default()
        };
        let selected = github.tools(&options);
        let enabled = |tool: &str| selected.iter().any(|name| name == tool);
        assert_eq!(selected.iter().filter(|name| *name == "get_me").count(), 1);
        assert!(!enabled("get_team_members"));
        assert_eq!(enabled("search_repositories"), toolsets.contains(&Repos));
        assert_eq!(enabled("issue_read"), toolsets.contains(&Issues));
        assert_eq!(
            enabled("pull_request_read"),
            toolsets.contains(&PullRequests)
        );
        assert_eq!(
            enabled("issue_write"),
            !readonly && toolsets.contains(&Issues)
        );
        assert_eq!(
            enabled("create_pull_request"),
            !readonly && toolsets.contains(&PullRequests)
        );
        let handler = |request: &Request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
                unexpected => panic!("unexpected MCP request {unexpected}"),
            })
        };
        let (config, mut wire, server) = fixture(handler).await;
        let row = &config.servers["fixture"];
        // The fixture replaces the socket after validation; it does not add a
        // localhost exception to the production allowlist.
        let client = transport::build_client().unwrap();
        let url = url::Url::parse(&row.url).unwrap();
        let handle = Handle::current();
        let transport = if bearer {
            transport::Connection::new_bearer(
                client,
                url,
                handle,
                "clew_github".into(),
                "mcp-bearer-fixture".into(),
                Arc::new(Host),
                false,
            )
        } else {
            transport::Connection::new(client, url, handle, false)
        }
        .with_plugin_headers(github.headers(&options));
        transport.initialize().await.unwrap();
        transport.list(None, 10000).await.unwrap();
        transport.close(false, true);
        transport.wait_closed().await;
        let expected_header = format!("x-mcp-toolsets: {expected}");
        for (idx, method) in ["POST", "POST", "POST", "DELETE"].into_iter().enumerate() {
            let request = recv(&mut wire).await;
            assert_eq!(request.method, method, "{idx}");
            assert!(request.headers.lines().any(|line| line == expected_header));
            assert_eq!(request.headers.contains("x-mcp-readonly: true"), readonly);
            assert_eq!(
                request
                    .headers
                    .contains("authorization: bearer synthetic-fixture-only"),
                bearer
            );
        }
        server.abort();
    }
}

#[tokio::test]
async fn managed_unauthorized_reports_only_the_credential_actually_sent() {
    #[derive(Default)]
    struct Host(Mutex<Vec<String>>);
    impl oauth::OAuthAuthContext for Host {
        fn access<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            Box::pin(async { oauth::OAuthAccess::new("oauth-synthetic-only", 42).map(Some) })
        }

        fn current<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: u64,
        ) -> futures::future::BoxFuture<'a, Result<bool, oauth::OAuthError>> {
            Box::pin(async { Ok(true) })
        }

        fn protected_bearer<'a>(
            &'a self,
            _: &'a str,
            _: &'a url::Url,
            _: &'a str,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            Box::pin(async { oauth::OAuthAccess::new("bearer-synthetic-only", 0).map(Some) })
        }

        fn mark_rejected<'a>(
            &'a self,
            rejection: oauth::OAuthRejection<'a>,
        ) -> futures::future::BoxFuture<'a, ()> {
            Box::pin(async move {
                let identity = match rejection {
                    oauth::OAuthRejection::Grant { binding, access } => {
                        assert_eq!(access.header, "Bearer oauth-synthetic-only");
                        format!("{}:{}", binding.server_id(), access.grant_epoch())
                    }
                    oauth::OAuthRejection::Bearer {
                        id, url, reference, ..
                    } => {
                        assert_eq!(url.path(), "/mcp");
                        format!("{id}:{reference}")
                    }
                };
                self.0.lock().unwrap().push(identity);
            })
        }
    }

    for (status, auth, managed, expected, marks) in [
        (
            "401 Unauthorized",
            "bearer",
            true,
            McpError::AuthRequired,
            &["clew_github:mcp-bearer-current"][..],
        ),
        (
            "401 Unauthorized",
            "oauth",
            true,
            McpError::AuthRequired,
            &["clew_notion:42"][..],
        ),
        (
            "401 Unauthorized",
            "oauth",
            false,
            McpError::AuthRequired,
            &["clew_notion:42"][..],
        ),
        (
            "401 Unauthorized",
            "bearer",
            false,
            McpError::AuthRequired,
            &[][..],
        ),
        (
            "403 Forbidden",
            "bearer",
            true,
            McpError::AccessDenied,
            &[][..],
        ),
        (
            "401 Unauthorized",
            "anonymous",
            true,
            McpError::AuthRequired,
            &[][..],
        ),
    ] {
        let (config, mut wire, server) =
            fixture(move |_| Some(response(status, "WWW-Authenticate: Bearer\r\n", ""))).await;
        let host = Arc::new(Host::default());
        let row = &config.servers["fixture"];
        let client = transport::build_client().unwrap();
        let url = url::Url::parse(&row.url).unwrap();
        let handle = Handle::current();
        let mut conn = match auth {
            "bearer" => transport::Connection::new_bearer(
                client,
                url,
                handle,
                "clew_github".into(),
                "mcp-bearer-current".into(),
                host.clone(),
                false,
            ),
            "oauth" => {
                let binding = oauth::OAuthBinding::new(
                    "clew_notion",
                    &url::Url::parse("https://mcp.notion.com/mcp").unwrap(),
                    &serde_json::from_value(json!({})).unwrap(),
                )
                .unwrap();
                transport::Connection::new_authorized(
                    client,
                    url,
                    handle,
                    binding,
                    host.clone(),
                    false,
                )
            }
            _ => transport::Connection::new(client, url, handle, false),
        }
        .with_managed(managed);
        conn.observe_probe_challenge();
        assert_eq!(conn.initialize().await.err(), Some(expected));
        let actual = recv(&mut wire).await;
        assert_eq!(
            actual.headers.contains("authorization:"),
            auth != "anonymous"
        );
        assert_eq!(*host.0.lock().unwrap(), marks);
        assert!(wire.try_recv().is_err(), "no credential retry is permitted");
        server.abort();
    }
}

#[tokio::test]
async fn managed_dispatch_rechecks_policy_after_waiting_for_protected_access() {
    check_paused_admission(false).await;
}

#[tokio::test]
async fn resource_read_rechecks_policy_after_waiting_for_protected_access() {
    check_paused_admission(true).await;
}

async fn check_paused_admission(resource: bool) {
    #[derive(Default)]
    struct PausedVault {
        pause_next: std::sync::atomic::AtomicBool,
        entered: tokio::sync::Notify,
        proceed: tokio::sync::Notify,
    }
    impl oauth::OAuthAuthContext for PausedVault {
        fn access<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            unreachable!("bearer fixture")
        }
        fn current<'a>(
            &'a self,
            _: &'a oauth::OAuthBinding,
            _: u64,
        ) -> futures::future::BoxFuture<'a, Result<bool, oauth::OAuthError>> {
            unreachable!("bearer fixture")
        }
        fn protected_bearer<'a>(
            &'a self,
            _: &'a str,
            _: &'a url::Url,
            _: &'a str,
        ) -> futures::future::BoxFuture<'a, Result<Option<oauth::OAuthAccess>, oauth::OAuthError>>
        {
            Box::pin(async {
                if self
                    .pause_next
                    .swap(false, std::sync::atomic::Ordering::SeqCst)
                {
                    self.entered.notify_one();
                    self.proceed.notified().await;
                }
                oauth::OAuthAccess::new("synthetic-fixture-only", 0).map(Some)
            })
        }
    }

    let (mut config, mut wire, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_resources(request, json!({"resources":{}, "tools":{}})),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(
                request,
                json!({"tools":[definition("lookup"),definition("mutate")]}),
            ),
            "resources/list" => json_response(request, json!({"resources":[{"uri":"note://fixture","name":"note","mimeType":"text/plain"}]})),
            "tools/call" => json_response(
                request,
                json!({"content":[{"type":"text","text":"test only"}]}),
            ),
            other => panic!("unexpected fixture call: {other}"),
        })
    })
    .await;
    let row = config.servers.get_mut("fixture").unwrap();
    row.transport = McpTransport::BearerHttp("mcp-bearer-fixture".into());
    if resource {
        row.allow_resources = true;
    } else {
        row.owner = McpOwner::Plugin("fixture".into());
    }
    row.enabled_tools.push("mutate".into());
    let desired = Arc::new(Mutex::new(config.clone()));
    let source: McpConfigSource = {
        let desired = desired.clone();
        Arc::new(move || Ok(desired.lock().unwrap().clone()))
    };
    let vault = Arc::new(PausedVault::default());
    let permissions = EffectivePermissions::repository_read_only(std::env::current_dir().unwrap())
        .with_action_grants(&[], true)
        .unwrap();
    let owner = McpSession::new_with_auth(config, permissions, vault.clone()).unwrap();
    let cancellation = TurnCancellation::new();
    owner.discover(&cancellation).await.unwrap();
    let offered = owner.resolve("mcp__fixture__mutate").unwrap();
    let read = if resource {
        let ticket = owner.resolve_resource_list("fixture").unwrap();
        let page = owner.execute_resource(&ticket, &cancellation).await;
        let data: Value = serde_json::from_str(page.content()).unwrap();
        Some(
            owner
                .resolve_resource_read("fixture", data["resources"][0]["id"].as_str().unwrap())
                .unwrap(),
        )
    } else {
        None
    };

    vault
        .pause_next
        .store(true, std::sync::atomic::Ordering::SeqCst);
    let narrow = async {
        vault.entered.notified().await;
        let mut desired = desired.lock().unwrap();
        let row = desired.servers.get_mut("fixture").unwrap();
        if resource {
            row.allow_resources = false;
        } else {
            assert_eq!(row.enabled_tools.pop().as_deref(), Some("mutate"));
        }
        vault.proceed.notify_one();
    };
    let invoke = async {
        if let Some(read) = read {
            return owner
                .execute_resource_with_saved_binding(&read, &cancellation, Some(&source))
                .await;
        }
        owner
            .call_with_saved_binding(
                &offered,
                r#"{"query":"must not dispatch"}"#,
                &cancellation,
                Some(&source),
            )
            .await
    };
    let (rejected, ()) = tokio::join!(invoke, narrow);
    assert_mcp_failure(
        &rejected,
        if resource {
            "McpStaleResource"
        } else {
            "McpStaleTool"
        },
        false,
        false,
    );
    owner.shutdown().await;
    while let Ok(request) = wire.try_recv() {
        assert_ne!(request.body["method"], "tools/call", "old tool escaped");
        assert_ne!(
            request.body["method"], "resources/read",
            "old resource escaped"
        );
    }
    server.abort();
}

#[test]
fn retired_google_config_never_reactivates_old_credentials() {
    let executable = if cfg!(windows) {
        r"C:\fixture\gwscli.exe"
    } else {
        "/fixture/gwscli"
    };
    let row = json!({
        "transport":"guided_local_cli","owner":"plugin:google-workspace","enabled":true,
        "executable":executable,"sha256":"a".repeat(64),"auth_fingerprint":"b".repeat(64), "enabled_tools":["search_files","get_thread"]
    });
    let valid: McpConfig =
        serde_json::from_value(json!({"servers":{"clew_google_workspace":row}})).unwrap();
    assert!(valid.validate().is_ok());
    let row = &valid.servers["clew_google_workspace"];
    assert!(!row.enabled && row.enabled_tools.is_empty());
    assert!(
        !serde_json::to_string(&valid)
            .unwrap()
            .contains("executable")
    );
}
#[tokio::test]
async fn github_upstream_catalog_probe_runtime_and_read_only_call_agree() {
    let fixture_data: Value =
        serde_json::from_str(include_str!("../../tests/fixtures/mcp/github-tools.json")).unwrap();
    let tools = fixture_data["tools"].as_array().unwrap().clone();
    let selected = crate::plugins::by_id("github")
        .unwrap()
        .tools(&Default::default());
    assert!(selected.iter().any(|name| name == "get_me"));
    assert!(!selected.iter().any(|name| name == "get_team_members"));
    let (mut config, mut requests, server) = fixture(move |request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":tools})),
            "tools/call" => {
                if request.body["params"]["name"] == "get_me" {
                    assert_eq!(request.body["params"]["arguments"], json!({}));
                    return Some(json_response(
                        request,
                        json!({"content":[{"type":"text","text":"fixture-owner"}]}),
                    ));
                }
                assert_eq!(request.body["params"]["name"], "list_branches");
                assert_eq!(
                    request.body["params"]["arguments"],
                    json!({"owner":"github","repo":"github-mcp-server"})
                );
                json_response(
                    request,
                    json!({"content":[{"type":"text","text":"Fixture main branch"}]}),
                )
            }
            other => panic!("unexpected {other}"),
        })
    })
    .await;
    config.servers.get_mut("fixture").unwrap().enabled_tools = selected.clone();
    let cancel = TurnCancellation::new();
    let report =
        McpSession::probe_saved("fixture", &config.servers["fixture"], None, &cancel).await;
    assert_eq!(report.status, McpProbeStatus::Available);
    assert_eq!(report.tools.len(), 23);
    assert!(
        report
            .tools
            .iter()
            .all(|t| t.schema_supported && t.schema_diagnostic.is_none())
    );
    assert_eq!(report.selected_diagnostic(&selected), None);
    for expected in ["initialize", "notifications/initialized", "tools/list"] {
        assert_eq!(recv(&mut requests).await.body["method"], expected);
    }
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(requests.try_recv().is_err()); // Check connection never calls business tools.
    let session = McpSession::new(config).unwrap();
    session.discover(&cancel).await.unwrap();
    assert_eq!(session.specifications().len(), selected.len());
    let sample = json!({"owner":"github","repo":"github-mcp-server","sha":"main","query":"repo:github/github-mcp-server","method":"get","issue_number":1,"pullNumber":1});
    for original in fixture_data["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|tool| selected.iter().any(|name| tool["name"] == *name))
    {
        let tool = session
            .resolve(&format!(
                "mcp__fixture__{}",
                original["name"].as_str().unwrap()
            ))
            .unwrap();
        let mut args = serde_json::Map::new();
        for key in original["inputSchema"]["required"]
            .as_array()
            .unwrap_or(&vec![])
        {
            let key = key.as_str().unwrap();
            args.insert(key.into(), sample[key].clone());
        }
        assert!(
            tool.validate_arguments(&Value::Object(args.clone()).to_string())
                .is_ok(),
            "{}",
            original["name"]
        );
        if let Some(key) = args.keys().next().cloned() {
            args.remove(&key);
            assert!(
                tool.validate_arguments(&Value::Object(args).to_string())
                    .is_err()
            );
        }
    }
    let identity = session.resolve("mcp__fixture__get_me").unwrap();
    let profile = session.call_async(&identity, "{}", &cancel).await;
    assert!(!profile.is_error() && profile.content().contains("fixture-owner"));
    let tool = session.resolve("mcp__fixture__list_branches").unwrap();
    let result = session
        .call_async(
            &tool,
            r#"{"owner":"github","repo":"github-mcp-server"}"#,
            &cancel,
        )
        .await;
    assert!(!result.is_error(), "{}", result.content());
    for expected in [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "tools/call",
        "tools/call",
    ] {
        assert_eq!(recv(&mut requests).await.body["method"], expected);
    }
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn catalog_more_than_sixteen_pages_isolates_duplicate_names_in_probe_and_runtime() {
    let (mut config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => {
                let i = request.body["params"]["cursor"].as_str().map_or(0, |v| v.parse::<usize>().unwrap());
                let page = match i {
                    0 => json!({"tools":[definition("conflict")], "nextCursor":"1"}),
                    17 => json!({"tools":[definition("lookup"),definition("conflict")]}),
                    _ => json!({"tools":[definition(&format!("item{i}"))], "nextCursor":(i+1).to_string()}),
                };
                json_response(request, page)
            }
            _ => panic!("unexpected fixture request"),
        })
    }).await;
    let selection = vec!["lookup".to_string(), "conflict".to_string()];
    config.servers.get_mut("fixture").unwrap().enabled_tools = selection.clone();
    let cancel = TurnCancellation::new();
    let report =
        McpSession::probe_saved("fixture", &config.servers["fixture"], None, &cancel).await;
    assert_eq!(
        report.selected_diagnostic(&selection),
        Some("McpPartialTools")
    );
    assert_eq!(
        report.selected_diagnostic(&selection[1..]),
        Some(McpError::Catalog.code())
    );
    let mut conflicts = report.tools.iter().filter(|t| t.name == "conflict");
    let conflict = conflicts.next().unwrap();
    assert!(conflicts.next().is_none());
    assert!(!conflict.schema_supported);
    assert_eq!(
        conflict.schema_diagnostic.as_ref().unwrap().code,
        "duplicate_tool_name"
    );
    let session = McpSession::new(config).unwrap();
    session.discover(&cancel).await.unwrap();
    assert_eq!(session.specifications().len(), 1);
    assert!(session.resolve("mcp__fixture__lookup").is_some());
    assert!(session.resolve("mcp__fixture__conflict").is_none());
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn catalog_rejects_repeated_cursor_and_counts_duplicate_entries() {
    for repeat_cursor in [true, false] {
        let (config, _requests, server) = fixture(move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" if repeat_cursor => json_response(
                    request,
                    json!({"tools":[definition("lookup")],"nextCursor":"repeat"}),
                ),
                "tools/list" => {
                    let mut tools = vec![definition("lookup"); MAX_CATALOG_ENTRIES];
                    tools.push(definition("lookup"));
                    json_response(request, json!({"tools":tools}))
                }
                _ => panic!("unexpected fixture request"),
            })
        })
        .await;
        let session = McpSession::new(config).unwrap();
        assert_eq!(
            session.discover(&TurnCancellation::new()).await,
            Err(McpError::Catalog)
        );
        session.shutdown().await;
        server.abort();
    }
}

#[tokio::test]
async fn incompatible_selected_tool_is_skipped_in_probe_and_runtime() {
    let (mut config, _requests, server) = fixture(|request| {
        if request.method=="DELETE" {return Some(response("204 No Content","",""));}
        Some(match request.body["method"].as_str().unwrap() {
            "initialize"=>init_response(request),
            "notifications/initialized"=>response("202 Accepted","",""),
            "tools/list"=>json_response(request,json!({"tools":[definition("lookup"),
                {"name":"invalid","inputSchema":{"type":"object","properties":{"remote":{"$ref":"https://example.invalid/schema"}}}}]})),
            other=>panic!("unexpected {other}")
        })
    }).await;
    let cancel = TurnCancellation::new();
    for (selected, expected, count) in [
        (
            vec!["lookup", "invalid", "missing"],
            Some("McpPartialTools"),
            1,
        ),
        (vec!["invalid"], Some("McpInvalidSchema"), 0),
        (vec!["missing"], Some("McpNoMatchingTools"), 0),
    ] {
        config.servers.get_mut("fixture").unwrap().enabled_tools =
            selected.iter().map(|s| s.to_string()).collect();
        let report =
            McpSession::probe_saved("fixture", &config.servers["fixture"], None, &cancel).await;
        assert_eq!(
            report.selected_diagnostic(&config.servers["fixture"].enabled_tools),
            expected
        );
        let bad = report.tools.iter().find(|t| t.name == "invalid").unwrap();
        assert_eq!(
            bad.schema_diagnostic.as_ref().unwrap().code,
            "schema_external_reference"
        );
        let session = McpSession::new(config.clone()).unwrap();
        let result = session.discover(&cancel).await;
        if count == 1 {
            assert!(result.is_ok());
        } else {
            assert_eq!(result.unwrap_err().code(), expected.unwrap());
        }
        assert_eq!(session.specifications().len(), count);
        assert!(session.resolve("mcp__fixture__invalid").is_none());
        session.shutdown().await;
    }
    server.abort();
}

#[tokio::test]
async fn probe_and_runtime_share_description_budget() {
    let (config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => {
                let mut tool = definition("lookup");
                tool["description"] = json!("x".repeat(MAX_DESCRIPTION_BYTES + 1));
                json_response(request, json!({"tools":[tool]}))
            }
            other => panic!("unexpected {other}"),
        })
    })
    .await;
    let cancel = TurnCancellation::new();
    let report =
        McpSession::probe_saved("fixture", &config.servers["fixture"], None, &cancel).await;
    assert_eq!(report.code, None);
    let description = report.tools[0].description.as_deref().unwrap();
    assert!(description.len() <= MAX_DESCRIPTION_BYTES && description.ends_with('…'));
    let session = McpSession::new(config).unwrap();
    session.discover(&cancel).await.unwrap();
    assert!(
        session.specifications()[0]
            .description()
            .ends_with(description)
    );
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn unsupported_tools_only_keep_an_explicitly_negotiated_resource_directory() {
    for advertised in [false, true] {
        let (mut config, _requests, server) = fixture(move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_resources(
                    request,
                    if advertised {
                        json!({"tools":{},"resources":{}})
                    } else {
                        json!({"tools":{}})
                    },
                ),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" => json_response(
                    request,
                    json!({"tools":[{"name":"lookup","inputSchema":{"type":"not-a-type"}}]}),
                ),
                other => panic!("unexpected {other}"),
            })
        })
        .await;
        config.servers.get_mut("fixture").unwrap().allow_resources = true;
        let session = McpSession::new(config).unwrap();
        let result = session.discover(&TurnCancellation::new()).await;
        assert_eq!(result.is_ok(), advertised);
        if !advertised {
            assert_eq!(result.unwrap_err(), McpError::InvalidSchema);
        }
        assert!(session.specifications().is_empty());
        session.shutdown().await;
        server.abort();
    }
}
#[tokio::test]
async fn no_tool_capability_has_the_same_selected_diagnostic() {
    let (config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_resources(request, json!({})),
            "notifications/initialized" => response("202 Accepted", "", ""),
            other => panic!("unexpected {other}"),
        })
    })
    .await;
    let cancel = TurnCancellation::new();
    let report =
        McpSession::probe_saved("fixture", &config.servers["fixture"], None, &cancel).await;
    assert_eq!(
        report.selected_diagnostic(&config.servers["fixture"].enabled_tools),
        Some("McpNoMatchingTools")
    );
    let session = McpSession::new(config).unwrap();
    assert_eq!(
        session.discover(&cancel).await.unwrap_err(),
        McpError::NoMatchingTools
    );
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn unselected_long_description_does_not_break_selected_tools() {
    let (config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => {
                let mut hidden = definition("not_selected");
                hidden["description"] = json!("x".repeat(MAX_DESCRIPTION_BYTES + 1));
                json_response(request, json!({"tools":[definition("lookup"),hidden]}))
            }
            other => panic!("unexpected {other}"),
        })
    })
    .await;
    let cancel = TurnCancellation::new();
    let report =
        McpSession::probe_saved("fixture", &config.servers["fixture"], None, &cancel).await;
    assert_eq!(report.status, McpProbeStatus::Available);
    assert_eq!(
        report.selected_diagnostic(&config.servers["fixture"].enabled_tools),
        None
    );
    let session = McpSession::new(config).unwrap();
    session.discover(&cancel).await.unwrap();
    assert_eq!(session.specifications().len(), 1);
    assert!(session.resolve("mcp__fixture__lookup").is_some());
    assert!(session.resolve("mcp__fixture__not_selected").is_none());
    session.shutdown().await;
    server.abort();
}

#[test]
fn identity_authentication_note_requires_the_managed_github_endpoint() {
    let mut row = github_header_row(true);
    row.transport = McpTransport::BearerHttp("mcp-bearer-github-device-fixture".into());
    let managed = row.endpoint("clew_github").unwrap();
    let note = authentication_note(&managed, "get_me").unwrap();
    assert!(note.contains("Device Flow") && !note.contains("fixture"));
    assert!(authentication_note(&managed, "list_branches").is_none());
    row.owner = McpOwner::Manual;
    row.plugin_headers = None;
    assert!(authentication_note(&row.endpoint("clew_github").unwrap(), "get_me").is_none());
}

#[test]
fn embedded_file_text_survives_without_uri_blob_or_metadata() {
    let wire = serde_json::from_value(json!({"content":[
        {"type":"text","text":"successfully downloaded text file (SHA: abc)"},
        {"type":"resource","resource":{"uri":"file:///private","text":"# README\n你好","mimeType":"text/markdown","_meta":{"secret":"private"}}},
        {"type":"resource","resource":{"uri":"test://private","blob":"cHJpdmF0ZQ=="}}
    ]})).unwrap();
    let result = transport::project(wire).unwrap();
    let value: Value = serde_json::from_str(result.content()).unwrap();
    assert_eq!(value["content"][1]["text"], "# README\n你好");
    assert!(!result.content().contains("private"));
    assert!(!result.content().contains("cHJpdmF0ZQ=="));
}

#[test]
fn oversized_results_keep_bounded_utf8_preview_and_cursor() {
    for wire in [
        json!({"content":[{"type":"text","text":format!("first{}last","中\"\n".repeat(12000))}]}),
        json!({"content":[],"structuredContent":{"items":["first","中".repeat(15000)],"next":"last"}}),
    ] {
        let result = transport::project(serde_json::from_value(wire).unwrap()).unwrap();
        assert!(!result.is_error());
        assert!(result.content().len() <= transport::MAX_OUTPUT_BYTES);
        let value: Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(value["truncated"], true);
        let preview = value["preview"].as_str().unwrap();
        assert!(preview.contains("first") && preview.contains("last"));
    }
}

#[test]
fn tool_error_is_distinct_from_rpc_failure_and_preserves_content() {
    let wire = serde_json::from_value(
        json!({"isError":true,"content":[{"type":"text","text":"private diagnostic"}]}),
    )
    .unwrap();
    let result = transport::project(wire).unwrap();
    assert!(result.is_error());
    assert!(result.content().contains("private diagnostic"));
}

#[tokio::test]
async fn stalled_endpoint_cannot_discard_a_healthy_sibling() {
    let (mut config, mut stalled, slow) = fixture(|_| None).await;
    let (mut healthy, mut ready, fast) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(
                request,
                json!({"tools":[definition("_lookup"),definition("bad/name")]}),
            ),
            _ => panic!("unexpected business call"),
        })
    })
    .await;
    let mut row = healthy.servers.remove("fixture").unwrap();
    row.enabled_tools = vec!["_lookup".into()];
    config.servers.insert("second".into(), row);
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    let observe = async {
        assert_eq!(recv(&mut stalled).await.body["method"], "initialize");
        assert_eq!(recv(&mut ready).await.body["method"], "initialize");
    };
    let (result, ()) = tokio::join!(session.discover(&cancel), observe);
    result.unwrap();
    assert!(
        session
            .resolve(&config::alias("second", "_lookup"))
            .is_some()
    );
    assert_eq!(
        session.0.state.lock().unwrap().server_errors["fixture"],
        McpError::Timeout
    );
    session.shutdown().await;
    slow.abort();
    fast.abort();
}

#[tokio::test]
async fn github_issues_scope_only_offers_account_lookup_when_peer_publishes_it() {
    let mut ready_revision = None;
    for (publishes_account, description) in [(true, "first"), (true, "changed"), (false, "changed")]
    {
        let (fixture_config, mut requests, worker) = fixture(move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            assert!(
                request
                    .headers
                    .lines()
                    .any(|header| header == "x-mcp-toolsets: issues,context")
            );
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" => {
                    let mut issue = definition("issue_read");
                    issue["description"] = json!(description);
                    let mut tools = vec![issue, definition("list_branches")];
                    if publishes_account {
                        tools.push(definition("get_me"));
                    }
                    json_response(request, json!({"tools":tools}))
                }
                "tools/call" => {
                    assert!(publishes_account);
                    assert_eq!(request.body["params"]["name"], "get_me");
                    json_response(
                        request,
                        json!({"content":[{"type":"text","text":"fixture account"}]}),
                    )
                }
                _ => panic!("unexpected fixture request"),
            })
        })
        .await;
        // Validate the normal built-in Issues selection before routing the
        // wire to our synthetic peer. No actual GitHub connection or account.
        let config: McpConfig = serde_json::from_value(json!({"servers":{"clew_github":{
                "enabled":true,"owner":"plugin:github","transport":"streamable_http",
                "url":"https://api.githubcopilot.com/mcp/",
                "enabled_tools":["issue_read","get_me"],
                "plugin_headers":{"readonly":true,"toolsets":["issues"]}
        }}}))
        .unwrap();
        let mut owner = McpSession::new(config).unwrap();
        let inner = Arc::get_mut(&mut owner.0).unwrap();
        let Target::Http { url, catalog, .. } = &mut inner.endpoints[0].target else {
            panic!("fixture expected HTTP");
        };
        *url = url::Url::parse(&fixture_config.servers["fixture"].url).unwrap();
        *catalog = false;
        let stop = TurnCancellation::new();
        owner.discover(&stop).await.unwrap();
        assert!(owner.resolve("mcp__clew_github__list_branches").is_none());
        assert!(owner.resolve("mcp__clew_github__issue_read").is_some());
        let directory = owner.service_directory();
        assert_eq!(directory.len(), 1);
        assert!(directory[0].is_valid());
        let row = serde_json::to_value(&directory[0]).unwrap();
        assert_eq!(row["toolsets"], json!(["issues"]));
        assert_eq!(row["account_lookup_available"], publishes_account);
        assert_eq!(
            row["available_tools"],
            if publishes_account { 2 } else { 1 }
        );
        assert_eq!(
            row["status"],
            if publishes_account {
                "ready"
            } else {
                "partial"
            }
        );

        assert_eq!(row["catalog_revision"].as_str().unwrap().len(), 24);
        if publishes_account {
            if let Some(previous) = ready_revision.replace(directory[0].clone()) {
                let before = crate::world_state::WorldStateSnapshot {
                    mcp_service_directory: BTreeMap::from([("clew_github".into(), previous)]),
                    ..Default::default()
                };
                let after = crate::world_state::WorldStateSnapshot {
                    mcp_service_directory: BTreeMap::from([(
                        "clew_github".into(),
                        directory[0].clone(),
                    )]),
                    ..Default::default()
                };
                let delta = after
                    .update_from(Some(&before))
                    .expect("same-count catalog replacement needs a delta");
                assert!(delta.is_valid());
                assert_eq!(delta.mcp_service_delta.len(), 1);
                assert_eq!(
                    delta.mcp_service_delta["clew_github"].as_ref(),
                    Some(&directory[0])
                );
            }
        }
        let account = owner.resolve("mcp__clew_github__get_me");
        assert_eq!(account.is_some(), publishes_account);
        if let Some(account) = account {
            let result = owner
                .call_async(&account, r#"{"query":"current account"}"#, &stop)
                .await;
            assert!(!result.is_error());
            assert!(result.content().contains("fixture account"));
        }
        owner.shutdown().await;
        let mut calls = Vec::new();
        while let Ok(request) = requests.try_recv() {
            if request.body["method"] == "tools/call" {
                calls.push(request.body["params"]["name"].clone());
            }
        }
        assert_eq!(
            calls,
            if publishes_account {
                vec![json!("get_me")]
            } else {
                vec![]
            }
        );
        worker.abort();
    }
}

#[test]
fn block4_configuration_isolates_bad_rows_and_preserves_repair_data() {
    let raw = json!({"future":true,"servers": {
        "healthy":{"transport":"streamable_http","url":"https://example.org/mcp", "enabled":true, "future":"accepted"},
        "bad":{"transport":"future_transport","enabled":true,"opaque":{"future":3}},
        "clew_github":{"owner":"plugin:github","transport":"streamable_http","url":false,"enabled":true,"trust_read_only_hints":true},
        "third_party":{"owner":"external-plugin:fixture","transport":"stdio","command":false,"enabled":true},
        "bad_owner":{"owner":"plugin:INVALID","transport":"future_transport","enabled":true},
        "disabled":{"transport":"stdio","command":"node","args":["-e","unsafe"],"enabled":false}
    }});
    let config: McpConfig = serde_json::from_value(raw.clone()).unwrap();
    assert!(config.validate().is_ok());
    assert_eq!(
        config
            .endpoints()
            .unwrap()
            .iter()
            .map(|e| e.id.as_str())
            .collect::<Vec<_>>(),
        ["healthy"]
    );
    let stored = serde_json::to_value(&config).unwrap();
    for (id, expected_owner) in [
        ("bad", McpOwner::Manual),
        ("clew_github", McpOwner::Plugin("github".into())),
        ("third_party", McpOwner::ExternalPlugin("fixture".into())),
        ("bad_owner", McpOwner::Manual),
    ] {
        let row = &config.servers[id];
        assert_eq!(row.owner, expected_owner);
        assert!(!row.enabled && !row.trust_read_only_hints);
        assert!(row.invalid_config.is_some());
        assert!(row.endpoint(id).is_err());
        assert_eq!(stored["servers"][id], raw["servers"][id]);
    }
    assert!(!format!("{config:?}").contains("opaque"));
    let duplicate =
        r#"{"servers":{"bad":{"transport":"stdio","command":"node","command":"python"}}}"#;
    assert!(serde_json::from_str::<McpConfig>(duplicate).is_err());
}

#[test]
fn block4_stdio_path_env_literals_and_launch_guards() {
    for command in ["npx", "uvx", "node", "python3"] {
        let row: McpServerConfig = serde_json::from_value(json!({
            "transport":"stdio","command":command,"args":["server.js"],
            "env_literals":{"LOG_LEVEL":"debug","PORT":"8080","CACHE_KEY":"cache","SORT_KEY":"name","HOTKEY":"Ctrl+A"}
        }))
        .unwrap();
        assert!(row.endpoint("local").is_ok(), "{command}");
    }
    for key in [
        "API_KEY",
        "ACCESS_KEY",
        "PRIVATE_KEY",
        "SECRET_KEY",
        "AUTH_KEY",
        "SIGNING_KEY",
        "ENCRYPTION_KEY",
        "MASTER_KEY",
        "CLIENT_KEY",
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "CREDENTIAL",
        "AUTHORIZATION",
    ] {
        let row: McpServerConfig = serde_json::from_value(json!({
            "transport":"stdio","command":"node","args":["server.js"],
            "env_literals":{(key):"ordinary-looking-value"}
        }))
        .unwrap();
        assert!(row.endpoint("local").is_err(), "{key}");
    }
    for (command, args, env) in [
        ("node", json!(["-e", "unsafe"]), json!({})),
        ("python3", json!(["-c", "unsafe"]), json!({})),
        ("cmd", json!(["/c", "unsafe"]), json!({})),
        ("npx.cmd", json!(["-c", "unsafe"]), json!({})),
        ("npx.bat", json!(["--call", "unsafe"]), json!({})),
        (
            "node",
            json!(["server.js"]),
            json!({"NPM_CONFIG_NODE_OPTIONS":"--eval=unsafe"}),
        ),
        ("node", json!(["server.js"]), json!({"TOKEN":"secret"})),
        (
            "node",
            json!(["server.js"]),
            json!({"SERVICE_API_KEY":"secret"}),
        ),
        (
            "node",
            json!(["server.js"]),
            json!({"aws_access_key_id":"secret"}),
        ),
        ("node", json!(["server.js"]), json!({"KEY":"secret"})),
        (
            "node",
            json!(["server.js"]),
            json!({"CLIENT_SECRET":"secret"}),
        ),
        ("node", json!(["server.js"]), json!({"DB_PASSWD":"secret"})),
        (
            "node",
            json!(["server.js"]),
            json!({"CREDENTIALS":"secret"}),
        ),
        (
            "node",
            json!(["server.js"]),
            json!({"CACHE_KEY":"ghp_01234567890123456789"}),
        ),
    ] {
        let row: McpServerConfig = serde_json::from_value(json!({
            "transport":"stdio","command":command,"args":args,"env_literals":env
        }))
        .unwrap();
        assert!(row.endpoint("local").is_err());
    }
}

#[tokio::test]
async fn block4_third_party_read_only_requires_explicit_local_trust() {
    for trusted in [false, true] {
        let (mut config, _requests, server) = fixture(|request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("200 OK", "", ""),
                "tools/list" => {
                    let mut tool = definition("lookup");
                    tool["annotations"] = json!({"readOnlyHint":true});
                    json_response(request, json!({"tools":[tool]}))
                }
                _ => panic!("no business request expected"),
            })
        })
        .await;
        config
            .servers
            .get_mut("fixture")
            .unwrap()
            .trust_read_only_hints = trusted;
        let mut changed = config.clone();
        changed
            .servers
            .get_mut("fixture")
            .unwrap()
            .trust_read_only_hints = !trusted;
        let source: McpConfigSource = Arc::new(move || Ok(changed.clone()));
        let session = McpSession::new(config).unwrap();
        session.discover(&TurnCancellation::new()).await.unwrap();
        assert_eq!(
            session
                .resolve("mcp__fixture__lookup")
                .unwrap()
                .requires_approval(),
            !trusted
        );
        assert_eq!(
            session.check_saved_binding(&source, "fixture", Some("lookup")),
            Err(McpError::StaleTool)
        );
        session.shutdown().await;
        server.abort();
    }
}

#[tokio::test]
async fn block4_http_404_reinitializes_without_replaying_tool() {
    let initialized = Arc::new(AtomicUsize::new(0));
    let called = Arc::new(AtomicUsize::new(0));
    let inits = initialized.clone();
    let calls = called.clone();
    let (config, _requests, server) = fixture(move |request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => {
                let n = inits.fetch_add(1, Ordering::SeqCst);
                assert!(!request.headers.contains("mcp-session-id:"));
                init_response(request)
                    .replace("fixture-only", if n == 0 { "initial" } else { "renewed" })
            }
            "notifications/initialized" => response("200 OK", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => {
                calls.fetch_add(1, Ordering::SeqCst);
                response("404 Not Found", "", "")
            }
            _ => panic!("unexpected request"),
        })
    })
    .await;
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let tool = session.resolve("mcp__fixture__lookup").unwrap();
    let result = session
        .call_async(&tool, r#"{"query":"fixture"}"#, &cancel)
        .await;
    assert!(result.is_error());
    assert_eq!(initialized.load(Ordering::SeqCst), 2);
    assert_eq!(called.load(Ordering::SeqCst), 1);
    assert!(session.resolve("mcp__fixture__lookup").is_none());
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn block4_http_404_reinitialize_rechecks_saved_binding_before_acknowledgement() {
    let saved: Arc<Mutex<Option<McpConfig>>> = Arc::new(Mutex::new(None));
    let peer_config = saved.clone();
    let initialized = Arc::new(AtomicUsize::new(0));
    let inits = initialized.clone();
    let (config, mut requests, server) = fixture(move |request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => {
                let n = inits.fetch_add(1, Ordering::SeqCst);
                if n == 1 {
                    // The first retry POST was admitted. Revoke while the peer
                    // is answering it, before the initialized notification.
                    peer_config
                        .lock()
                        .unwrap()
                        .as_mut()
                        .unwrap()
                        .servers
                        .get_mut("fixture")
                        .unwrap()
                        .enabled = false;
                }
                init_response(request)
                    .replace("fixture-only", if n == 0 { "initial" } else { "renewed" })
            }
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => response("404 Not Found", "", ""),
            _ => panic!("unexpected request"),
        })
    })
    .await;
    *saved.lock().unwrap() = Some(config.clone());
    let source: McpConfigSource = Arc::new(move || Ok(saved.lock().unwrap().clone().unwrap()));
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let tool = session.resolve("mcp__fixture__lookup").unwrap();
    let result = session
        .call_with_saved_binding(&tool, r#"{"query":"fixture"}"#, &cancel, Some(&source))
        .await;
    assert_mcp_failure(&result, "McpStaleTool", true, true);
    assert_eq!(initialized.load(Ordering::SeqCst), 2);
    assert!(session.resolve("mcp__fixture__lookup").is_none());
    session.shutdown().await;
    let mut posts = Vec::new();
    while let Ok(request) = requests.try_recv() {
        if request.method == "POST" {
            posts.push(request.body["method"].as_str().unwrap().to_owned());
        }
    }
    assert_eq!(
        posts,
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
            "initialize"
        ]
    );
    server.abort();
}

#[tokio::test]
async fn block4_rotated_http_session_and_legacy_protocol_are_accepted() {
    let (config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" { return Some(response("204 No Content", "", "")); }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request).replace("2025-06-18", "2024-11-05"),
            "notifications/initialized" => response("200 OK", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]}))
                .replace("Content-Type: application/json", "Mcp-Session-Id: rotated\r\nContent-Type: application/json"),
            "tools/call" => {
                assert!(request.headers.contains("mcp-session-id: rotated"));
                json_response(request, json!({"isError":true,"content":[{"type":"text","text":"precise service error"}]}))
            }
            _ => panic!("unexpected request"),
        })
    }).await;
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let tool = session.resolve("mcp__fixture__lookup").unwrap();
    let result = session
        .call_async(&tool, r#"{"query":"fixture"}"#, &cancel)
        .await;
    assert!(result.is_error());
    assert!(result.content().contains("precise service error"));
    assert!(session.resolve("mcp__fixture__lookup").is_some());
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn block4_allowlist_filters_before_catalog_entry_quota() {
    let (config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => {
                let mut tools = (0..300)
                    .map(|n| definition(&format!("irrelevant_{n}")))
                    .collect::<Vec<_>>();
                tools.push(definition("lookup"));
                json_response(request, json!({"tools":tools}))
            }
            _ => panic!("no business call expected"),
        })
    })
    .await;
    let session = McpSession::new(config).unwrap();
    session.discover(&TurnCancellation::new()).await.unwrap();
    assert_eq!(session.specifications().len(), 1);
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn block4_other_server_executes_while_one_server_lock_is_held() {
    let handler = |request: &Request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => {
                json_response(request, json!({"content":[{"type":"text","text":"ok"}]}))
            }
            _ => panic!("unexpected request"),
        })
    };
    let (mut config, _requests, server) = fixture(handler).await;
    let (mut sibling, _other_requests, other_server) = fixture(handler).await;
    config
        .servers
        .insert("other".into(), sibling.servers.remove("fixture").unwrap());
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let held = session.server_operation("fixture");
    let guard = held.lock().await;
    let tool = session.resolve("mcp__other__lookup").unwrap();
    let result = tokio::time::timeout(
        Duration::from_secs(2),
        session.call_async(&tool, r#"{"query":"fixture"}"#, &cancel),
    )
    .await
    .unwrap();
    assert!(!result.is_error());
    drop(guard);
    session.shutdown().await;
    server.abort();
    other_server.abort();
}

#[tokio::test]
async fn block4_sse_plain_heartbeat_and_server_requests_do_not_interrupt_result() {
    let unsupported = Arc::new(AtomicUsize::new(0));
    let replies = unsupported.clone();
    let (config, _requests, server) = fixture(move |request| {
        if request.method == "DELETE" { return Some(response("204 No Content", "", "")); }
        if request.body.get("error").is_some() {
            assert_eq!(request.body["error"]["code"], -32601);
            replies.fetch_add(1, Ordering::SeqCst); return Some(response("200 OK", "", ""));
        }
        if request.body.get("result").is_some() { return Some(response("200 OK", "", "")); }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("200 OK", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" => {
                let frames = [
                    json!({"jsonrpc":"2.0","id":"roots","method":"roots/list","params":{}}),
                    json!({"jsonrpc":"2.0","id":"ping","method":"ping"}),
                    json!({"jsonrpc":"2.0","id":request.body["id"],"result":{"content":[{"type":"text","text":"after heartbeat"}]}}),
                ];
                let body = format!("data: heartbeat\n\n{}", frames.iter().map(|v| format!("data: {v}\n\n")).collect::<String>());
                response("200 OK", "Content-Type: text/event-stream\r\n", body)
            }
            _ => panic!("unexpected request"),
        })
    }).await;
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let tool = session.resolve("mcp__fixture__lookup").unwrap();
    let result = session
        .call_async(&tool, r#"{"query":"fixture"}"#, &cancel)
        .await;
    assert!(!result.is_error());
    assert!(result.content().contains("after heartbeat"));
    assert_eq!(unsupported.load(Ordering::SeqCst), 1);
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn block4_bad_reload_keeps_good_connection_and_explicit_removal_still_retires() {
    let (config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            _ => panic!("no business call expected"),
        })
    })
    .await;
    let permissions = EffectivePermissions::repository_read_only(std::env::current_dir().unwrap());
    let session = McpSession::new_with_permissions(config.clone(), permissions).unwrap();
    let saved = Arc::new(Mutex::new(Ok(config.clone())));
    let source: McpConfigSource = {
        let saved = saved.clone();
        Arc::new(move || saved.lock().unwrap().clone())
    };
    let broker = crate::approvals::ApprovalBroker::new(crate::approvals::ApprovalMode::Ask, 2);
    let version = broker.mode_snapshot().1;
    let cancel = TurnCancellation::new();
    session.reload(&source, &broker, version, &cancel).await;
    let tool = session.resolve("mcp__fixture__lookup").unwrap();
    let connection = session.bound_connection(&tool).unwrap();
    *saved.lock().unwrap() = Err(McpError::InvalidConfig);
    session.reload(&source, &broker, version, &cancel).await;
    assert!(Arc::ptr_eq(
        &connection,
        &session.bound_connection(&tool).unwrap()
    ));
    let mut bad_row = config;
    bad_row.servers.get_mut("fixture").unwrap().url = "invalid".into();
    *saved.lock().unwrap() = Ok(bad_row);
    session.reload(&source, &broker, version, &cancel).await;
    assert!(Arc::ptr_eq(
        &connection,
        &session.bound_connection(&tool).unwrap()
    ));
    assert!(matches!(
        session.runtime_status(&source),
        McpRuntimeStatus::Partial { .. }
    ));
    *saved.lock().unwrap() = Ok(McpConfig::default());
    session.reload(&source, &broker, version, &cancel).await;
    assert!(session.bound_connection(&tool).is_none());
    session.shutdown().await;
    server.abort();
}

#[test]
fn block4_stdio_cleanup_keys_are_per_server_and_argv() {
    let row: McpServerConfig =
        serde_json::from_value(json!({"transport":"stdio","command":"node","args":["one.js"]}))
            .unwrap();
    let alpha = row.endpoint("alpha").unwrap();
    let beta = row.endpoint("beta").unwrap();
    assert_ne!(alpha.stdio_identity(), beta.stdio_identity());
    let other: McpServerConfig =
        serde_json::from_value(json!({"transport":"stdio","command":"node","args":["two.js"]}))
            .unwrap();
    assert_ne!(
        alpha.stdio_identity(),
        other.endpoint("alpha").unwrap().stdio_identity()
    );
}

#[tokio::test]
async fn block4_resource_multiple_contents_null_and_parameterized_text_mime() {
    let (mut config, _requests, server) = fixture(|request| {
        if request.method == "DELETE" { return Some(response("204 No Content", "", "")); }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_resources(request, json!({"resources":{}})),
            "notifications/initialized" => response("200 OK", "", ""),
            "resources/list" => json_response(request, json!({"resources":[{"uri":"test://bundle","name":"Bundle","mimeType":null}], "nextCursor":null})),
            "resources/read" => json_response(request, json!({"contents":[
                {"uri":"test://bundle/one","text":"SELECT 1","blob":null,"mimeType":"application/sql; charset=utf-8"},
                {"uri":"test://bundle/two","text":"enabled = true","mimeType":"application/toml"}
            ]})),
            _ => panic!("unexpected request"),
        })
    }).await;
    resources_only(&mut config);
    let session = McpSession::new(config).unwrap();
    let cancel = TurnCancellation::new();
    session.discover(&cancel).await.unwrap();
    let list = session.resolve_resource_list("fixture").unwrap();
    let listed = session.execute_resource(&list, &cancel).await;
    let listed: Value = serde_json::from_str(listed.content()).unwrap();
    let id = listed["resources"][0]["id"].as_str().unwrap();
    let read = session.resolve_resource_read("fixture", id).unwrap();
    let result = session.execute_resource(&read, &cancel).await;
    assert!(!result.is_error(), "{}", result.content());
    assert!(result.content().contains("SELECT 1"));
    assert!(result.content().contains("enabled = true"));
    assert!(!result.content().contains("test://"));
    session.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn block4_agent_registry_dispatches_other_server_while_first_call_is_waiting() {
    for fixed_dispatch in [false, true] {
        exercise_parallel_mcp_agent_batch(fixed_dispatch).await;
    }
}

async fn exercise_parallel_mcp_agent_batch(fixed_dispatch: bool) {
    use crate::approvals::{ApprovalBroker, ApprovalMode};
    use crate::{
        Agent, AgentLimits, Model, ModelCapabilities, ModelError, ModelRequest, ModelResponse,
        ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent, ToolExecutor,
        ToolRegistry,
    };
    struct BatchModel {
        sampled: bool,
        fixed_dispatch: bool,
    }
    impl Model for BatchModel {
        fn capabilities(&self) -> ModelCapabilities {
            ModelCapabilities {
                mcp_tool_dispatch: self.fixed_dispatch,
                ..Default::default()
            }
        }

        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            if self.sampled {
                return Ok(ModelResponse::final_text("done"));
            }
            self.sampled = true;
            assert_eq!(request.dispatches_mcp_tools(), self.fixed_dispatch);
            let names: Vec<_> = request.top_level_tools().map(|spec| spec.name()).collect();
            let wrapper = "call_mcp_tool";
            assert_eq!(names.contains(&wrapper), self.fixed_dispatch);
            let calls = ["slow", "fast"].map(|id| {
                let alias = format!("mcp__{id}__lookup");
                assert_eq!(names.contains(&alias.as_str()), !self.fixed_dispatch);
                let args = json!({"query":"synthetic"});
                let (tool, args) = if self.fixed_dispatch {
                    (wrapper.to_owned(), json!({"tool":alias, "arguments":args}))
                } else {
                    (alias, args)
                };
                ToolCallIntent::new(ProviderCallId::new(id), tool, args.to_string())
            });
            Ok(ModelResponse::tool_calls(calls).unwrap())
        }
    }
    let handler = |request: &Request, slow| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" | "notifications/cancelled" => {
                response("202 Accepted", "", "")
            }
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            "tools/call" if slow => return None,
            "tools/call" => json_response(
                request,
                json!({"content":[{"type":"text","text":"fast-result"}]}),
            ),
            _ => panic!("unexpected fixture request"),
        })
    };
    let (mut slow, mut slow_wire, slow_server) = fixture(move |r| handler(r, true)).await;
    let (mut fast, mut fast_wire, fast_server) = fixture(move |r| handler(r, false)).await;
    let config = McpConfig {
        servers: BTreeMap::from([
            ("slow".into(), slow.servers.remove("fixture").unwrap()),
            ("fast".into(), fast.servers.remove("fixture").unwrap()),
        ]),
    };
    let repository = RepositoryBinding::new(std::env::current_dir().unwrap()).unwrap();
    let permissions = EffectivePermissions::repository_read_only(repository.root().to_owned());
    let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 2);
    // Production app-server binds the saved configuration source, which
    // provides the runtime view and enables the Agent's frozen tool prefix.
    // Static with_mcp_config is a different, non-reloadable host surface and
    // would never enter Custom Chat's fixed dispatch route.
    let saved = config.clone();
    let tools = ToolRegistry::new(repository)
        .with_permissions(permissions)
        .unwrap()
        .with_approvals(broker.session("parallel-mcp", "parallel-session"))
        .with_mcp_config_source(config, None, Arc::new(move || Ok(saved.clone())))
        .unwrap();
    assert!(tools.mcp_runtime_view().is_some());
    let shutdown = tools.shutdown_tool_catalog().unwrap();
    let mut agent = Agent::with_tool_executor(
        BatchModel {
            sampled: false,
            fixed_dispatch,
        },
        tools,
        AgentLimits::new(4, 1024 * 1024).unwrap(),
        SessionIdentity::new("parallel-mcp", "parallel-session").unwrap(),
    );
    let cancel = TurnCancellation::new();
    let signal = cancel.clone();
    let run = tokio::spawn(async move {
        agent
            .run_turn_with_cancellation("run both synthetic lookups", &signal)
            .await
    });
    for wire in [&mut slow_wire, &mut fast_wire] {
        for method in [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
        ] {
            let request = recv(wire).await;
            assert_eq!(
                request.body["method"], method,
                "fixed dispatch: {fixed_dispatch}"
            );
            if method == "tools/call" {
                assert_eq!(request.body["params"]["name"], "lookup");
                assert_eq!(
                    request.body["params"]["arguments"],
                    json!({"query":"synthetic"})
                );
            }
        }
    }
    // The slow server still has not replied, yet the actual Agent batch sent fast.
    cancel.cancel();
    tokio::time::timeout(Duration::from_secs(5), run)
        .await
        .unwrap()
        .unwrap()
        .ok();
    shutdown.await;
    slow_server.abort();
    fast_server.abort();
}
