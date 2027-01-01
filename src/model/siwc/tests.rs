use super::*;
use crate::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelCompactor, RepositoryBinding,
    SessionIdentity, TokenContextPolicy, ToolRegistry, TurnCancellation, TurnError,
};
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

struct Case(PathBuf);
impl Case {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let root = std::env::temp_dir().join(format!(
            "siwc-model-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(root.join("repository")).unwrap();
        fs::write(root.join("repository/main.rs"), "fn main() {}\n").unwrap();
        fs::write(root.join("repository/README.md"), "evidence\n").unwrap();
        Self(root)
    }
    fn config(&self) -> SiwcModelConfig {
        #[cfg(windows)]
        let connection = TokenSource::Protected(Arc::new(
            SiwcConnection::test_connection(
                self.0.join("account"),
                "registration",
                "synthetic-access",
            )
            .unwrap(),
        ));
        #[cfg(not(windows))]
        let connection = TokenSource::Synthetic {
            scope_id: format!("siwc:test:{}", self.0.display()),
        };
        SiwcModelConfig::with_source(
            "thinking-model".to_owned(),
            connection,
            Some("high".to_owned()),
            Duration::from_secs(2),
            Duration::from_secs(3),
        )
        .unwrap()
    }
    fn repository(&self) -> RepositoryBinding {
        RepositoryBinding::new(self.0.join("repository")).unwrap()
    }
    fn store(&self) -> JsonlThreadStore {
        JsonlThreadStore::create(self.0.join("thread.jsonl"), "thread", &self.repository()).unwrap()
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn model(config: SiwcModelConfig, url: String) -> SiwcModel {
    let mut model = SiwcModel::new(config);
    model.endpoint = url;
    model
}

#[test]
fn request_body_carries_root_prompt_cache_key() {
    let case = Case::new();
    let request = ModelRequest::new(
        "system".to_owned(),
        vec![HistoryEntry::UserMessage("task".to_owned())],
        vec![],
    )
    .with_cache_root_thread_id(Some("root-thread".to_owned()));
    let body = request_body(&case.config(), &request).unwrap();
    assert_eq!(body["prompt_cache_key"], "root-thread");
    assert_eq!(body["store"], false);
}

#[test]
fn authorized_project_rules_are_a_separate_user_item_and_are_counted_by_siwc() {
    use crate::model::ProjectRuleMessage;
    use crate::world_state::{ProjectRuleVersion, WorldStateSnapshot};
    use std::collections::BTreeMap;

    let case = Case::new();
    let config = case.config();
    let host = SiwcModel::new(config.clone());
    let other_route = Case::new();
    assert_eq!(
        host.project_rule_projection_scope(),
        SiwcModel::new(config.clone()).project_rule_projection_scope()
    );
    assert_ne!(
        host.project_rule_projection_scope(),
        SiwcModel::new(other_route.config()).project_rule_projection_scope()
    );
    let slot = WorldStateSnapshot {
        project_rules: Some(ProjectRuleVersion {
            epoch: 1,
            revision: Some("a".repeat(64)),
            projection_scope: host.project_rule_projection_scope(),
        }),
        ..WorldStateSnapshot::default()
    };
    let base = ModelRequest::new(
        "host system".to_owned(),
        vec![
            HistoryEntry::UserMessage("earlier user input".to_owned()),
            HistoryEntry::WorldState(slot.full_update()),
            HistoryEntry::UserMessage("actual task".to_owned()),
        ],
        vec![],
    );
    let rules = "NATIVE_PROJECT_RULE";
    let request = base
        .clone()
        .with_project_rule_messages(BTreeMap::from([(1, ProjectRuleMessage::new(rules))]));
    let body = request_body(&config, &request).unwrap();
    assert_eq!(body["instructions"], "host system");
    assert_eq!(
        body["input"],
        json!([
            {"role":"user","content":"earlier user input"},
            {"role":"user","content":rules},
            {"role":"user","content":"actual task"},
        ])
    );
    let estimated = host.estimate_request_tokens(&request).unwrap();
    assert_eq!(estimated, serde_json::to_vec(&body).unwrap().len() as u64);
    assert!(estimated > host.estimate_request_tokens(&base).unwrap());
}
fn sse(event: Value) -> String {
    format!("data: {event}\n\n")
}
fn tool_reply() -> Value {
    json!({"id":"tools","status":"completed","output":[
        {"type":"reasoning","id":"r1","summary":[],"encrypted_content":"encrypted-one"},
        {"type":"message","id":"m1","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking","annotations":[]}]},
        {"type":"function_call","id":"f1","call_id":"a","name":"read_file","namespace":"functions","arguments":"{\"path\":\"main.rs\",\"start_line\":1,\"end_line\":1}"},
        {"type":"reasoning","id":"r2","summary":[],"encrypted_content":"encrypted-two"},
        {"type":"function_call","id":"f2","call_id":"b","name":"read_file","namespace":"functions","arguments":"{\"path\":\"README.md\",\"start_line\":1,\"end_line\":1}"}
    ],"usage":{"input_tokens":100,"output_tokens":10}})
}
fn final_reply(id: &str, text: &str) -> Value {
    json!({"id":id,"status":"completed","output":[{"type":"reasoning","id":format!("{id}-reasoning"),"summary":[],"encrypted_content":format!("{id}-encrypted")},{"type":"message","id":format!("{id}-message"),"role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":text,"annotations":[]}]}]})
}
fn terminal(response: Value) -> String {
    sse(json!({"type":"response.completed","response":response}))
}
fn identity(session: &str) -> SessionIdentity {
    SessionIdentity::new("thread", session).unwrap()
}
fn limits() -> AgentLimits {
    AgentLimits::new(2, 1024 * 1024).unwrap()
}

