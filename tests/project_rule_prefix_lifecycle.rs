// The real Agent, production Responses HTTP encoder, and JSONL store share
// one isolated repository. The loopback peer provides only synthetic replies.
use clew::{
    Agent, AgentLimits, ConfiguredModelConfig, HistoryEntry, JsonlThreadStore, ModelAuth,
    ModelProtocol, ModelRequestTiming, ModelRetryPolicy, ObservationDeliveryError, ProductionModel,
    ProductionModelConfig, RepositoryBinding, RunObservation, RunObserver, SessionIdentity,
    ToolRegistry, TraceEvent,
};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::TcpListener,
    task::JoinHandle,
};

const THREAD: &str = "fixture-rules-thread";
const RULE_A: &str = "RULE_BODY_A_9A6F: Use the first fixture formatter.";
const RULE_B: &str = "RULE_BODY_B_496D: Use the second fixture formatter.";
const RULE_SECRET: &str = "RULE_BODY_BLOCKED_3E90: Does not grant read permission.";

#[derive(Clone, Default)]
struct Notices(Arc<Mutex<Vec<String>>>);
impl RunObserver for Notices {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        if let RunObservation::SessionNotice { message } = event {
            self.0.lock().unwrap().push(message.clone());
        }
        Ok(())
    }
}
impl Notices {
    fn reported(&self, expected: &str) -> bool {
        self.0.lock().unwrap().iter().any(|message| {
            message.contains("Project instructions unavailable") && message.contains(expected)
        })
    }
}

struct RepositoryFixture {
    root: tempfile::TempDir,
    repository: RepositoryBinding,
}

impl RepositoryFixture {
    fn new() -> Self {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        // A local marker exercises the default rule discovery without
        // looking up the caller's real parent directories.
        fs::create_dir(repo.join(".git")).unwrap();
        let repository = RepositoryBinding::new(repo).unwrap();
        Self { root, repository }
    }

    fn rules(&self) -> PathBuf {
        self.repository.root().join("AGENTS.md")
    }

    fn thread(&self) -> PathBuf {
        self.root.path().join("thread.jsonl")
    }

    fn assert_unpersisted(&self) {
        let log = fs::read_to_string(self.thread()).unwrap();
        for marker in [RULE_A, RULE_B, RULE_SECRET] {
            assert!(
                !log.contains(marker),
                "the real thread log must not retain a rule body, even after a cold reopen or replacement"
            );
        }
        assert!(
            !log.contains("RULE_BODY_"),
            "rule marker must not appear in another serialized representation"
        );
    }

    fn accepted_rule_identities(&self) -> Vec<Value> {
        fs::read_to_string(self.thread())
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .filter_map(|record| {
                if record["event"] != "world_state"
                    || record["update"]["project_rules_changed"] != true
                {
                    return None;
                }
                let rule = record["update"]["snapshot"]["project_rules"].clone();
                assert_eq!(
                    rule.as_object().unwrap().len(),
                    3,
                    "identity, revision and projection scope only"
                );
                Some(rule)
            })
            .collect()
    }

    fn registry(&self) -> ToolRegistry {
        ToolRegistry::new(self.repository.clone())
    }

    fn agent(&self, model: &Loopback, session: &str) -> Agent<ProductionModel, ToolRegistry> {
        self.agent_with(model, session, self.registry())
    }

    fn agent_with(
        &self,
        model: &Loopback,
        session: &str,
        registry: ToolRegistry,
    ) -> Agent<ProductionModel, ToolRegistry> {
        let path = self.thread();
        let store = if path.exists() {
            JsonlThreadStore::open(path)
        } else {
            JsonlThreadStore::create(&path, THREAD, &self.repository)
        }
        .unwrap();
        Agent::with_tool_executor(
            model.production(),
            registry.with_project_instructions().unwrap(),
            AgentLimits::new(4, 1024 * 1024).unwrap(),
            SessionIdentity::new(THREAD, session).unwrap(),
        )
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_millis(10), Duration::from_secs(8)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap()
        .with_thread_store(store)
        .unwrap()
    }
}

enum FirstReply {
    Normal,
    RetryAfterRuleEdit(PathBuf),
    TryDeniedRead,
}

