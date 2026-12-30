//! W4a integration with the real Agent, approval broker and HTTP transport.
//! Only this test module maps a synthetic saved HTTPS identity onto a loopback
//! wire. The credential resolver is in memory, never the system/user vault.
use super::ToolRegistry;
use crate::approvals::{ApprovalBroker, ApprovalMode, ApprovalRequest, Decision};
use crate::mcp::{
    McpConfig, McpError, McpSession,
    oauth::{OAuthAccess, OAuthAuthContext, OAuthBinding, OAuthError},
};
use crate::{
    Agent, AgentLimits, HistoryEntry, Model, ModelError, ModelRequest, ModelResponse,
    ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent, TurnCancellation,
    permissions::EffectivePermissions,
};
use futures::future::BoxFuture;
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    task::JoinHandle,
    time::timeout,
};
use url::Url;

const RESOURCE: &str = "https://mcp.example.test/mcp";
const ISSUER: &str = "https://auth.example.test";
const ALIAS: &str = "mcp__oauth_fixture__lookup";
const SESSION: &str = "fixture-private-rpc-session";
const TOKEN: &str = "cba-synthetic-bearer-never-a-real-credential";
const REMOTE_DETAIL: &str = "fixture-private-provider-diagnostics";
const RECEIPT: &str = "OAUTH_MCP_FIXTURE_RESULT_USED_IN_SECOND_SAMPLE";
const IDENTITY: &str = "oauth-local-test";
const VERSION: &str = "2025-11-25";
const WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy)]
enum OnCall {
    Ok,
    ToolError,
    Unauthorized,
    ScopedForbidden,
    Disconnect,
}

#[derive(Clone, Debug)]
struct Seen {
    method: String,
    arguments: Value,
    bearer_matched: bool,
}

struct Peer {
    url: Url,
    accepted: Arc<AtomicUsize>,
    seen: Arc<Mutex<Vec<Seen>>>,
    runner: JoinHandle<()>,
}

impl Peer {
    async fn listen(behavior: OnCall) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = Url::parse(&format!("http://{}/mcp", listener.local_addr().unwrap())).unwrap();
        let accepted = Arc::new(AtomicUsize::new(0));
        let seen = Arc::new(Mutex::new(Vec::new()));
        let runner = {
            let accepted = accepted.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                while let Ok((stream, origin)) = listener.accept().await {
                    assert!(origin.ip().is_loopback());
                    accepted.fetch_add(1, Ordering::SeqCst);
                    // A malformed or stuck request must fail the fixture, not hide
                    // an unintended second connection behind an unending read.
                    timeout(WAIT, serve(stream, behavior, &seen)).await.unwrap();
                }
            })
        };
        Self {
            url,
            accepted,
            seen,
            runner,
        }
    }

    fn seen(&self) -> Vec<Seen> {
        assert!(
            !self.runner.is_finished(),
            "the loopback fixture stopped unexpectedly"
        );
        self.seen.lock().unwrap().clone()
    }

    fn calls(&self) -> Vec<Seen> {
        self.seen()
            .into_iter()
            .filter(|request| request.method == "tools/call")
            .collect()
    }

    fn accepted(&self) -> usize {
        assert!(
            !self.runner.is_finished(),
            "the loopback fixture stopped unexpectedly"
        );
        self.accepted.load(Ordering::SeqCst)
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        self.runner.abort();
    }
}