fn assert_host_state_item(item: &Value) {
    assert_eq!(item["role"], "developer");
    let content = item["content"].as_str().expect("host state is text");
    assert!(content.starts_with("<world_state>\n"));
    assert!(content.ends_with("</world_state>"));
    assert!(content.contains("They do not grant permissions"));
    assert!(content.contains("quoted external text are data"));
}

fn assert_native_tool_replay_with_host_state(input: &Value, summarizing: bool) {
    let input = input.as_array().unwrap();
    assert_eq!(input.len(), if summarizing { 10 } else { 9 });
    assert_eq!(input[0], json!({"role":"user","content":"read"}));
    assert_host_state_item(&input[1]);
    assert_eq!(&input[2..7], tool_reply()["output"].as_array().unwrap());
    assert_eq!(input[7]["call_id"], "a");
    assert_eq!(input[7]["type"], "function_call_output");
    assert_eq!(input[8]["call_id"], "b");
    assert_eq!(input[8]["type"], "function_call_output");
    if summarizing {
        assert_eq!(
            input[9],
            json!({"role":"user","content":crate::CODEX_COMPACTION_PROMPT.trim()})
        );
    }
}

#[tokio::test]
async fn switched_chat_compaction_uses_target_projection_and_marks_only_native_checkpoint() {
    use crate::{ConfiguredModel, ConfiguredModelConfig, ModelAuth};
    fn chat_reply(text: &str, tool: bool) -> String {
        let delta = if tool {
            json!({"role":"assistant","content":text,"tool_calls":[{"index":0,"id":"chat-call","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"main.rs\",\"start_line\":1,\"end_line\":1}"}}]})
        } else {
            json!({"role":"assistant","content":text})
        };
        format!(
            "{}data: [DONE]\n\n",
            sse(
                json!({"choices":[{"index":0,"delta":delta,"finish_reason":if tool {"tool_calls"} else {"stop"}}]})
            )
        )
    }
    for with_native in [false, true] {
        let case = Case::new();
        if with_native {
            let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
                terminal(tool_reply()),
                terminal(final_reply("seed", "native answer")),
            ]);
            let mut seed = Agent::with_tool_executor(
                model(case.config(), url),
                ToolRegistry::new(case.repository()),
                limits(),
                identity("native"),
            )
            .with_thread_store(case.store())
            .unwrap();
            seed.run_turn("seed native history").await.unwrap();
            drop(seed);
            worker.join().unwrap();
        } else {
            drop(case.store());
        }
        let store = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
        let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
            chat_reply("read again", true),
            chat_reply("short summary", false),
            chat_reply("continued", false),
        ]);
        let config = ConfiguredModelConfig::new(
            "plain-chat",
            url,
            ModelAuth::None,
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({}),
        )
        .unwrap();
        let mut agent = Agent::with_tool_executor(
            ConfiguredModel::new(config.clone()),
            ToolRegistry::new(case.repository()),
            limits(),
            identity("chat"),
        )
        .with_thread_store(store)
        .unwrap()
        .with_auto_compactor(ModelCompactor::new(ConfiguredModel::new(config)), 1)
        .unwrap();
        assert_eq!(
            agent.run_turn("continue in Chat").await.unwrap().content(),
            "continued"
        );
        drop(agent);
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 3);
        assert!(
            requests[1].1["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["role"] == "tool")
        );
        assert!(!requests[1].1.to_string().contains("encrypted-one"));
        let log = fs::read_to_string(case.0.join("thread.jsonl")).unwrap();
        let checkpoint = log
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .find(|v| v["event"] == "input_compaction_checkpoint")
            .unwrap();
        assert_eq!(checkpoint["model_context"] == "new_context", with_native);
        assert!(checkpoint["world_state"]["sections"].is_object());
        assert_eq!(log.contains("encrypted-one"), with_native);
        let restored = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
        assert_eq!(
            restored.restored_history().entries()[0],
            HistoryEntry::CompactionSummary("short summary".to_owned())
        );
        assert!(matches!(
            restored.restored_history().entries()[1],
            HistoryEntry::WorldState(_)
        ));
    }
}

fn streamed_reply(mut response: Value) -> String {
    let mut wire = sse(json!({"type":"response.created","response":{"id":response["id"]}}));
    for (index, item) in response["output"].as_array().unwrap().iter().enumerate() {
        wire.push_str(&sse(
            json!({"type":"response.output_item.added","output_index":index,"item":item}),
        ));
        wire.push_str(&sse(
            json!({"type":"response.output_item.done","output_index":index,"item":item}),
        ));
    }
    response["output"] = json!([]);
    wire.push_str(&terminal(response));
    wire
}