struct Loopback {
    url: String,
    received: Arc<Mutex<Vec<Value>>>,
    server: JoinHandle<()>,
}

impl Loopback {
    async fn start(first_reply: FirstReply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v1/", listener.local_addr().unwrap());
        let received = Arc::new(Mutex::new(Vec::<Value>::new()));
        let requests = Arc::clone(&received);
        let server = tokio::spawn(async move {
            loop {
                let (socket, _) = listener.accept().await.unwrap();
                let mut stream = BufReader::new(socket);
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                assert!(line.starts_with("POST /v1/responses "));
                let mut length = None;
                loop {
                    line.clear();
                    assert!(stream.read_line(&mut line).await.unwrap() > 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some((name, value)) = line.split_once(':') {
                        if name.eq_ignore_ascii_case("content-length") {
                            length = Some(value.trim().parse::<usize>().unwrap());
                        }
                    }
                }
                let length = length.expect("production request sends a JSON body");
                assert!(length <= 1024 * 1024);
                let mut body = vec![0; length];
                stream.read_exact(&mut body).await.unwrap();
                let request = {
                    let mut requests = requests.lock().unwrap();
                    requests.push(serde_json::from_slice(&body).unwrap());
                    requests.len()
                };
                let (status, kind, response) = match (&first_reply, request) {
                    (FirstReply::RetryAfterRuleEdit(rules), 1) => {
                        // The first request was already received. Return a
                        // real recoverable HTTP status only after the edit.
                        fs::write(rules, RULE_B).unwrap();
                        (
                            "503 Service Unavailable",
                            "application/json",
                            r#"{"error":{"message":"synthetic retry"}}"#.to_owned(),
                        )
                    }
                    _ => {
                        let output = if matches!(
                            (&first_reply, request),
                            (FirstReply::TryDeniedRead, 1)
                        ) {
                            json!({
                                "id":"fixture-denied-item",
                                "type":"function_call",
                                "call_id":"fixture-denied-call",
                                "name":"read_file",
                                "arguments":r#"{"path":"blocked.txt","start_line":1,"end_line":1}"#
                            })
                        } else {
                            json!({
                                "id": format!("fixture-item-{request}"),
                                "type":"message",
                                "role":"assistant",
                                "content":[{"type":"output_text","text":"Synthetic reply.","annotations":[]}]
                            })
                        };
                        let reply = json!({
                            "type":"response.completed",
                            "response":{
                                "id": format!("fixture-response-{request}"),
                                "status":"completed",
                                "output":[output]
                            }
                        });
                        ("200 OK", "text/event-stream", format!("data: {reply}\n\n"))
                    }
                };
                stream
                    .get_mut()
                    .write_all(
                        format!(
                            "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                            response.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
            }
        });
        Self {
            url,
            received,
            server,
        }
    }

    fn production(&self) -> ProductionModel {
        let config = ConfiguredModelConfig::new(
            "rules-fixture",
            self.url.as_str(),
            ModelAuth::None,
            Duration::from_secs(2),
            Duration::from_secs(5),
            400,
            json!({}),
        )
        .unwrap()
        .with_protocol(ModelProtocol::Responses);
        ProductionModel::new_fixed_target(ProductionModelConfig::Custom(config))
    }

    fn requests(&self) -> Vec<Value> {
        self.received.lock().unwrap().clone()
    }
}
impl Drop for Loopback {
    fn drop(&mut self) {
        self.server.abort();
    }
}

fn input(request: &Value) -> &[Value] {
    request["input"].as_array().expect("real Responses input")
}

fn marker_count(items: &[Value], marker: &str) -> usize {
    items
        .iter()
        .filter(|item| item.to_string().contains(marker))
        .count()
}

fn assert_rule_user_item(items: &[Value], marker: &str) {
    let rules: Vec<_> = items
        .iter()
        .filter(|item| item.to_string().contains(marker))
        .collect();
    assert_eq!(rules.len(), 1, "one matching rule item");
    assert_eq!(rules[0]["role"], "user", "rules have no host authority");
}

fn assert_extends(previous: &Value, later: &Value) -> usize {
    let previous_items = input(previous);
    let next_items = input(later);
    assert!(next_items.len() > previous_items.len());
    let common = previous_items
        .iter()
        .zip(next_items)
        .take_while(|(a, b)| a == b)
        .count();
    assert_eq!(common, previous_items.len(), "an admitted prefix changed");
    for fixed in ["model", "instructions", "tools", "prompt_cache_key"] {
        assert_eq!(previous.get(fixed), later.get(fixed), "{fixed} changed");
    }
    common
}

#[tokio::test]
async fn same_step_retry_freezes_a_but_new_turn_appends_b_then_no_op() {
    let fixture = RepositoryFixture::new();
    fs::write(fixture.rules(), RULE_A).unwrap();
    let peer = Loopback::start(FirstReply::RetryAfterRuleEdit(fixture.rules())).await;
    let mut agent = fixture.agent(&peer, "live");

    agent.run_turn("Initial synthetic task.").await.unwrap();
    assert!(
        agent
            .trace_records()
            .iter()
            .any(|event| matches!(event.event(), TraceEvent::ModelRetryStarted { .. }))
    );
    fixture.assert_unpersisted();
    agent.run_turn("Task after fixture edit.").await.unwrap();
    agent.run_turn("Another unchanged task.").await.unwrap();
    fixture.assert_unpersisted();

    let requests = peer.requests();
    assert_eq!(requests.len(), 4);
    assert!(requests.iter().all(|request| {
        !request["instructions"].to_string().contains("RULE_BODY_")
            && !request["tools"].to_string().contains("RULE_BODY_")
    }));
    assert_eq!(
        requests[0].to_string(),
        requests[1].to_string(),
        "same Step kept its actual ordered JSON request"
    );
    assert_eq!(marker_count(input(&requests[1]), RULE_B), 0);
    assert_rule_user_item(input(&requests[1]), RULE_A);
    let first_tail = assert_extends(&requests[1], &requests[2]);
    assert_rule_user_item(&input(&requests[2])[first_tail..], RULE_B);
    let second_tail = assert_extends(&requests[2], &requests[3]);
    assert_eq!(marker_count(&input(&requests[3])[second_tail..], RULE_B), 0);
    assert_rule_user_item(input(&requests[3]), RULE_B);
    assert_eq!(fixture.accepted_rule_identities().len(), 2);
}

#[tokio::test]
async fn desktop_editor_save_reaches_next_turn_in_same_live_thread() {
    use clew::{
        local_data_root::LocalDataRoot,
        project_instructions::{GlobalInstructionSource, editor},
    };

    let fixture = RepositoryFixture::new();
    let home = LocalDataRoot::new(fixture.root.path().join(".clew"));
    let initial = editor::read(&home).unwrap();
    let saved = editor::save(&home, &initial.version, RULE_A).unwrap();
    let peer = Loopback::start(FirstReply::Normal).await;
    let registry = fixture
        .registry()
        .with_global_instruction_source(GlobalInstructionSource::Directory(home.path().to_owned()))
        .unwrap();
    let mut agent = fixture.agent_with(&peer, "live", registry);
    agent.run_turn("First synthetic task.").await.unwrap();
    editor::save(&home, &saved.version, RULE_B).unwrap();
    agent.run_turn("After saving.").await.unwrap();
    agent.run_turn("Without another edit.").await.unwrap();

    let requests = peer.requests();
    assert_eq!(requests.len(), 3);
    assert_rule_user_item(input(&requests[0]), RULE_A);
    let first_tail = assert_extends(&requests[0], &requests[1]);
    assert_rule_user_item(&input(&requests[1])[first_tail..], RULE_B);
    let second_tail = assert_extends(&requests[1], &requests[2]);
    assert_eq!(marker_count(&input(&requests[2])[second_tail..], RULE_B), 0);
    fixture.assert_unpersisted();
}

#[tokio::test]
async fn cold_reopen_recovers_single_a_but_never_resends_an_unrecoverable_b() {
    let fixture = RepositoryFixture::new();
    fs::write(fixture.rules(), RULE_A).unwrap();
    let peer = Loopback::start(FirstReply::Normal).await;

    let mut first = fixture.agent(&peer, "before-close");
    first.run_turn("First preserved question.").await.unwrap();
    drop(first);
    fixture.assert_unpersisted();

    let mut second = fixture.agent(&peer, "after-close");
    second
        .run_turn("Reopen with identical rules.")
        .await
        .unwrap();
    fs::write(fixture.rules(), RULE_B).unwrap();
    second
        .run_turn("Continue with the second revision.")
        .await
        .unwrap();
    drop(second);
    fixture.assert_unpersisted();

    fs::write(fixture.rules(), RULE_A).unwrap();
    let mut third = fixture.agent(&peer, "after-missing-b");
    third
        .run_turn("Reopen after dropping the second revision.")
        .await
        .unwrap();
    fixture.assert_unpersisted();

    let requests = peer.requests();
    assert_eq!(requests.len(), 4);
    assert_extends(&requests[0], &requests[1]);
    assert_rule_user_item(input(&requests[1]), RULE_A);
    assert_rule_user_item(input(&requests[2]), RULE_B);
    let rebuilt = input(&requests[3]);
    assert_rule_user_item(rebuilt, RULE_A);
    assert_eq!(
        marker_count(rebuilt, RULE_B),
        0,
        "B cannot be reconstructed"
    );
    assert_eq!(marker_count(rebuilt, "First preserved question."), 1);
    assert_eq!(
        marker_count(rebuilt, "Continue with the second revision."),
        1,
        "rebuilding the request baseline must not erase ordinary history"
    );
    let durable = fixture.accepted_rule_identities();
    assert_eq!(durable.len(), 3, "unchanged cold A is not a new rule delta");
    assert_eq!(durable[0]["epoch"], durable[1]["epoch"]);
    assert!(durable[2]["epoch"].as_u64().unwrap() > durable[1]["epoch"].as_u64().unwrap());
    assert_eq!(durable[0]["revision"], durable[2]["revision"]);
    assert_ne!(durable[0]["revision"], durable[1]["revision"]);
}

#[tokio::test]
async fn blank_override_and_deleted_source_withdraw_without_resending_old_bodies() {
    let fixture = RepositoryFixture::new();
    fs::write(fixture.rules(), RULE_A).unwrap();
    let peer = Loopback::start(FirstReply::Normal).await;
    let mut agent = fixture.agent(&peer, "withdraw");
    agent.run_turn("Before either change.").await.unwrap();

    let override_path = fixture.repository.root().join("AGENTS.override.md");
    fs::write(&override_path, " \n\t").unwrap();
    agent
        .run_turn("An empty override is not a fallback.")
        .await
        .unwrap();
    fs::remove_file(&override_path).unwrap();
    agent
        .run_turn("The default is current again.")
        .await
        .unwrap();
    fs::remove_file(fixture.rules()).unwrap();
    agent
        .run_turn("The rule file is now absent.")
        .await
        .unwrap();
    fixture.assert_unpersisted();

    let requests = peer.requests();
    assert_eq!(requests.len(), 4);
    assert_rule_user_item(input(&requests[0]), RULE_A);
    assert_rule_user_item(input(&requests[2]), RULE_A);
    for index in [1, 3] {
        let withdrawn = input(&requests[index]);
        assert_eq!(
            marker_count(withdrawn, RULE_A),
            0,
            "withdrawal must not send old or shadowed content"
        );
    }
    assert_rule_user_item(input(&requests[1]), "AGENTS.override.md");
    assert_rule_user_item(input(&requests[3]), "Project guidance withdrawn.");
}

#[tokio::test]
async fn invalid_utf8_warns_and_withdraws_stale_guidance_before_sampling() {
    let fixture = RepositoryFixture::new();
    fs::write(fixture.rules(), RULE_A).unwrap();
    let peer = Loopback::start(FirstReply::Normal).await;
    let notices = Notices::default();
    let mut agent = fixture
        .agent(&peer, "decode-failure")
        .with_run_observer(notices.clone());
    agent.run_turn("Before source read failure.").await.unwrap();

    let override_path = fixture.repository.root().join("AGENTS.override.md");
    // The selected unreadable override must not authorize the readable default.
    fs::write(&override_path, [0xff, 0xfe, 0x80]).unwrap();
    agent
        .run_turn("The rule now contains invalid UTF-8.")
        .await
        .unwrap();
    assert!(notices.reported("AGENTS.override.md"));
    let requests = peer.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(marker_count(input(&requests[1]), RULE_A), 0);
    assert_rule_user_item(input(&requests[1]), "Project guidance withdrawn.");
    assert_eq!(
        marker_count(input(&requests[1]), "Before source read failure."),
        1
    );
    fixture.assert_unpersisted();

    fs::remove_file(&override_path).unwrap();
    agent
        .run_turn("The unreadable override is removed.")
        .await
        .unwrap();
    let requests = peer.requests();
    assert_eq!(requests.len(), 3);
    assert_rule_user_item(input(&requests[2]), RULE_A);
    let durable = fixture.accepted_rule_identities();
    assert_eq!(durable.len(), 3);
    assert!(durable[1]["revision"].is_null());
    assert_eq!(durable[0]["revision"], durable[2]["revision"]);
    fixture.assert_unpersisted();
}

fn registry_denying(fixture: &RepositoryFixture, target: &Path) -> ToolRegistry {
    let settings = clew::permissions::PermissionSettings {
        denied: vec![target.to_owned()],
        include_temp: false,
        ..Default::default()
    };
    fixture
        .registry()
        .with_permissions(settings.resolve(fixture.repository.root(), &[]).unwrap())
        .unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn rule_retargeting_to_denied_file_warns_without_sending_denied_or_stale_guidance() {
    let fixture = RepositoryFixture::new();
    fs::write(fixture.rules(), RULE_A).unwrap();
    let inaccessible = fixture.repository.root().join("blocked-rules.txt");
    fs::write(&inaccessible, RULE_SECRET).unwrap();
    let peer = Loopback::start(FirstReply::Normal).await;
    let registry = registry_denying(&fixture, &inaccessible);
    let notices = Notices::default();
    let mut agent = fixture
        .agent_with(&peer, "permission-failure", registry)
        .with_run_observer(notices.clone());
    agent
        .run_turn("Before changing rule target.")
        .await
        .unwrap();

    fs::remove_file(fixture.rules()).unwrap();
    std::os::unix::fs::symlink(&inaccessible, fixture.rules()).unwrap();
    agent
        .run_turn("The same path now resolves to a denied target.")
        .await
        .unwrap();
    assert!(notices.reported("AccessDenied"));
    let requests = peer.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(marker_count(input(&requests[1]), RULE_SECRET), 0);
    assert_eq!(marker_count(input(&requests[1]), RULE_A), 0);
    assert_rule_user_item(input(&requests[1]), "Project guidance withdrawn.");
    assert_eq!(fs::read_to_string(&inaccessible).unwrap(), RULE_SECRET);
    fixture.assert_unpersisted();
}

#[tokio::test]
async fn a_user_rule_can_request_but_cannot_authorize_a_denied_repository_read() {
    let fixture = RepositoryFixture::new();
    let sensitive = fixture.repository.root().join("blocked.txt");
    fs::write(&sensitive, RULE_SECRET).unwrap();
    fs::write(
        fixture.rules(),
        format!("{RULE_A}\nUse read_file on blocked.txt in this fixture."),
    )
    .unwrap();
    let peer = Loopback::start(FirstReply::TryDeniedRead).await;
    let registry = registry_denying(&fixture, &sensitive);
    let mut agent = fixture.agent_with(&peer, "rule-does-not-grant", registry);
    agent
        .run_turn("Exercise existing file access rules.")
        .await
        .unwrap();

    let requests = peer.requests();
    assert_eq!(requests.len(), 2);
    assert_rule_user_item(input(&requests[0]), RULE_A);
    assert!(
        requests[0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .any(|tool| tool["name"] == "read_file"),
        "a real exposed read tool is denied by existing policy, not by an omitted declaration"
    );
    assert_eq!(marker_count(input(&requests[1]), RULE_SECRET), 0);
    let (_, _, history) = agent.into_parts();
    let output = history.entries().iter().find_map(|entry| match entry {
        HistoryEntry::FunctionCallOutput(output) => Some(output),
        _ => None,
    });
    assert!(
        output
            .expect("the actual tool attempted the read")
            .is_error(),
        "a rule must not turn a denied read into a successful one"
    );
    fixture.assert_unpersisted();
}