async fn serve(stream: TcpStream, behavior: OnCall, seen: &Mutex<Vec<Seen>>) {
    let (read, mut write) = stream.into_split();
    let mut read = BufReader::new(read);
    let mut line = String::new();
    if read.read_line(&mut line).await.unwrap() == 0 {
        return;
    }
    let parts = line.split_whitespace().collect::<Vec<_>>();
    assert_eq!(parts.len(), 3);
    assert_eq!(
        parts[1], "/mcp",
        "an OAuth operation left the bound resource path"
    );
    let http = parts[0].to_owned();
    let mut headers = BTreeMap::new();
    loop {
        line.clear();
        assert_ne!(read.read_line(&mut line).await.unwrap(), 0);
        if line == "\r\n" {
            break;
        }
        let (key, value) = line.split_once(':').unwrap();
        headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
    }
    assert!(!headers.contains_key("proxy-authorization"));
    let mut bytes = vec![
        0;
        headers
            .get("content-length")
            .map_or(0, |value| value.parse::<usize>().unwrap().min(64 * 1024))
    ];
    read.read_exact(&mut bytes).await.unwrap();
    let request = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice::<Value>(&bytes).unwrap()
    };
    let method = match http.as_str() {
        "POST" => request["method"].as_str().unwrap(),
        "DELETE" => "DELETE",
        _ => panic!("unexpected non-MCP method"),
    };
    let bearer_matched = headers
        .get("authorization")
        .is_some_and(|value| value == &format!("Bearer {TOKEN}"));
    seen.lock().unwrap().push(Seen {
        method: method.into(),
        arguments: request["params"]["arguments"].clone(),
        bearer_matched,
    });
    assert!(
        bearer_matched,
        "fixture peer did not receive the exact bound bearer"
    );
    assert!(!request.to_string().contains(TOKEN));
    if method == "initialize" {
        assert!(!headers.contains_key("mcp-session-id"));
    } else {
        assert_eq!(
            headers.get("mcp-session-id").map(String::as_str),
            Some(SESSION)
        );
        assert_eq!(
            headers.get("mcp-protocol-version").map(String::as_str),
            Some(VERSION)
        );
    }

    let mut headers = String::new();
    let rpc = |result| json!({"jsonrpc":"2.0","id":request["id"],"result":result}).to_string();
    let (status, body) = match method {
        "initialize" => {
            assert_eq!(request["params"]["protocolVersion"], VERSION);
            headers.push_str(&format!("Mcp-Session-Id: {SESSION}\r\n"));
            (
                "200 OK",
                rpc(json!({
                    "protocolVersion":VERSION,
                    "capabilities":{"tools":{}},
                    "serverInfo":{"name":"OAuth synthetic MCP peer","version":"1"}
                })),
            )
        }
        "notifications/initialized" | "notifications/cancelled" => ("202 Accepted", String::new()),
        "tools/list" => (
            "200 OK",
            rpc(json!({
                "tools":[{
                    "name":"lookup","description":"Lookup in the synthetic fixture",
                    "annotations":{"openWorldHint":true},
                    "inputSchema":{"type":"object","properties":{"query":{"type":"string"}},
                                   "required":["query"],"additionalProperties":false}
                }]
            })),
        ),
        "tools/call" => {
            assert_eq!(request["params"]["name"], "lookup");
            match behavior {
                OnCall::Ok => (
                    "200 OK",
                    rpc(json!({"content":[{"type":"text","text":RECEIPT}]})),
                ),
                OnCall::ToolError => (
                    "200 OK",
                    rpc(json!({"isError":true,"content":[{"type":"text","text":"denied"}]})),
                ),
                OnCall::Unauthorized => {
                    headers.push_str("WWW-Authenticate: Bearer error=\"invalid_token\"\r\n");
                    ("401 Unauthorized", REMOTE_DETAIL.into())
                }
                OnCall::ScopedForbidden => {
                    headers.push_str("WWW-Authenticate: Bearer error=\"insufficient_scope\", scope=\"other:read\"\r\n");
                    ("403 Forbidden", REMOTE_DETAIL.into())
                }
                OnCall::Disconnect => return,
            }
        }
        "DELETE" => ("204 No Content", String::new()),
        _ => panic!("unexpected MCP RPC in isolated fixture"),
    };
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n{headers}\r\n{body}",
        body.len(),
    );
    let _ = write.write_all(response.as_bytes()).await;
}

struct Vault {
    binding: OAuthBinding,
    // A result returned by access() may have been obtained before a concurrent
    // replacement. current() is the authoritative fence immediately before send.
    access_epoch: u64,
    epoch: AtomicU64,
    requested: AtomicUsize,
}

impl OAuthAuthContext for Vault {
    fn access<'a>(
        &'a self,
        binding: &'a OAuthBinding,
        cancellation: &'a TurnCancellation,
    ) -> BoxFuture<'a, Result<Option<OAuthAccess>, OAuthError>> {
        Box::pin(async move {
            self.requested.fetch_add(1, Ordering::SeqCst);
            if cancellation.is_cancelled() {
                return Err(OAuthError::Cancelled);
            }
            let epoch = self.access_epoch;
            if epoch == 0 || binding != &self.binding {
                return Ok(None);
            }
            OAuthAccess::new(TOKEN, epoch).map(Some)
        })
    }

    fn current<'a>(
        &'a self,
        binding: &'a OAuthBinding,
        grant_epoch: u64,
    ) -> BoxFuture<'a, Result<bool, OAuthError>> {
        Box::pin(async move {
            Ok(grant_epoch > 0
                && binding == &self.binding
                && self.epoch.load(Ordering::SeqCst) == grant_epoch)
        })
    }
}