#[tokio::test]
async fn actual_http_empty_terminal_preserves_streamed_answer_tools_and_resumed_state() {
    let case = Case::new();
    let config = case.config();
    let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
        streamed_reply(tool_reply()),
        streamed_reply(final_reply("answer", "done")),
        streamed_reply(final_reply("next", "followup")),
    ]);
    let mut agent = Agent::with_tool_executor(
        model(config.clone(), url.clone()),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("streamed"),
    )
    .with_thread_store(case.store())
    .unwrap();
    assert_eq!(agent.run_turn("read").await.unwrap().content(), "done");
    drop(agent);
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    let mut resumed = Agent::with_tool_executor(
        model(config, url),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("resumed"),
    )
    .with_thread_store(recovered)
    .unwrap();
    assert_eq!(
        resumed.run_turn("next").await.unwrap().content(),
        "followup"
    );
    drop(resumed);
    let requests = worker.join().unwrap();
    assert_native_tool_replay_with_host_state(&requests[1].1["input"], false);
    assert_eq!(
        &requests[1].1["input"].as_array().unwrap()[..2],
        requests[0].1["input"].as_array().unwrap()
    );
    assert!(
        requests[2].1["input"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["encrypted_content"] == "answer-encrypted")
    );
}

#[tokio::test]
async fn actual_http_tool_cycle_and_fresh_session_preserve_native_state_and_frozen_wire() {
    let case = Case::new();
    let config = case.config();
    let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
        terminal(tool_reply()),
        terminal(final_reply("answer", "done")),
        terminal(final_reply("next", "followup")),
    ]);
    let mut agent = Agent::with_tool_executor(
        model(config.clone(), url.clone()),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("first"),
    )
    .with_thread_store(case.store())
    .unwrap();
    assert_eq!(agent.run_turn("read").await.unwrap().content(), "done");
    drop(agent);
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    let mut resumed = Agent::with_tool_executor(
        model(config, url),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("second"),
    )
    .with_thread_store(recovered)
    .unwrap();
    assert_eq!(
        resumed.run_turn("next").await.unwrap().content(),
        "followup"
    );
    drop(resumed);
    let requests = worker.join().unwrap();
    for (headers, body) in &requests {
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("authorization: bearer synthetic-access")
        );
        assert_eq!(body["stream"], true);
        assert_eq!(body["store"], false);
        assert_eq!(body["reasoning"]["effort"], "high");
        assert_eq!(body["tools"][0]["type"], "namespace");
        assert_eq!(body["tools"][0]["name"], "functions");
        for key in [
            "max_output_tokens",
            "max_tokens",
            "temperature",
            "prompt_cache_retention",
            "previous_response_id",
        ] {
            assert!(body.get(key).is_none());
        }
    }
    assert_native_tool_replay_with_host_state(&requests[1].1["input"], false);
    assert_eq!(
        &requests[1].1["input"].as_array().unwrap()[..2],
        requests[0].1["input"].as_array().unwrap()
    );
    assert!(
        requests[1].1["input"][7]["output"]
            .as_str()
            .unwrap()
            .contains("fn main")
    );
    assert!(
        requests[2].1["input"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["encrypted_content"] == "answer-encrypted")
    );
}

#[tokio::test]
async fn actual_http_shared_usage_errors_are_safe_and_classified_without_hidden_retry() {
    for (status, code, fact, retry) in [
        (
            429,
            "subscription_sharing_usage_limit_exceeded",
            super::super::ModelFailureFacts::SiwcUsageLimitExceeded,
            false,
        ),
        (
            503,
            "usage_unavailable",
            super::super::ModelFailureFacts::SiwcUsageUnavailable,
            true,
        ),
    ] {
        let case = Case::new();
        let config = case.config();
        let (url, worker) = super::super::configured::wire_tests::mock_json(
            json!({"error":{"code":code,"message":"private-error-body"}}).to_string(),
            status,
        );
        let error = model(config, url)
            .sample(ModelRequest::new(
                "instructions".to_owned(),
                vec![HistoryEntry::UserMessage("question".to_owned())],
                vec![],
            ))
            .await
            .unwrap_err();
        assert_eq!(error.facts(), Some(fact));
        assert_eq!(error.is_retryable(), retry);
        assert!(!format!("{error:?}").contains("private-error-body"));
        worker.join().unwrap();
    }
    for (code, fact, retry) in [
        (
            "subscription_sharing_usage_limit_exceeded",
            super::super::ModelFailureFacts::SiwcUsageLimitExceeded,
            false,
        ),
        (
            "subscription_sharing_usage_unavailable",
            super::super::ModelFailureFacts::SiwcUsageUnavailable,
            true,
        ),
    ] {
        let case = Case::new();
        let config = case.config();
        let (url, worker) = super::super::configured::wire_tests::mock(
            sse(
                json!({"type":"response.failed","response":{"error":{"code":code,"message":"private"}}}),
            ),
            200,
        );
        let error = model(config, url)
            .sample(ModelRequest::new(String::new(), vec![], vec![]))
            .await
            .unwrap_err();
        assert_eq!(error.facts(), Some(fact));
        assert_eq!(error.is_retryable(), retry);
        worker.join().unwrap();
    }
}

