use codebase_agent::*;
use serde_json::json;

#[test]
fn ordered_responses_state_is_retained_and_opaque_debug_is_redacted() {
    let value = json!({"responses": {
        "scope": {"connection":"offline", "endpoint":"https://example.invalid/responses", "model":"thinking-model"},
        "response_id":"response-1",
        "output":[
            {"type":"reasoning","id":"r1","summary":[],"encrypted_content":"opaque-secret"},
            {"type":"message","id":"m1","role":"assistant","phase":"commentary","status":"completed","content":[{"type":"output_text","text":"Reading","annotations":[]}]},
            {"type":"function_call","id":"f1","call_id":"a","name":"read_file","arguments":"{\"path\":\"main.rs\"}","status":"completed"},
            {"type":"reasoning","id":"r2","summary":[],"encrypted_content":"second-secret"},
            {"type":"function_call","id":"f2","call_id":"b","name":"read_file","arguments":"{\"path\":\"README.md\"}","status":"completed"}
        ]
    }});
    let state: AssistantState = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(serde_json::to_value(&state).unwrap(), value);
    assert!(!state.is_empty());
    assert!(!format!("{state:?}").contains("opaque-secret"));
    assert_eq!(
        serde_json::to_value(AssistantState::default()).unwrap(),
        json!({})
    );
}

fn scope() -> ResponsesReplayScope {
    ResponsesReplayScope {
        connection: "offline".to_owned(),
        endpoint: "https://example.invalid/responses".to_owned(),
        model: "thinking-model".to_owned(),
    }
}

