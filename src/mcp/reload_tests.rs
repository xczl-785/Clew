use super::*;
use crate::approvals::{ApprovalBroker, ApprovalMode};

#[tokio::test]
async fn reload_recovers_only_the_missing_service_and_never_replays_a_call() {
    let listings = Arc::new(AtomicUsize::new(0));
    let calls = Arc::new(AtomicUsize::new(0));
    let (mut config, _, flaky) = fixture({
        let listings = listings.clone();
        let calls = calls.clone();
        move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" if listings.fetch_add(1, Ordering::SeqCst) == 0 => {
                    response("503 Service Unavailable", "", "")
                }
                "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
                "tools/call" => {
                    calls.fetch_add(1, Ordering::SeqCst);
                    response("503 Service Unavailable", "", "")
                }
                method => panic!("unexpected method {method}"),
            })
        }
    })
    .await;
    let (stable, _, healthy) = fixture(|request| {
        if request.method == "DELETE" {
            return Some(response("204 No Content", "", ""));
        }
        Some(match request.body["method"].as_str().unwrap() {
            "initialize" => init_response(request),
            "notifications/initialized" => response("202 Accepted", "", ""),
            "tools/list" => json_response(request, json!({"tools":[definition("lookup")]})),
            method => panic!("unexpected method {method}"),
        })
    })
    .await;
    config
        .servers
        .insert("stable".into(), stable.servers["fixture"].clone());
    let source: McpConfigSource = Arc::new(move || Ok(config.clone()));
    let owner = McpSession::new(McpConfig::default()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
    let version = broker.mode_snapshot().1;
    let cancel = TurnCancellation::new();
    let reload = || owner.reload(&source, &broker, version, &cancel);
    reload().await;
    let stable_ticket = owner.resolve("mcp__stable__lookup").unwrap();
    assert_eq!(
        serde_json::to_value(owner.runtime_status(&source)).unwrap(),
        json!({"state":"partial","serverErrors":{"fixture":"McpUnavailable"}})
    );
    reload().await;
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Ready);
    let first = owner.resolve("mcp__fixture__lookup").unwrap();
    let result = owner
        .call_with_saved_binding(&first, r#"{"query":"once"}"#, &cancel, Some(&source))
        .await;
    assert_mcp_failure(&result, "McpUnavailable", true, true);
    reload().await;
    assert!(owner.resolve("mcp__fixture__lookup").is_some());
    assert!(owner.bound_connection(&first).is_none());
    assert!(owner.bound_connection(&stable_ticket).is_some());
    assert_eq!(listings.load(Ordering::SeqCst), 3);
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    owner.shutdown().await;
    flaky.abort();
    healthy.abort();
}

#[tokio::test]
async fn reload_indexes_large_default_catalogs_and_respects_explicit_exclusion() {
    let listings = Arc::new(AtomicUsize::new(0));
    let names = (0..80).map(|i| format!("tool{i}")).collect::<Vec<_>>();
    let (config, _, server) = fixture({
        let listings = listings.clone();
        let tools = names
            .iter()
            .map(|name| definition(name))
            .collect::<Vec<_>>();
        move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" => {
                    listings.fetch_add(1, Ordering::SeqCst);
                    json_response(request, json!({"tools":tools}))
                }
                method => panic!("unexpected method {method}"),
            })
        }
    })
    .await;
    let mut row = config.servers["fixture"].clone();
    row.enabled_tools.clear();
    row.denied_tools = Some(vec!["tool79".into()]);
    let saved = Arc::new(Mutex::new(McpConfig {
        servers: BTreeMap::from([("a".into(), row.clone()), ("b".into(), row.clone())]),
    }));
    let source: McpConfigSource = Arc::new({
        let saved = saved.clone();
        move || Ok(saved.lock().unwrap().clone())
    });
    let owner = McpSession::new(McpConfig::default()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
    let version = broker.mode_snapshot().1;
    let cancel = TurnCancellation::new();
    let reload = || owner.reload(&source, &broker, version, &cancel);
    reload().await;
    assert_eq!(owner.specifications().len(), 158);
    let old = owner.resolve("mcp__a__tool0").unwrap();
    saved.lock().unwrap().servers.insert("c".into(), row);
    reload().await;
    assert_eq!(owner.specifications().len(), 237);
    assert!(owner.resolve("mcp__c__tool78").is_some());
    assert!(owner.resolve("mcp__c__tool79").is_none());
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Ready);
    reload().await;
    assert_eq!(listings.load(Ordering::SeqCst), 3);
    saved.lock().unwrap().servers.remove("b");
    reload().await;
    assert!(owner.resolve("mcp__c__tool0").is_some());
    assert!(owner.bound_connection(&old).is_some());
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Ready);
    assert_eq!(listings.load(Ordering::SeqCst), 3);
    owner.shutdown().await;
    server.abort();
}