#[tokio::test]
async fn actual_http_unclassified_service_error_keeps_safe_failure_facts() {
    let case = Case::new();
    let (url, worker) = super::super::configured::wire_tests::mock(
        sse(
            json!({"type":"error","error":{"code":"new_service_error","message":"private-error-body"},"sequence_number":4}),
        ),
        200,
    );
    let error = model(case.config(), url)
        .sample(ModelRequest::new(
            "instructions".into(),
            vec![HistoryEntry::UserMessage("question".into())],
            vec![],
        ))
        .await
        .unwrap_err();
    assert_eq!(
        error.facts(),
        Some(super::super::ModelFailureFacts::SiwcServiceError)
    );
    assert_eq!(error.kind(), ModelErrorKind::Unavailable);
    assert_eq!(error.reason(), None);
    assert!(!error.is_retryable());
    assert!(!format!("{error:?}").contains("private-error-body"));
    worker.join().unwrap();
}

#[tokio::test]
async fn actual_http_summary_starts_new_context_then_continues_original_turn() {
    let case = Case::new();
    let config = case.config();
    let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
        terminal(tool_reply()),
        terminal(final_reply("summary", "local summary")),
        terminal(final_reply("continued", "done")),
    ]);
    let mut agent = Agent::with_tool_executor(
        model(config.clone(), url.clone()),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("first"),
    )
    .with_thread_store(case.store())
    .unwrap()
    .with_auto_compactor(ModelCompactor::new(model(config, url)), 1)
    .unwrap();
    assert_eq!(agent.run_turn("read").await.unwrap().content(), "done");
    drop(agent);
    let requests = worker.join().unwrap();
    assert!(requests[1].1.get("tools").is_none());
    assert_native_tool_replay_with_host_state(&requests[1].1["input"], true);
    let replacement = requests[2].1["input"].as_array().unwrap();
    assert_eq!(replacement.len(), 3);
    assert_eq!(replacement[0]["role"], "developer");
    let summary = replacement[0]["content"].as_str().unwrap();
    assert!(
        summary.contains("model-generated compaction summary")
            && summary.ends_with("> local summary")
    );
    assert_eq!(replacement[2], json!({"role":"user","content":"read"}));
    assert_host_state_item(&replacement[1]);
    assert_eq!(
        replacement[1], requests[0].1["input"][1],
        "compaction rebuilds the same current host state without native replay"
    );
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert!(matches!(
        recovered.restored_history().entries()[0],
        HistoryEntry::CompactionSummary(_)
    ));
    let log = fs::read_to_string(case.0.join("thread.jsonl")).unwrap();
    assert_eq!(log.matches("function_call_output").count(), 2);
    assert!(log.contains("encrypted-one"));
    assert!(log.contains("\"model_context\":\"new_context\""));
}

#[tokio::test]
async fn actual_http_token_threshold_summarizes_and_capacity_rejects_before_network() {
    let case = Case::new();
    let config = case.config();
    let mut tools = tool_reply();
    tools["usage"]["input_tokens"] = json!(10000);
    let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
        terminal(tools),
        terminal(final_reply("summary", "local summary")),
        terminal(final_reply("continued", "done")),
    ]);
    let token_limits =
        limits().with_token_context(TokenContextPolicy::new(20000, 2000, 8000).unwrap());
    let mut agent = Agent::with_tool_executor(
        model(config.clone(), url.clone()),
        ToolRegistry::new(case.repository()),
        token_limits,
        identity("token-first"),
    )
    .with_thread_store(case.store())
    .unwrap()
    .with_auto_compactor(ModelCompactor::new(model(config.clone(), url)), 1)
    .unwrap();
    assert_eq!(agent.run_turn("read").await.unwrap().content(), "done");
    drop(agent);
    assert_eq!(worker.join().unwrap().len(), 3);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut agent = Agent::new(
        model(
            config,
            format!("http://{}/v1/responses", listener.local_addr().unwrap()),
        ),
        limits().with_token_context(TokenContextPolicy::new(2, 1, 1).unwrap()),
        identity("tiny-budget"),
    );
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::ContextTokenLimitExceeded { .. })
    ));
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}