#[test]
fn nullable_phase_and_empty_probability_metadata_preserve_native_final_and_replay() {
    let output = json!([{"type":"message","id":"m","role":"assistant","status":"completed","phase":null,"content":[{"type":"output_text","text":"answer","annotations":[],"logprobs":[]}]}]);
    let reply = accept_responses_reply(
        scope(),
        json!({"id":"reply","status":"completed","output":output}),
    )
    .unwrap();
    let (reply, state) = reply.into_assistant_parts();
    let ModelResponse::FinalText(content) = reply else {
        panic!("final answer")
    };
    assert_eq!(content, "answer");
    let history = [HistoryEntry::AssistantMessageWithState { content, state }];
    assert_eq!(
        replay_responses_history(&scope(), &history).unwrap(),
        output.as_array().unwrap().clone()
    );
}
fn native_reply() -> serde_json::Value {
    json!({"id":"response-1","status":"completed","output":[
        {"type":"reasoning","id":"r1","summary":[],"encrypted_content":"opaque-secret"},
        {"type":"message","id":"m1","role":"assistant","phase":"commentary","status":"completed","content":[{"type":"output_text","text":"Reading","annotations":[]}]},
        {"type":"function_call","id":"f1","call_id":"a","name":"read_file","namespace":"functions","arguments":"{\"path\":\"main.rs\",\"start_line\":1,\"end_line\":1}","status":"completed"},
        {"type":"reasoning","id":"r2","summary":[],"encrypted_content":"second-secret"},
        {"type":"function_call","id":"f2","call_id":"b","name":"read_file","arguments":"{\"path\":\"README.md\",\"start_line\":1,\"end_line\":1}","status":"completed"}
    ]})
}
struct Case(std::path::PathBuf);
impl Case {
    fn new() -> (Self, RepositoryBinding, JsonlThreadStore) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let root = std::env::temp_dir().join(format!(
            "responses-state-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let repository = root.join("repository");
        std::fs::create_dir_all(&repository).unwrap();
        std::fs::write(repository.join("main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(repository.join("README.md"), "read-only evidence\n").unwrap();
        let repository = RepositoryBinding::new(repository).unwrap();
        let store =
            JsonlThreadStore::create(root.join("thread.jsonl"), "responses-thread", &repository)
                .unwrap();
        (Self(root), repository, store)
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct OfflineModel {
    response: Option<ModelResponse>,
}
impl Model for OfflineModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        if let Some(response) = self.response.take() {
            return Ok(response);
        }
        let replay = replay_responses_history(&scope(), request.history())?;
        assert_eq!(&replay[1..6], native_reply()["output"].as_array().unwrap());
        assert_eq!(replay[6]["call_id"], "a");
        assert_eq!(replay[7]["call_id"], "b");
        assert!(replay[6]["output"].as_str().unwrap().contains("fn main"));
        assert!(
            replay[7]["output"]
                .as_str()
                .unwrap()
                .contains("read-only evidence")
        );
        accept_responses_reply(
            scope(),
            json!({"id":"response-2","status":"completed","output":[{"type":"message","id":"m2","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}]}),
        )
    }
}
fn limits() -> AgentLimits {
    AgentLimits::new(2, 1024 * 1024).unwrap()
}
fn identity() -> SessionIdentity {
    SessionIdentity::new("responses-thread", "offline-session").unwrap()
}

#[tokio::test]
async fn native_reply_real_tools_and_drop_reopen_replay_keep_order_and_scope() {
    let (case, repository, store) = Case::new();
    let mut agent = Agent::with_tool_executor(
        OfflineModel {
            response: Some(accept_responses_reply(scope(), native_reply()).unwrap()),
        },
        ToolRegistry::new(repository),
        limits(),
        identity(),
    )
    .with_thread_store(store)
    .unwrap();
    assert_eq!(
        agent.run_turn("read both").await.unwrap().content(),
        "answer"
    );
    assert!(!format!("{:?}", agent.trace_records()).contains("opaque-secret"));
    let (_, _, history) = agent.into_parts();
    let before = replay_responses_history(&scope(), history.entries()).unwrap();
    let entries = history.entries();
    let mut invalid = entries.to_vec();
    invalid.insert(3, entries[2].clone());
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "duplicate Output must fail"
    );
    let mut invalid = entries.to_vec();
    invalid.remove(3);
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "unfinished Call must fail"
    );
    let mut invalid = entries.to_vec();
    invalid.insert(2, HistoryEntry::UserMessage("crossed boundary".to_owned()));
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "user boundary before Outputs must fail"
    );
    let mut invalid = entries.to_vec();
    invalid.insert(2, entries[1].clone());
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "duplicate batch must fail"
    );
    let mut reopened = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert_eq!(
        before,
        replay_responses_history(&scope(), reopened.restored_history().entries()).unwrap()
    );
    let mut other = scope();
    other.model = "different-model".to_owned();
    assert!(replay_responses_history(&other, reopened.restored_history().entries()).is_err());
    assert!(
        ReasoningOptions::default()
            .validate_history(reopened.restored_history().entries(), true)
            .is_err()
    );
    let bytes = ModelRequest::new(
        String::new(),
        reopened.restored_history().entries().to_vec(),
        vec![],
    )
    .encoded_size_bytes();
    assert!(bytes > serde_json::to_vec(&native_reply()["output"]).unwrap().len());
    // Until S0b, an explicit whole-history checkpoint must fail closed too.
    assert!(reopened.compact("unsafe summary").is_err());
    assert!(
        !std::fs::read_to_string(case.0.join("thread.jsonl"))
            .unwrap()
            .contains("compaction_checkpoint")
    );
}

#[test]
fn invalid_native_terminal_duplicate_and_unknown_items_are_not_admitted() {
    for status in ["failed", "incomplete", "in_progress"] {
        let mut reply = native_reply();
        reply["status"] = json!(status);
        assert!(accept_responses_reply(scope(), reply).is_err());
    }
    let mut duplicate = native_reply();
    duplicate["output"][4]["call_id"] = json!("a");
    assert!(accept_responses_reply(scope(), duplicate).is_err());
    let mut unknown = native_reply();
    unknown["output"][3]["type"] = json!("future_state");
    assert!(accept_responses_reply(scope(), unknown).is_err());
    let mut foreign = native_reply();
    foreign["output"][2]["namespace"] = json!("foreign");
    assert!(
        accept_responses_reply(scope(), foreign).is_err(),
        "unknown namespace must not execute local same-named tools"
    );
}

#[test]
fn commentary_cannot_complete_a_turn_or_be_concatenated_into_the_final_answer() {
    let commentary = json!({"type":"message","id":"commentary","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"working","annotations":[]}]});
    assert!(
        accept_responses_reply(
            scope(),
            json!({"id":"r","status":"completed","output":[commentary.clone()]})
        )
        .is_err()
    );
    let final_message = json!({"type":"message","id":"final","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]});
    let (reply, _) = accept_responses_reply(
        scope(),
        json!({"id":"r","status":"completed","output":[commentary, final_message]}),
    )
    .unwrap()
    .into_assistant_parts();
    assert_eq!(reply, ModelResponse::final_text("answer"));
}

#[tokio::test]
async fn mismatched_state_executes_no_tools_and_persists_no_batch() {
    let (case, repository, store) = Case::new();
    let (_, state) = accept_responses_reply(scope(), native_reply())
        .unwrap()
        .into_assistant_parts();
    for intents in [
        vec![ToolCallIntent::new(
            ProviderCallId::new("a"),
            "read_file",
            "{}",
        )],
        vec![
            ToolCallIntent::new(ProviderCallId::new("a"), "read_file", "{}"),
            ToolCallIntent::new(ProviderCallId::new("b"), "read_file", "{}"),
        ],
    ] {
        let model = OfflineModel {
            response: Some(
                ModelResponse::tool_calls(intents)
                    .unwrap()
                    .with_state(state.clone()),
            ),
        };
        let mut agent = Agent::with_tool_executor(
            model,
            ToolRegistry::new(repository.clone()),
            limits(),
            identity(),
        );
        assert!(matches!(
            agent.run_turn("bad batch").await,
            Err(TurnError::Model { .. })
        ));
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::ToolStarted { .. }))
        );
        assert!(
            agent
                .into_parts()
                .2
                .entries()
                .iter()
                .all(|entry| !matches!(entry, HistoryEntry::FunctionCallBatch(_)))
        );
    }
    let model = OfflineModel {
        response: Some(ModelResponse::final_text("forged text").with_state(state)),
    };
    let mut agent =
        Agent::with_tool_executor(model, ToolRegistry::new(repository), limits(), identity())
            .with_thread_store(store)
            .unwrap();
    assert!(matches!(
        agent.run_turn("bad final").await,
        Err(TurnError::Model { .. })
    ));
    assert!(
        !std::fs::read_to_string(case.0.join("thread.jsonl"))
            .unwrap()
            .contains("opaque-secret")
    );
}

#[tokio::test]
async fn reasoning_only_state_cannot_complete_empty_final_through_raw_model_response() {
    let state = ResponsesReplyState::new(
        scope(),
        "r".to_owned(),
        vec![
            json!({"type":"reasoning","id":"reasoning","summary":[],"encrypted_content":"opaque"}),
        ],
    )
    .unwrap();
    let mut agent = Agent::new(
        OfflineModel {
            response: Some(ModelResponse::final_text("").with_state(AssistantState {
                responses: Some(state),
                ..AssistantState::default()
            })),
        },
        limits(),
        identity(),
    );
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::Model { .. })
    ));
}

#[tokio::test]
async fn nested_state_cannot_silently_discard_ordered_responses_facts_before_execution() {
    let (case, repository, store) = Case::new();
    let response = accept_responses_reply(scope(), native_reply())
        .unwrap()
        .with_state(AssistantState {
            text: Some("mask".to_owned()),
            ..AssistantState::default()
        });
    let mut agent = Agent::with_tool_executor(
        OfflineModel {
            response: Some(response),
        },
        ToolRegistry::new(repository),
        limits(),
        identity(),
    )
    .with_thread_store(store)
    .unwrap();
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::Model { .. })
    ));
    assert!(
        !agent
            .trace_records()
            .iter()
            .any(|record| matches!(record.event(), TraceEvent::ToolStarted { .. }))
    );
    assert!(
        !std::fs::read_to_string(case.0.join("thread.jsonl"))
            .unwrap()
            .contains("function_call_batch")
    );
}

