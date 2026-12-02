use super::*;
use rmcp::model::RequestId;

#[test]
fn validates_only_explicit_anonymous_endpoints() {
    let mut config = McpConfig::default();
    assert!(!config.has_enabled_servers());
    config.servers.insert(
        "fixture".into(),
        McpServerConfig {
            enabled: true,
            transport: McpTransport::StreamableHttp,
            url: String::new(),
            enabled_tools: vec!["lookup".into()],
            allow_resources: false,
        },
    );
    for allowed in [
        "http://127.0.0.1:8080/mcp",
        "http://[::1]:8080/mcp",
        "https://mcp.example.org/mcp",
    ] {
        config.servers.get_mut("fixture").unwrap().url = allowed.into();
        assert!(config.validate().is_ok());
    }
    for denied in [
        "http://localhost:8080/mcp",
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
        assert_eq!(config.validate(), Err(McpError::InvalidConfig), "{denied}");
        assert!(!format!("{config:?}").contains(denied));
    }
    config.servers.get_mut("fixture").unwrap().url = "http://127.0.0.1/mcp".into();
    config
        .servers
        .get_mut("fixture")
        .unwrap()
        .enabled_tools
        .clear();
    assert_eq!(config.validate(), Err(McpError::InvalidConfig));
    let unknown = r#"{"servers":{"fixture":{"transport":"stdio","url":"http://127.0.0.1/mcp"}}}"#;
    assert!(serde_json::from_str::<McpConfig>(unknown).is_err());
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
    let unsupported = json!({"type":"object","patternProperties":{"^test":{"type":"string"}}});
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
                enabled: true,
                transport: McpTransport::StreamableHttp,
                url: format!("http://{address}/mcp"),
                enabled_tools: vec!["lookup".into()],
                allow_resources: false,
            },
        )]),
    };
    (config, receiver, server)
}

fn definition(name: &str) -> Value {
    json!({"name":name, "description":"Fixture lookup",
       "annotations":{"readOnlyHint":true},
       "inputSchema":{"type":"object","properties":{"query":{"type":"string"}},
           "required":["query"],"additionalProperties":false}})
}

async fn recv(receiver: &mut mpsc::UnboundedReceiver<Request>) -> Request {
    tokio::time::timeout(Duration::from_secs(3), receiver.recv())
        .await
        .unwrap()
        .unwrap()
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
async fn rejects_duplicate_catalog_and_never_rediscovers_in_same_session() {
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
        "servers:\n  local:\n    transport: stdio\n    command: {executable}\n    args: [literal argument]\n    cwd: subdirectory\n    env_vars: [CBA_FIXTURE_SYNTHETIC]\n  remote:\n    transport: streamable_http\n    url: http://127.0.0.1:9876/mcp\n",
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
        r#"{"transport":"stdio","command":"node"}"#,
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
    assert!(serde_json::from_str::<McpServerConfig>(mixed).is_err());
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
                    {"name":"not_supported","inputSchema":{"type":"object","format":"unknown"}}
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
    let allowed = PermissionSettings {
        network: NetworkPermission::Allow,
        include_temp: false,
        ..PermissionSettings::default()
    }
    .resolve(&test_workspace, &[])
    .unwrap();
    let blocked = PermissionSettings {
        network: NetworkPermission::Deny,
        include_temp: false,
        ..PermissionSettings::default()
    }
    .resolve(&test_workspace, &[])
    .unwrap();
    let deny =
        McpSession::probe_saved("fixture", &target, &blocked, &TurnCancellation::new()).await;
    assert_eq!(deny.status, McpProbeStatus::PolicyDenied);
    assert_eq!(deny.cleanup, McpProbeCleanup::NotStarted);
    assert!(requests.try_recv().is_err());
    let result =
        McpSession::probe_saved("fixture", &target, &allowed, &TurnCancellation::new()).await;
    assert_eq!(result.status, McpProbeStatus::Available);
    assert_eq!(result.cleanup, McpProbeCleanup::TransportClosed);
    assert_eq!(
        result.tools,
        [
            McpProbeTool {
                name: "lookup".into(),
                schema_supported: true
            },
            McpProbeTool {
                name: "not_supported".into(),
                schema_supported: false
            },
        ]
    );
    for method in ["initialize", "notifications/initialized", "tools/list"] {
        assert_eq!(recv(&mut requests).await.body["method"], method);
    }
    assert_eq!(recv(&mut requests).await.method, "DELETE");
    assert!(requests.try_recv().is_err());
    assert!(!target.enabled);
    assert!(target.enabled_tools.is_empty());
    server.abort();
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
    assert_eq!(config.validate(), Err(McpError::InvalidConfig));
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
    let failed = McpSession::probe_saved("fixture", &target, &allowed, &cancelled).await;
    assert_eq!(failed.status, McpProbeStatus::Cancelled);
    assert!(
        serde_json::to_value(&failed)
            .unwrap()
            .get("resources")
            .is_none()
    );
    assert!(requests.try_recv().is_err());
    let report =
        McpSession::probe_saved("fixture", &target, &allowed, &TurnCancellation::new()).await;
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
                    {"uri": IMAGE, "name": "Binary", "mimeType": "image/jpeg"}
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
            json!([{"uri":"test://bound","text":"smuggled","blob":null}]),
            "McpUnsupportedOutput",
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
            {"type":"image","mimeType":"image/jpeg","data":"mcp-synthetic-not-jpeg"},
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
    const JPEG: &str = "test://known-unreadable-jpeg";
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
                    {"uri":JPEG, "name":"Known JPEG", "mimeType":"image/jpeg"},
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