#[tokio::test]
async fn actual_http_summary_failure_keeps_native_facts_and_installs_no_checkpoint() {
    let case = Case::new();
    let config = case.config();
    let (url, worker) = super::super::configured::wire_tests::mock_sse_sequence(vec![
        terminal(tool_reply()),
        sse(
            json!({"type":"response.failed","response":{"error":{"code":"subscription_sharing_usage_limit_exceeded"}}}),
        ),
    ]);
    let mut agent = Agent::with_tool_executor(
        model(config.clone(), url.clone()),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("first"),
    )
    .with_thread_store(case.store())
    .unwrap()
    .with_auto_compactor(ModelCompactor::new(model(config.clone(), url)), 1)
    .unwrap();
    assert!(matches!(
        agent.run_turn("read").await,
        Err(TurnError::CompactionFailed { .. })
    ));
    drop(agent);
    assert_eq!(worker.join().unwrap().len(), 2);
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert!(
        super::super::replay_responses_history(
            &config.scope(),
            recovered.restored_history().entries()
        )
        .unwrap()
        .iter()
        .any(|item| item["encrypted_content"] == "encrypted-one")
    );
    assert!(
        !fs::read_to_string(case.0.join("thread.jsonl"))
            .unwrap()
            .contains("compaction_checkpoint")
    );
}

#[tokio::test]
async fn actual_http_cancel_during_summary_preserves_outputs_without_a_checkpoint() {
    use std::io::{Read, Write};
    let case = Case::new();
    let config = case.config();
    let cancellation = TurnCancellation::new();
    let trigger = cancellation.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/responses", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        super::super::configured::wire_tests::serve_response(
            &listener,
            terminal(tool_reply()),
            200,
            "text/event-stream",
        );
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(2)))
            .unwrap();
        let mut bytes = Vec::new();
        let mut buffer = [0; 1024];
        while !bytes.windows(4).any(|w| w == b"\r\n\r\n") {
            let n = stream.read(&mut buffer).unwrap();
            assert!(n > 0);
            bytes.extend_from_slice(&buffer[..n]);
        }
        let partial = sse(json!({"type":"response.created","response":{"id":"pending-summary"}}));
        write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{partial}", partial.len()+1000).unwrap();
        stream.flush().unwrap();
        trigger.cancel();
    });
    let mut agent = Agent::with_tool_executor(
        model(config.clone(), url.clone()),
        ToolRegistry::new(case.repository()),
        limits(),
        identity("first"),
    )
    .with_thread_store(case.store())
    .unwrap()
    .with_auto_compactor(ModelCompactor::new(model(config.clone(), url)), 1)
    .unwrap();
    assert!(matches!(
        agent
            .run_turn_with_cancellation("read", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    ));
    drop(agent);
    worker.join().unwrap();
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert!(
        super::super::replay_responses_history(
            &config.scope(),
            recovered.restored_history().entries()
        )
        .unwrap()
        .iter()
        .any(|item| item["encrypted_content"] == "encrypted-one")
    );
    let log = fs::read_to_string(case.0.join("thread.jsonl")).unwrap();
    assert_eq!(log.matches("function_call_output").count(), 2);
    assert!(!log.contains("compaction_checkpoint"));
}