#[tokio::test]
async fn recovery_rejects_snapshot_call_mismatch_and_unknown_native_fields() {
    let (case, repository, store) = Case::new();
    let mut agent = Agent::with_tool_executor(
        OfflineModel {
            response: Some(accept_responses_reply(scope(), native_reply()).unwrap()),
        },
        ToolRegistry::new(repository),
        limits(),
        identity(),
    )
    .with_thread_store(store)
    .unwrap();
    agent.run_turn("read both").await.unwrap();
    drop(agent);
    let path = case.0.join("thread.jsonl");
    let original = std::fs::read_to_string(&path).unwrap();
    for unknown in [false, true] {
        let changed: Vec<_> = original
            .lines()
            .map(|line| {
                let mut record: serde_json::Value = serde_json::from_str(line).unwrap();
                if record["event"] == "function_call_batch" {
                    let item = &mut record["assistant_state"]["responses"]["output"][2];
                    if unknown {
                        item["future_state"] = json!("cannot-ignore");
                    } else {
                        item["arguments"] = json!("{}");
                    }
                }
                record.to_string()
            })
            .collect();
        std::fs::write(&path, changed.join("\n") + "\n").unwrap();
        assert!(JsonlThreadStore::open(&path).is_err());
    }
}

struct NeverCompact;
impl Compactor for NeverCompact {
    async fn compact(&mut self, _request: &ModelRequest) -> Result<String, CompactionError> {
        panic!("opaque state must be rejected before compactor invocation")
    }
}