fn config(resource: &str) -> McpConfig {
    serde_json::from_value(json!({"servers":{"oauth_fixture":{
        "enabled":true,
        "transport":"streamable_http",
        "url":resource,
        "oauth":{"issuer":ISSUER,"client_id":"cba-synthetic-public-client"},
        "enabled_tools":["lookup"]
    }}}))
    .unwrap()
}

fn vault(config: &McpConfig, epoch: u64) -> Arc<Vault> {
    Arc::new(Vault {
        binding: OAuthBinding::for_server("oauth_fixture", &config.servers["oauth_fixture"])
            .unwrap()
            .unwrap(),
        access_epoch: epoch,
        epoch: AtomicU64::new(epoch),
        requested: AtomicUsize::new(0),
    })
}

fn permissions(network: bool) -> (RepositoryBinding, EffectivePermissions) {
    let repo = RepositoryBinding::new(env!("CARGO_MANIFEST_DIR")).unwrap();
    let permissions = EffectivePermissions::repository_read_only(repo.root().to_owned())
        .with_action_grants(&[], network)
        .unwrap();
    (repo, permissions)
}

fn session(
    config: McpConfig,
    permissions: EffectivePermissions,
    vault: Arc<Vault>,
    peer: &Peer,
) -> McpSession {
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    McpSession::with_auth_http_fixture(config, permissions, vault, peer.url.clone(), client)
        .unwrap()
}

#[derive(Default)]
struct ModelFixture {
    consumed: Vec<(bool, Value)>,
}

impl Model for ModelFixture {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        match request.history().iter().rev().find(|entry| {
            matches!(
                entry,
                HistoryEntry::FunctionCallOutput(_) | HistoryEntry::UserMessage(_)
            )
        }) {
            Some(HistoryEntry::FunctionCallOutput(output)) => {
                assert!(!output.content().contains(TOKEN));
                assert!(!output.content().contains(SESSION));
                assert!(!output.content().contains(REMOTE_DETAIL));
                self.consumed.push((
                    output.is_error(),
                    serde_json::from_str(output.content()).unwrap_or(Value::Null),
                ));
                Ok(ModelResponse::final_text("Synthetic run finished"))
            }
            Some(HistoryEntry::UserMessage(prompt)) => {
                assert_eq!(
                    request
                        .tools()
                        .iter()
                        .filter(|spec| spec.name() == ALIAS)
                        .count(),
                    1
                );
                Ok(ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new(format!("fixture-{prompt}")),
                    ALIAS,
                    json!({"query":prompt}).to_string(),
                )))
            }
            _ => panic!("expected scripted user or tool observation"),
        }
    }
}