#[tokio::test]
async fn native_preview_separates_process_messages_and_hides_reasoning() {
    use super::super::configured::wire_tests::{Capture, gated_sse};
    use crate::ModelContentUpdate::*;
    let case = Case::new();
    let commentary = json!({"type":"message","id":"comment","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"private commentary","annotations":[]}]});
    let reasoning = json!({"type":"reasoning","id":"reason","summary":[],"encrypted_content":"private ciphertext"});
    let message = json!({"type":"message","id":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"hello","annotations":[]}]});
    let prefix = sse(json!({"type":"response.created","response":{"id":"reply"}}))
        + &sse(json!({"type":"response.output_item.done","output_index":0,"item":reasoning}))
        + &sse(json!({"type":"response.output_item.done","output_index":1,"item":commentary}))
        + &sse(json!({"type":"response.output_item.added","output_index":2,"item":message}));
    let suffix = sse(json!({"type":"response.output_item.done","output_index":2,"item":message}))
        + &terminal(
            json!({"id":"reply","status":"completed","output":[reasoning,commentary,message]}),
        );
    let (url, release, worker) = gated_sse(prefix, suffix);
    let mut observer = Capture {
        updates: vec![],
        release: Some(release),
    };
    let request = ModelRequest::new(
        "system".into(),
        vec![HistoryEntry::UserMessage("hello".into())],
        vec![],
    );
    let result = model(case.config(), url)
        .sample_observed(request, &mut observer)
        .await
        .unwrap();
    worker.join().unwrap();
    assert_eq!(
        observer
            .updates
            .iter()
            .filter(|update| !matches!(update, ProcessSnapshot(_)))
            .cloned()
            .collect::<Vec<_>>(),
        vec![Snapshot("hello".into())]
    );
    let process = observer
        .updates
        .iter()
        .filter_map(|update| match update {
            ProcessSnapshot(messages) => Some(messages),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(process.len(), 2);
    assert_eq!(process[0][0].content, "private commentary");
    assert_eq!(process[0][0].output_index, 1);
    assert_eq!(process[0][0].process_index, None);
    assert_eq!(process[1][0].process_index, Some(0));
    assert!(!format!("{:?}", observer.updates).contains("private ciphertext"));
    assert!(
        matches!(result.response,ModelResponse::WithState{reply,..} if matches!(*reply,ModelResponse::FinalText(ref text) if text=="hello"))
    );
}

#[cfg(not(windows))]
#[test]
fn production_connection_supports_local_protected_storage() {
    let case = Case::new();
    let root = case.0.join("production-account");
    let connection = SiwcConnection::new(root.clone(), "registration".into()).unwrap();
    assert_eq!(
        connection.status().unwrap(),
        crate::siwc_auth::ConnectionStatus::SignedOut
    );
    assert!(root.join("installation-host.json").exists());
}

#[tokio::test]
async fn verified_tool_image_uses_the_account_responses_call_not_a_user_message() {
    use super::super::configured::wire_tests::{mock, sse};
    use crate::{CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ProviderCallId};
    use std::collections::HashMap;
    let case = Case::new();
    let mut config = case.config();
    assert!(!config.capabilities().tool_images);
    config.model = "gpt-6.2-sol".to_owned();
    // Reconstruct the same reviewed fact the account binder freezes on opening.
    config.additional_tools = super::super::tool_capabilities::supports_additional_tools(
        super::super::tool_capabilities::Connection::ChatGptSiwc,
        &config.model,
    );
    let prepared = super::super::ProductionModelConfig::Siwc(config.clone()).capabilities();
    assert!(prepared.tool_images && prepared.incremental_tool_declarations);
    assert!(prepared.user_images && !prepared.mcp_tool_dispatch);
    let terminal = json!({"type":"response.completed","response":{"status":"completed","id":"fixture","output":[{"type":"message","id":"reply","role":"assistant","status":"completed","content":[{"type":"output_text","text":"handled","annotations":[]}]}]}});
    let (base, peer) = mock(sse(terminal), 200);
    let mut model = super::super::ProductionModel::Siwc(model(config, format!("{base}/responses")));
    assert_eq!(model.capabilities(), prepared);
    assert!(model.supports_tool_images());
    assert!(model.supports_user_images());
    let image = crate::mcp::image::VerifiedMcpImage::from_mcp(
        "image/png", "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==",
    ).unwrap();
    let image_url = image.data_url();
    let call = CallId::new(2);
    let plain = ModelRequest::new(
        "system".into(),
        vec![
            HistoryEntry::UserMessage("fixture".into()),
            HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
                call,
                ProviderCallId::new("inspection"),
                "inspect_fixture",
                "{}",
            )])),
            HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(call, "result")),
        ],
        vec![],
    );
    let request = plain
        .clone()
        .with_mcp_images(HashMap::from([(call, vec![image])]));
    assert_eq!(
        model.estimate_request_tokens(&request).unwrap()
            - model.estimate_request_tokens(&plain).unwrap(),
        8192
    );
    model.sample(request).await.unwrap();
    let (_, body) = peer.join().unwrap();
    let items = body["input"].as_array().unwrap();
    let output = items.last().unwrap();
    assert_eq!(output["type"], "function_call_output");
    assert_eq!(output["call_id"], items[items.len() - 2]["call_id"]);
    assert_eq!(
        output["output"],
        json!([
          {"type":"input_text","text":"result"},
          {"type":"input_image","image_url":image_url,"detail":"high"}
        ])
    );
}

#[tokio::test]
async fn siwc_sol_sends_only_current_user_image_and_keeps_unknown_model_closed() {
    use super::super::configured::wire_tests::{mock, sse};
    use crate::user_image::PreparedUserImage;

    let case = Case::new();
    let unknown = case.config();
    let mut config = unknown.clone();
    config.model = "gpt-6.1-sol".into();
    assert!(SiwcModelConfig::allows_user_images(&config.model));
    assert!(!SiwcModelConfig::allows_user_images(&unknown.model));
    let mut bytes = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
        encoder.set_color(png::ColorType::Rgba);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&[1, 2, 3, 255])
            .unwrap();
    }
    let image = PreparedUserImage::prepare(&bytes).unwrap();
    let image_url = image.data_url();
    let entry = HistoryEntry::UserMessageWithImages {
        content: "same message".into(),
        attachments: vec![image.reference().clone()],
    };
    let plain = ModelRequest::new("system".into(), vec![entry.clone(), entry], vec![]);
    let request = plain
        .clone()
        .with_user_images(std::collections::HashMap::from([(1, vec![image])]));
    assert!(
        matches!(request_body(&unknown, &request), Err(error) if error.kind() == ModelErrorKind::RequestRejected)
    );
    let disabled = config.clone().with_user_images_disabled(true);
    assert!(!disabled.capabilities().user_images);
    assert!(disabled.capabilities().tool_images);
    assert!(request_body(&disabled, &request).is_err());
    let terminal = json!({"type":"response.completed","response":{"status":"completed","id":"fixture","output":[{"type":"message","id":"reply","role":"assistant","status":"completed","content":[{"type":"output_text","text":"handled","annotations":[]}]}]}});
    let (base, peer) = mock(sse(terminal), 200);
    let mut model = super::super::ProductionModel::Siwc(model(config, format!("{base}/responses")));
    assert_eq!(
        model.estimate_request_tokens(&request).unwrap()
            - model.estimate_request_tokens(&plain).unwrap(),
        8192
    );
    model.sample(request).await.unwrap();
    let (_, body) = peer.join().unwrap();
    assert_eq!(body["model"], "gpt-6.1-sol");
    let items = body["input"].as_array().unwrap();
    assert!(
        items[0]["content"]
            .as_str()
            .unwrap()
            .contains("pixels are not included")
    );
    assert_eq!(items[1]["role"], "user");
    assert_eq!(
        items[1]["content"][1],
        json!({"type":"input_image","image_url":image_url,"detail":"high"})
    );
}