struct ResetModel {
    reply: Option<ModelResponse>,
}
impl Model for ResetModel {
    fn supports_new_context_compaction(&self) -> bool {
        true
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        if let Some(reply) = self.reply.take() {
            return Ok(reply);
        }
        assert_eq!(
            request.history(),
            &[HistoryEntry::CompactionSummary("local summary".to_owned())]
        );
        Ok(ModelResponse::final_text("continued"))
    }
}
struct SummaryModel;
impl Model for SummaryModel {
    fn supports_new_context_compaction(&self) -> bool {
        true
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let replay = replay_responses_history(&scope(), request.history())?;
        assert_eq!(&replay[1..6], native_reply()["output"].as_array().unwrap());
        assert_eq!(replay[6]["call_id"], "a");
        assert_eq!(replay[7]["call_id"], "b");
        assert_eq!(replay[8]["role"], "user");
        assert!(request.tools().is_empty());
        Ok(ModelResponse::final_text("local summary"))
    }
}
#[tokio::test]
async fn local_summary_explicitly_starts_new_context_and_continues_the_same_turn() {
    let (case, repository, store) = Case::new();
    let mut agent = Agent::with_tool_executor(
        ResetModel {
            reply: Some(accept_responses_reply(scope(), native_reply()).unwrap()),
        },
        ToolRegistry::new(repository),
        limits(),
        identity(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_auto_compactor(ModelCompactor::new(SummaryModel), 1)
    .unwrap();
    assert_eq!(
        agent.run_turn("read both").await.unwrap().content(),
        "continued"
    );
    drop(agent);
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert_eq!(
        recovered.restored_history().entries(),
        &[
            HistoryEntry::CompactionSummary("local summary".to_owned()),
            HistoryEntry::AssistantMessage("continued".to_owned())
        ]
    );
    let log = std::fs::read_to_string(case.0.join("thread.jsonl")).unwrap();
    assert!(log.contains("opaque-secret"));
    let checkpoint: serde_json::Value = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|record| record["event"] == "compaction_checkpoint")
        .unwrap();
    assert_eq!(checkpoint["model_context"], "new_context");
    assert_eq!(log.matches("function_call_output").count(), 2);
    assert_eq!(log.matches("turn_started").count(), 1);
}
#[tokio::test]
async fn automatic_threshold_preserves_native_state_and_writes_no_checkpoint() {
    let (case, repository, store) = Case::new();
    let mut agent = Agent::with_tool_executor(
        OfflineModel {
            response: Some(accept_responses_reply(scope(), native_reply()).unwrap()),
        },
        ToolRegistry::new(repository),
        limits(),
        identity(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_auto_compactor(NeverCompact, 1)
    .unwrap();
    assert!(matches!(
        agent.run_turn("read both").await,
        Err(TurnError::CompactionFailed { .. })
    ));
    drop(agent);
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    let replay =
        replay_responses_history(&scope(), recovered.restored_history().entries()).unwrap();
    assert_eq!(&replay[1..6], native_reply()["output"].as_array().unwrap());
    assert_eq!(replay.len(), 8);
    assert!(
        !std::fs::read_to_string(case.0.join("thread.jsonl"))
            .unwrap()
            .contains("compaction_checkpoint")
    );
}

struct RejectedNativeModel(serde_json::Value);
impl Model for RejectedNativeModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        accept_responses_reply(scope(), self.0.clone())
    }
}
#[tokio::test]
async fn invalid_terminal_and_duplicate_call_execute_zero_tools() {
    for duplicate in [false, true] {
        let (case, repository, store) = Case::new();
        let mut reply = native_reply();
        if duplicate {
            reply["output"][4]["call_id"] = json!("a");
        } else {
            reply["status"] = json!("incomplete");
        }
        let mut agent = Agent::with_tool_executor(
            RejectedNativeModel(reply),
            ToolRegistry::new(repository),
            limits(),
            identity(),
        )
        .with_thread_store(store)
        .unwrap();
        assert!(matches!(
            agent.run_turn("bad reply").await,
            Err(TurnError::Model { .. })
        ));
        assert!(
            !agent
                .trace_records()
                .iter()
                .any(|record| matches!(record.event(), TraceEvent::ToolStarted { .. }))
        );
        assert!(
            !std::fs::read_to_string(case.0.join("thread.jsonl"))
                .unwrap()
                .contains("function_call_batch")
        );
    }
}

#[tokio::test]
async fn existing_chat_custom_responses_and_openai_sdk_reject_before_network() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    let (_, state) = accept_responses_reply(scope(), json!({"id":"r","status":"completed","output":[{"type":"message","id":"m","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}]})).unwrap().into_assistant_parts();
    let request = ModelRequest::new(
        "instructions".to_owned(),
        vec![HistoryEntry::AssistantMessageWithState {
            content: "answer".to_owned(),
            state,
        }],
        vec![],
    );
    for protocol in [ModelProtocol::ChatCompletions, ModelProtocol::Responses] {
        let config = ConfiguredModelConfig::new(
            "frozen-model",
            &url,
            ModelAuth::None,
            std::time::Duration::from_millis(100),
            std::time::Duration::from_millis(100),
            100,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol);
        let mut model = ConfiguredModel::new(config);
        assert_eq!(
            model.sample(request.clone()).await.unwrap_err(),
            ModelError::new(
                ModelErrorKind::RequestRejected,
                "this backend cannot replay ordered Responses state; use an explicitly compatible backend or a new Thread"
            )
        );
        assert!(model.estimate_request_tokens(&request).is_none());
    }
    let config = ConfiguredModelConfig::new(
        "frozen-model",
        &url,
        ModelAuth::Bearer("synthetic-offline-key".to_owned()),
        std::time::Duration::from_millis(100),
        std::time::Duration::from_millis(100),
        100,
        json!({}),
    )
    .unwrap()
    .with_protocol(ModelProtocol::Responses);
    let mut model = ProductionModel::new(ProductionModelConfig::Sdk(
        SdkModelConfig::new(SdkProvider::OpenAI, config).unwrap(),
    ));
    assert_eq!(
        model.sample(request.clone()).await.unwrap_err(),
        ModelError::new(
            ModelErrorKind::RequestRejected,
            "this backend cannot replay ordered Responses state; use an explicitly compatible backend or a new Thread"
        )
    );
    assert!(model.estimate_request_tokens(&request).is_none());
    assert_eq!(
        listener.accept().unwrap_err().kind(),
        std::io::ErrorKind::WouldBlock
    );
}