async fn pending(broker: &ApprovalBroker) -> ApprovalRequest {
    timeout(WAIT, async {
        loop {
            if let Some(request) = broker.pending().into_iter().next() {
                return request;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("real Clew Ask did not become visible")
}

fn live_agent(
    peer: &Peer,
) -> (
    Agent<ModelFixture, ToolRegistry>,
    ApprovalBroker,
    Arc<Vault>,
) {
    let config = config(RESOURCE);
    let vault = vault(&config, 1);
    let (repo, permissions) = permissions(false);
    let owner = session(config, permissions.clone(), vault.clone(), peer);
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let mut tools = ToolRegistry::new(repo)
        .with_permissions(permissions)
        .unwrap()
        .with_approvals(broker.session(IDENTITY, IDENTITY));
    // Only the transport location and credential storage are synthetic;
    // actual catalog publication, admission, scheduling and history are unchanged.
    tools.mcp = Some(owner);
    let agent = Agent::with_tool_executor(
        ModelFixture::default(),
        tools,
        AgentLimits::new(4, 128 * 1024).unwrap(),
        SessionIdentity::new(IDENTITY, IDENTITY).unwrap(),
    );
    (agent, broker, vault)
}

async fn decide(
    agent: &mut Agent<ModelFixture, ToolRegistry>,
    broker: &ApprovalBroker,
    peer: &Peer,
    prompt: &str,
    decision: Decision,
    before_decision: impl FnOnce(),
) {
    let runtime = agent.tool_execution_runtime();
    let prior = peer.calls().len();
    let run = agent.run_turn(prompt);
    tokio::pin!(run);
    let approval = tokio::select! {
        _ = &mut run => panic!("turn bypassed its real approval"),
        approval = pending(broker) => approval,
    };
    assert_eq!(approval.mode, ApprovalMode::Ask);
    assert!(!approval.forced_ask);
    assert_eq!(approval.identity.thread_id, IDENTITY);
    assert_eq!(approval.identity.session_id, IDENTITY);
    assert_eq!(approval.action.tool_name(), ALIAS);
    assert_eq!(approval.action.arguments(), &json!({"query":prompt}));
    let scope = approval.action.permission_scope().unwrap();
    assert!(scope.network && !scope.unrestricted && scope.readwrite.is_empty());
    assert_eq!(
        runtime.snapshot().running,
        0,
        "approval wait occupied a worker"
    );
    assert_eq!(
        peer.calls().len(),
        prior,
        "OAuth bearer is not tool approval"
    );
    before_decision();
    broker.respond(approval.request_id, decision).unwrap();
    timeout(WAIT, run).await.unwrap().unwrap();
    assert!(
        broker
            .respond(approval.request_id, Decision::Approved)
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oauth_mcp_no_grant_or_wrong_binding_never_connect_under_either_shell_policy() {
    for (epoch, network, resource) in [
        (0, true, RESOURCE),
        (1, true, "https://mcp.example.test/different-mcp"),
        (0, false, RESOURCE),
        (1, false, "https://mcp.example.test/different-mcp"),
    ] {
        let peer = Peer::listen(OnCall::Ok).await;
        let authorized = config(RESOURCE);
        let auth = vault(&authorized, epoch);
        let (_, permissions) = permissions(network);
        let owner = session(config(resource), permissions, auth.clone(), &peer);
        let opened = owner.discover(&TurnCancellation::new()).await;
        assert_eq!(opened.unwrap_err().code(), McpError::AuthRequired.code());
        assert_eq!(auth.requested.load(Ordering::SeqCst), 1);
        assert!(owner.specifications().is_empty());
        owner.shutdown().await;
        assert_eq!(peer.accepted(), 0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn plugin_management_trial_only_records_successful_approved_business_calls() {
    for (behavior, expected) in [(OnCall::Ok, true), (OnCall::ToolError, false)] {
        let peer = Peer::listen(behavior).await;
        let mut config = config(RESOURCE);
        let row = config.servers.get_mut("oauth_fixture").unwrap();
        row.owner = crate::mcp::McpOwner::ExternalPlugin("fixture".into());
        row.transport = crate::mcp::McpTransport::OAuthHttp(Default::default());
        let (repo, permissions) = permissions(false);
        let owner = session(
            config.clone(),
            permissions.clone(),
            vault(&config, 1),
            &peer,
        );
        owner.remember_initial_config(config);
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let dir = tempfile::tempdir().unwrap();
        let root = crate::local_data_root::LocalDataRoot::new(dir.path());
        let digest = "a".repeat(64);
        let trials = crate::plugins::external_trials(&root, "fixture", &digest);
        std::fs::create_dir_all(&trials).unwrap();
        let marker = trials.join("ok-oauth_fixture");
        let mut tools = ToolRegistry::new(repo)
            .with_permissions(permissions)
            .unwrap()
            .with_approvals(broker.session(IDENTITY, IDENTITY))
            .with_plugin_trials(Arc::new(move |server, row| {
                let crate::mcp::McpOwner::ExternalPlugin(id) = &row.owner else {
                    panic!()
                };
                let (root, digest, id, server) =
                    (root.clone(), digest.clone(), id.clone(), server.to_owned());
                Some(Box::new(move || {
                    crate::plugins::record_external_success(&root, &id, &digest, &server).unwrap()
                }))
            }));
        tools.mcp = Some(owner);
        let mut agent = Agent::with_tool_executor(
            ModelFixture::default(),
            tools,
            AgentLimits::new(4, 128 * 1024).unwrap(),
            SessionIdentity::new(IDENTITY, IDENTITY).unwrap(),
        );
        decide(&mut agent, &broker, &peer, "deny", Decision::Denied, || {}).await;
        assert!(!marker.exists());
        decide(
            &mut agent,
            &broker,
            &peer,
            "allow",
            Decision::Approved,
            || {},
        )
        .await;
        assert_eq!(peer.calls().len(), 1);
        assert_eq!(marker.exists(), expected);
        agent.shutdown_tool_catalog().unwrap().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oauth_mcp_real_ask_and_bound_single_call_work_with_shell_network_denied() {
    let peer = Peer::listen(OnCall::Ok).await;
    let (mut agent, broker, _) = live_agent(&peer);
    decide(&mut agent, &broker, &peer, "deny", Decision::Denied, || {}).await;
    assert!(peer.calls().is_empty());
    decide(
        &mut agent,
        &broker,
        &peer,
        "allow",
        Decision::Approved,
        || {},
    )
    .await;
    agent.shutdown_tool_catalog().unwrap().await;
    let seen = peer.seen();
    assert!(seen.iter().all(|request| request.bearer_matched));
    let methods: Vec<_> = seen.iter().map(|request| request.method.as_str()).collect();
    assert_eq!(
        methods,
        [
            "initialize",
            "notifications/initialized",
            "tools/list",
            "tools/call",
            "DELETE"
        ]
    );
    assert_eq!(peer.calls()[0].arguments, json!({"query":"allow"}));
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.consumed.len(), 2);
    assert!(model.consumed[0].0);
    assert!(!model.consumed[0].1.to_string().contains(RECEIPT));
    assert!(!model.consumed[1].0);
    assert!(model.consumed[1].1.to_string().contains(RECEIPT));
    assert!(history.entries().iter().any(|entry|
        matches!(entry, HistoryEntry::FunctionCallOutput(out) if out.content().contains(RECEIPT))));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oauth_mcp_401_403_and_disconnect_report_failure_without_replaying() {
    for (behavior, expected) in [
        (OnCall::Unauthorized, Some(McpError::AuthRequired)),
        (OnCall::ScopedForbidden, Some(McpError::InsufficientScope)),
        (OnCall::Disconnect, None),
    ] {
        let peer = Peer::listen(behavior).await;
        let (mut agent, broker, _) = live_agent(&peer);
        decide(
            &mut agent,
            &broker,
            &peer,
            "fault",
            Decision::Approved,
            || {},
        )
        .await;
        agent.shutdown_tool_catalog().unwrap().await;
        let calls = peer.calls();
        assert_eq!(
            calls.len(),
            1,
            "a sent call was replayed after an uncertain outcome"
        );
        assert_eq!(calls[0].arguments, json!({"query":"fault"}));
        let (model, _, _) = agent.into_parts();
        let [(is_error, contents)] = model.consumed.as_slice() else {
            panic!("expected exactly one real ToolOutput");
        };
        assert!(is_error);
        assert_eq!(contents["started"], true);
        assert_eq!(contents["result_unconfirmed"], true);
        if let Some(code) = expected {
            assert_eq!(contents["error"]["code"], code.code());
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn oauth_mcp_replaced_or_logged_out_epoch_after_ask_never_sends_old_call() {
    for replacement in [0, 2] {
        let peer = Peer::listen(OnCall::Ok).await;
        let (mut agent, broker, vault) = live_agent(&peer);
        decide(
            &mut agent,
            &broker,
            &peer,
            "stale",
            Decision::Approved,
            || {
                // The previously read bearer/epoch is still available from
                // access(); only a real current() fence can stop this request.
                vault.epoch.store(replacement, Ordering::SeqCst);
            },
        )
        .await;
        agent.shutdown_tool_catalog().unwrap().await;
        let methods: Vec<_> = peer
            .seen()
            .into_iter()
            .map(|request| request.method)
            .collect();
        assert_eq!(
            methods,
            ["initialize", "notifications/initialized", "tools/list"]
        );
        assert!(peer.calls().is_empty());
        let (model, _, _) = agent.into_parts();
        assert_eq!(model.consumed.len(), 1);
        assert!(model.consumed[0].0);
    }
}