#[tokio::test]
async fn siwc_native_failure_replay_preserves_the_precise_redacted_reason() {
    use super::super::configured::wire_tests::mock;
    use crate::ModelErrorReason::*;
    let call = json!({"type":"function_call","id":"item-1","call_id":"PRIVATE_ID","name":"read_file","arguments":"{}"});
    let mut missing_name = call.clone();
    missing_name["name"] = Value::Null;
    let mut malformed = call.clone();
    malformed["arguments"] = json!("{PRIVATE_ARGUMENT");
    let mut duplicate = call.clone();
    duplicate["id"] = json!("item-2");
    let complete =
        |output: Value| terminal(json!({"id":"reply","status":"completed","output":output}));
    for (body, reason, retryable) in [
        (complete(json!([])), EmptyResponse, false),
        (
            complete(json!([{"type":"reasoning","id":"reason","summary":[]}])),
            EmptyResponse,
            false,
        ),
        (
            complete(json!([missing_name])),
            IncompleteToolIdentity,
            false,
        ),
        (complete(json!([malformed])), MalformedToolArguments, false),
        (
            complete(json!([call, duplicate])),
            DuplicateToolCallId,
            false,
        ),
        (complete(json!([call, call])), DuplicateToolCallId, false),
        (
            sse(
                json!({"type":"response.function_call_arguments.delta","output_index":0,"delta":"PRIVATE_TEXT"}),
            ),
            IncompleteToolIdentity,
            false,
        ),
        (
            sse(
                json!({"type":"response.function_call_arguments.done","output_index":0,"item_id":"item-1","arguments":{"PRIVATE_KEY":"private"}}),
            ),
            MalformedToolArguments,
            false,
        ),
        (
            sse(json!({"type":"response.created","response":{"id":"PRIVATE_ID"}})),
            MissingTerminalEvent,
            false,
        ),
        (
            sse(
                json!({"type":"error","error":{"code":"insufficient_quota","type":"rate_limit_error","message":"PRIVATE_MESSAGE"}}),
            ),
            ProviderQuotaExhausted,
            false,
        ),
        (
            sse(json!({"type":"error","code":"slow_down","message":"PRIVATE_MESSAGE"})),
            ResponsesStreamRateLimit,
            false,
        ),
        (
            sse(
                json!({"type":"error","error":{"type":"rate_limit_error","message":"PRIVATE_MESSAGE"}}),
            ),
            ResponsesStreamRateLimit,
            false,
        ),
        (
            sse(
                json!({"type":"error","error":{"code":"rate_limit_exceeded","message":"PRIVATE_MESSAGE"}}),
            ),
            ResponsesStreamRateLimit,
            true,
        ),
        (
            "data: {PRIVATE_INVALID}\n\n".to_owned(),
            ProviderResponseParse,
            false,
        ),
    ] {
        let case = Case::new();
        let (url, worker) = mock(body, 200);
        let error = model(case.config(), url)
            .sample(ModelRequest::new(
                String::new(),
                vec![HistoryEntry::UserMessage("question".into())],
                vec![],
            ))
            .await
            .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.reason(), Some(reason), "{error:?}");
        assert_eq!(error.is_retryable(), retryable);
        assert!(!format!("{error:?}").contains("PRIVATE"));
    }
}

#[tokio::test]
async fn siwc_http_429_distinguishes_quota_from_temporary_rate_limit() {
    use super::super::configured::wire_tests::mock_json;
    use crate::ModelErrorReason::ProviderQuotaExhausted;
    for (failure_type, reason) in [
        ("insufficient_quota", Some(ProviderQuotaExhausted)),
        ("rate_limit_error", None),
    ] {
        let case = Case::new();
        let (url, worker) = mock_json(
            json!({"error":{"type":failure_type,"message":"PRIVATE_MESSAGE"}}).to_string(),
            429,
        );
        let error = model(case.config(), url)
            .sample(ModelRequest::new(String::new(), vec![], vec![]))
            .await
            .unwrap_err();
        worker.join().unwrap();
        assert_eq!(error.reason(), reason);
        assert_eq!(error.is_retryable(), reason.is_none());
        assert_eq!(
            error.facts(),
            Some(super::super::ModelFailureFacts::HttpStatus(429))
        );
        assert!(!format!("{error:?}").contains("PRIVATE"));
    }
}

#[tokio::test]
async fn deferred_mcp_host_search_is_an_ordinary_siwc_function() {
    for incremental in [false, true] {
        verify_deferred_mcp_siwc(incremental).await;
    }
}