#[tokio::test]
async fn stream_controls_preserve_result_and_relist_the_same_peer_without_replay() {
    let listings = Arc::new(AtomicUsize::new(0));
    let (mut config, mut requests, server) = fixture({
        let listings = listings.clone();
        move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            if request.body.get("result").is_some() {
                assert_eq!(
                    request.body,
                    json!({"jsonrpc":"2.0","id":"heartbeat","result":{}})
                );
                assert!(request.headers.contains("mcp-session-id: fixture-only"));
                return Some(response("202 Accepted", "", ""));
            }
            let changed = json!({"jsonrpc":"2.0","method":"notifications/tools/list_changed"});
            let sse = |body: Value| {
                let result = json!({"jsonrpc":"2.0","id":request.body["id"],"result":body});
                let ping = json!({"jsonrpc":"2.0","method":"ping","id":"heartbeat"});
                response(
                    "200 OK",
                    "Content-Type: text/event-stream\r\n",
                    format!(
                        "id: 0\ndata:\n\ndata: {ping}\n\ndata: {changed}\n\ndata: {result}\n\n"
                    ),
                )
            };
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_response(request),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "tools/list" => match listings.fetch_add(1, Ordering::SeqCst) {
                    0 => sse(json!({"tools":vec![definition("obsolete"); MAX_CATALOG_ENTRIES]})),
                    1 => json_response(request, json!({"tools":[definition("lookup")]})),
                    _ => json_response(request, json!({"tools":[definition("updated")]})),
                },
                "tools/call" => sse(json!({"content":[{"type":"text","text":"received once"}]})),
                other => panic!("unexpected request {other}"),
            })
        }
    })
    .await;
    config
        .servers
        .get_mut("fixture")
        .unwrap()
        .enabled_tools
        .push("updated".into());
    let source: McpConfigSource = Arc::new(move || Ok(config.clone()));
    let owner = McpSession::new(McpConfig::default()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 2);
    let version = broker.mode_snapshot().1;
    let cancel = TurnCancellation::new();
    let reload = || owner.reload(&source, &broker, version, &cancel);
    reload().await;
    let old = owner.resolve("mcp__fixture__lookup").unwrap();
    let result = owner
        .call_with_saved_binding(&old, r#"{"query":"once"}"#, &cancel, Some(&source))
        .await;
    assert!(
        !result.is_error() && result.content().contains("received once"),
        "{result:?}"
    );
    assert!(owner.bound_connection(&old).is_none());
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Pending);
    reload().await;
    assert!(owner.resolve("mcp__fixture__lookup").is_none());
    assert!(owner.resolve("mcp__fixture__updated").is_some());
    assert_eq!(owner.runtime_status(&source), McpRuntimeStatus::Ready);
    owner.shutdown().await;
    for expected in [
        "initialize",
        "notifications/initialized",
        "tools/list",
        "pong",
        "tools/list",
        "tools/call",
        "pong",
        "tools/list",
        "DELETE",
    ] {
        let req = recv(&mut requests).await;
        let actual = if req.method == "DELETE" {
            "DELETE"
        } else {
            req.body["method"].as_str().unwrap_or("pong")
        };
        assert_eq!(actual, expected);
    }
    assert!(requests.try_recv().is_err());
    server.abort();
}

#[test]
fn idle_control_messages_answer_unsupported_requests_without_dirtying_catalog() {
    use transport::{CatalogUpdates, Incoming};
    let catalog = CatalogUpdates::new(false);
    let decode = |bytes: &[u8]| catalog.decode::<Value>(bytes, None);
    let Incoming::Pong(pong) = decode(br#"{"jsonrpc":"2.0","id":41,"method":"ping"}"#).unwrap()
    else {
        panic!()
    };
    assert_eq!(
        serde_json::to_value(pong).unwrap(),
        json!({"jsonrpc":"2.0","id":41,"result":{}})
    );
    let Incoming::Pong(reply) =
        decode(br#"{"jsonrpc":"2.0","id":42,"method":"sampling/createMessage"}"#).unwrap()
    else {
        panic!("unsupported request must receive an error response");
    };
    let reply = serde_json::to_value(reply).unwrap();
    assert_eq!(reply["id"], 42);
    assert_eq!(reply["error"]["code"], -32601);
    decode(br#"{"jsonrpc":"2.0","method":"notifications/resources/list_changed"}"#).unwrap();
    assert!(!catalog.dirty());
    decode(br#"{"jsonrpc":"2.0","method":"notifications/tools/list_changed"}"#).unwrap();
    assert!(catalog.dirty());
}

#[tokio::test]
async fn saved_resource_revocation_stops_the_next_page() {
    let revoked = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (mut config, mut requests, server) = fixture({
        let revoked = revoked.clone();
        move |request| {
            if request.method == "DELETE" {
                return Some(response("204 No Content", "", ""));
            }
            Some(match request.body["method"].as_str().unwrap() {
                "initialize" => init_resources(request, json!({"resources":{}})),
                "notifications/initialized" => response("202 Accepted", "", ""),
                "resources/list" => {
                    revoked.store(true, Ordering::SeqCst);
                    json_response(request, json!({"resources":[],"nextCursor":"another"}))
                }
                other => panic!("unexpected request {other}"),
            })
        }
    })
    .await;
    resources_only(&mut config);
    let owner = McpSession::new(config.clone()).unwrap();
    let source: McpConfigSource = Arc::new(move || {
        let mut current = config.clone();
        if revoked.load(Ordering::SeqCst) {
            current.servers.get_mut("fixture").unwrap().enabled = false;
        }
        Ok(current)
    });
    let cancel = TurnCancellation::new();
    owner.discover(&cancel).await.unwrap();
    let ticket = owner.resolve_resource_list("fixture").unwrap();
    let result = owner
        .execute_resource_with_saved_binding(&ticket, &cancel, Some(&source))
        .await;
    assert_mcp_failure(&result, "McpStaleResource", true, false);
    owner.shutdown().await;
    let mut pages = 0;
    while let Ok(request) = requests.try_recv() {
        if request.body["method"] == "resources/list" {
            pages += 1;
        }
    }
    assert_eq!(pages, 1);
    server.abort();
}
