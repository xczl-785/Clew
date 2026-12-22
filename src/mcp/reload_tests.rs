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