async fn verify_deferred_mcp_siwc(incremental: bool) {
    use crate::{
        CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ProviderCallId, ToolSpec,
    };
    let case = Case::new();
    let search = crate::tools::MCP_TOOL_SEARCH;
    let loaded = "mcp__fixture__get_issue";
    let schema = |name| {
        ToolSpec::new(
            name,
            "Fixture function",
            json!({"type":"object","properties":{}}),
        )
    };
    let function = |id, name, arguments| {
        terminal(
            json!({"id":format!("reply-{id}"),"status":"completed","output":[
                {"type":"function_call","id":format!("item-{id}"),"call_id":id,"name":name,"namespace":"functions","arguments":arguments}
            ]}),
        )
    };
    let (url, peer) = super::super::configured::wire_tests::mock_sse_sequence(vec![
        function("search-id", search, "{\"query\":\"get_issue\"}"),
        function("read-id", loaded, "{}"),
        terminal(final_reply("final", "fixture finished")),
    ]);
    let mut config = case.config();
    config.additional_tools = incremental;
    let mut model = model(config, url);
    let mut history = vec![HistoryEntry::UserMessage("Get the fixture issue.".into())];
    let make = |history, has_loaded| {
        let mut specs = vec![schema(search)];
        if has_loaded && !incremental {
            specs.push(schema(loaded));
        }
        ModelRequest::new("rules".into(), history, vec![])
            .with_request_local_tools(specs)
            .with_incremental_tool_declarations(incremental)
    };
    for (step, (expected, output)) in [(search, "get_issue loaded"), (loaded, "fixture result")]
        .into_iter()
        .enumerate()
    {
        let (response, state) = model
            .sample(make(history.clone(), step > 0))
            .await
            .unwrap()
            .into_assistant_parts();
        let ModelResponse::ToolCalls(calls) = response else {
            panic!("expected ordinary function call")
        };
        let [call] = calls.intents() else {
            panic!("expected one function call")
        };
        assert_eq!(call.tool_name(), expected);
        let id = CallId::new(step as u64 + 1);
        let provider_id = ProviderCallId::new(if step == 0 { "search-id" } else { "read-id" });
        assert_eq!(call.provider_call_id(), &provider_id);
        history.push(HistoryEntry::FunctionCallBatch(
            FunctionCallBatch::new(vec![FunctionCall::new(
                id,
                provider_id,
                expected,
                call.arguments(),
            )])
            .with_state(state),
        ));
        history.push(HistoryEntry::FunctionCallOutput(
            FunctionCallOutput::success(id, output),
        ));
        if step == 0 && incremental {
            let mut snapshot = crate::world_state::WorldStateSnapshot::default();
            snapshot.set_tool_catalog(&[schema(loaded)]);
            history.push(HistoryEntry::WorldState(snapshot.full_update()));
        }
    }
    assert_eq!(
        model
            .sample(make(history, true))
            .await
            .unwrap()
            .into_assistant_parts()
            .0,
        ModelResponse::final_text("fixture finished")
    );
    let requests = peer.join().unwrap();
    let names = |body: &Value| {
        body["tools"][0]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|spec| spec["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&requests[0].1), [search]);
    if incremental {
        assert_eq!(names(&requests[1].1), [search]);
        for (_, body) in &requests[1..] {
            let additions: Vec<_> = body["input"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["type"] == "additional_tools")
                .collect();
            assert_eq!(additions.len(), 1);
            assert_eq!(names(additions[0]), [loaded]);
        }
    } else {
        assert_eq!(names(&requests[1].1), [search, loaded]);
    }
    assert_eq!(requests[1].1["tools"], requests[2].1["tools"]);
    for (request, name, id, output) in [
        (&requests[1].1, search, "search-id", "get_issue loaded"),
        (&requests[2].1, loaded, "read-id", "fixture result"),
    ] {
        let input = request["input"].as_array().unwrap();
        assert!(input.iter().any(|item| item["type"] == "function_call"
            && item["call_id"] == id
            && item["name"] == name));
        assert!(
            input
                .iter()
                .any(|item| item["type"] == "function_call_output"
                    && item["call_id"] == id
                    && item["output"] == output)
        );
    }
}

#[tokio::test]
async fn malformed_same_chunk_after_native_terminal_keeps_usage_without_reply() {
    let scope = ResponsesReplayScope {
        connection: "fixture".into(),
        endpoint: "https://fixture.invalid".into(),
        model: "fixture".into(),
    };
    for complete in [false, true] {
        let terminal = json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"function_call","id":"f","call_id":"c","name":"read_file","arguments":"{}"}],"usage":{"input_tokens":42,"output_tokens":19}}});
        let mut bytes = format!("data: {terminal}\n\n").into_bytes();
        if !complete {
            bytes.truncate(bytes.len() - 2);
        }
        bytes.extend_from_slice(b"data: \xff\n\n");
        let response = reqwest::Response::from(http::Response::new(bytes));
        let error = read_native_stream(
            response,
            scope.clone(),
            &mut super::super::IgnoreModelContent,
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
        assert_eq!(
            error.usage().copied(),
            complete.then(|| crate::TokenUsage::new(42, 19))
        );
    }
}
