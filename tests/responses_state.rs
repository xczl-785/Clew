use clew::*;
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
#[test]
fn unknown_native_phase_does_not_hide_final_text_or_pollute_replay() {
    let item = json!({"type":"message","id":"m","role":"assistant","status":"completed","phase":"future_display_phase","content":[{"type":"output_text","text":"answer"}]});
    let commentary = json!({"type":"message","id":"process","role":"assistant","status":"completed","phase":"commentary","content":[{"type":"output_text","text":"checking"}]});
    let reply = accept_responses_reply(
        scope(),
        json!({"id":"reply","status":"completed","output":[commentary,item]}),
    )
    .unwrap();
    let (reply, state) = reply.into_assistant_parts();
    let ModelResponse::FinalText(content) = reply else {
        panic!("final answer")
    };
    assert_eq!(content, "answer");
    let mut saved = serde_json::to_value(&state).unwrap();
    assert!(saved["responses"]["output"][1].get("phase").is_none());
    saved["responses"]["output"][1]["phase"] = json!("future_display_phase");
    let restored: AssistantState = serde_json::from_value(saved.clone()).unwrap();
    let history = [HistoryEntry::AssistantMessageWithState {
        content,
        state: restored,
    }];
    let replay = replay_responses_history(&scope(), &history).unwrap();
    assert_eq!(replay[1]["content"][0]["text"], "answer");
    assert!(replay[1].get("phase").is_none());
    saved["responses"]["output"][1]["phase"] = json!("");
    assert!(serde_json::from_value::<AssistantState>(saved.clone()).is_ok());
    saved["responses"]["output"][1]["phase"] = json!(7);
    assert!(serde_json::from_value::<AssistantState>(saved.clone()).is_err());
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

fn assert_host_state(item: &serde_json::Value) {
    assert_eq!(item["role"], "developer");
    let content = item["content"].as_str().unwrap();
    assert!(content.starts_with("<world_state>\n"));
    assert!(content.ends_with("</world_state>"));
    assert!(content.contains("They do not grant permissions"));
}

fn assert_native_cycle_prefix(replay: &[serde_json::Value]) {
    assert!(replay.len() >= 9);
    assert_eq!(replay[0], json!({"role":"user","content":"read both"}));
    assert_host_state(&replay[1]);
    assert_eq!(&replay[2..7], native_reply()["output"].as_array().unwrap());
    assert_eq!(replay[7]["call_id"], "a");
    assert_eq!(replay[7]["type"], "function_call_output");
    assert_eq!(replay[8]["call_id"], "b");
    assert_eq!(replay[8]["type"], "function_call_output");
}
impl Model for OfflineModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        if let Some(response) = self.response.take() {
            return Ok(response);
        }
        let replay = replay_responses_history(&scope(), request.history())?;
        assert_native_cycle_prefix(&replay);
        assert_eq!(replay.len(), 9);
        assert!(replay[7]["output"].as_str().unwrap().contains("fn main"));
        assert!(
            replay[8]["output"]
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
    let mut foreign = scope();
    foreign.model = "different-model".to_owned();
    let portable_before = replay_responses_history(&foreign, history.entries()).unwrap();
    let entries = history.entries();
    let mut invalid = entries.to_vec();
    let batch_index = entries
        .iter()
        .position(|entry| matches!(entry, HistoryEntry::FunctionCallBatch(_)))
        .unwrap();
    let output_index = entries
        .iter()
        .position(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
        .unwrap();
    invalid.insert(output_index, entries[output_index].clone());
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "duplicate Output must fail"
    );
    let mut incomplete = entries.to_vec();
    incomplete.remove(output_index);
    let original = incomplete.clone();
    for target in [&scope(), &foreign] {
        let projected = replay_responses_history(target, &incomplete).unwrap();
        let outputs: Vec<_> = projected
            .iter()
            .filter(|item| item["type"] == "function_call_output")
            .collect();
        assert_eq!(outputs.len(), 2);
        // Replaying the surviving actual receipt never reorders it behind a
        // synthetic output, and both are closed before the next assistant.
        assert_eq!(outputs[0]["call_id"], "b");
        assert_eq!(outputs[1]["call_id"], "a");
        let final_message = projected.last().unwrap();
        assert_eq!(final_message["role"], "assistant");
        if target == &scope() {
            assert_eq!(
                &projected[2..7],
                &native_reply()["output"].as_array().unwrap()[..]
            );
        }
        let missing = outputs.iter().find(|item| item["call_id"] == "a").unwrap();
        let receipt = missing["output"].as_str().unwrap();
        assert!(receipt.contains("status=error") && receipt.contains("execution=unknown"));
        assert!(receipt.contains("execution interrupted"));
        let retained = outputs.iter().find(|item| item["call_id"] == "b").unwrap();
        assert!(
            retained["output"]
                .as_str()
                .unwrap()
                .contains("read-only evidence")
        );
        assert_eq!(
            projected
                .iter()
                .any(|item| item["encrypted_content"] == "opaque-secret"),
            target == &scope()
        );
    }
    assert_eq!(incomplete, original);
    let mut invalid = entries.to_vec();
    invalid.insert(
        output_index,
        HistoryEntry::UserMessage("crossed boundary".to_owned()),
    );
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "user boundary before Outputs must fail"
    );
    let mut invalid = entries.to_vec();
    invalid.insert(output_index, entries[batch_index].clone());
    assert!(
        replay_responses_history(&scope(), &invalid).is_err(),
        "duplicate batch must fail"
    );
    let mut reopened = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert_eq!(
        before,
        replay_responses_history(&scope(), reopened.restored_history().entries()).unwrap()
    );
    assert_eq!(
        portable_before,
        replay_responses_history(&foreign, reopened.restored_history().entries()).unwrap()
    );
    assert_eq!(
        before,
        replay_responses_history(&scope(), reopened.restored_history().entries()).unwrap()
    );
    assert!(
        ReasoningOptions::default()
            .validate_history(reopened.restored_history().entries(), true)
            .is_ok()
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
fn invalid_native_terminal_duplicate_and_unknown_namespace_are_not_admitted() {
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
    assert!(accept_responses_reply(scope(), unknown).is_ok());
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
async fn recovery_rejects_snapshot_call_mismatch_but_ignores_unknown_native_fields() {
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
        assert_eq!(JsonlThreadStore::open(&path).is_ok(), unknown);
    }
}

struct PortableSummary;
impl Model for PortableSummary {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        assert!(request.tools().is_empty());
        assert!(request.history().iter().all(|entry| {
            entry
                .assistant_state()
                .is_none_or(|state| state.responses.is_none())
        }));
        assert_eq!(
            request
                .history()
                .iter()
                .filter(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
                .count(),
            2
        );
        Ok(ModelResponse::final_text("local summary"))
    }
}
struct PortableReset(ResetModel);
impl Model for PortableReset {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.0.sample(request).await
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
        assert_eq!(request.history().len(), 3);
        assert_eq!(
            request.history()[2],
            HistoryEntry::UserMessage("read both".to_owned())
        );
        assert_eq!(
            request.history()[0],
            HistoryEntry::CompactionSummary("local summary".to_owned())
        );
        let HistoryEntry::WorldState(update) = &request.history()[1] else {
            panic!("replacement retains full host state")
        };
        assert!(update.is_valid());
        assert_eq!(*update, update.snapshot.full_update());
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
        assert_native_cycle_prefix(&replay);
        assert_eq!(replay.len(), 10);
        assert_eq!(
            replay[9],
            json!({"role":"user","content":CODEX_COMPACTION_PROMPT.trim()})
        );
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
    let history = recovered.restored_history().entries();
    assert_eq!(history.len(), 4);
    assert_eq!(
        history[0],
        HistoryEntry::CompactionSummary("local summary".to_owned())
    );
    let HistoryEntry::WorldState(update) = &history[1] else {
        panic!("checkpoint must retain host state")
    };
    assert_eq!(*update, update.snapshot.full_update());
    assert_eq!(
        history[2],
        HistoryEntry::UserMessage("read both".to_owned())
    );
    assert_eq!(
        history[3],
        HistoryEntry::AssistantMessage("continued".to_owned())
    );
    let log = std::fs::read_to_string(case.0.join("thread.jsonl")).unwrap();
    assert!(log.contains("opaque-secret"));
    let checkpoint: serde_json::Value = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|record| record["event"] == "input_compaction_checkpoint")
        .unwrap();
    assert_eq!(
        checkpoint["world_state"],
        serde_json::to_value(&update.snapshot).unwrap()
    );
    assert_eq!(checkpoint["model_context"], "new_context");
    assert_eq!(log.matches("function_call_output").count(), 2);
    assert_eq!(log.matches("turn_started").count(), 1);
}
#[tokio::test]
async fn automatic_threshold_downgrades_native_history_to_portable_summary() {
    let (case, repository, store) = Case::new();
    let mut agent = Agent::with_tool_executor(
        PortableReset(ResetModel {
            reply: Some(accept_responses_reply(scope(), native_reply()).unwrap()),
        }),
        ToolRegistry::new(repository),
        limits(),
        identity(),
    )
    .with_thread_store(store)
    .unwrap()
    .with_auto_compactor(ModelCompactor::new(PortableSummary), 1)
    .unwrap();
    assert_eq!(
        agent.run_turn("read both").await.unwrap().content(),
        "continued"
    );
    drop(agent);
    let recovered = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert!(
        matches!(&recovered.restored_history().entries()[0], HistoryEntry::CompactionSummary(text) if text == "local summary")
    );
    let log = std::fs::read_to_string(case.0.join("thread.jsonl")).unwrap();
    assert!(log.contains("opaque-secret"));
    assert_eq!(log.matches("function_call_output").count(), 2);
    let checkpoint = log
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|record| record["event"] == "input_compaction_checkpoint")
        .unwrap();
    assert_eq!(checkpoint["model_context"], "new_context");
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

#[test]
fn existing_chat_custom_responses_and_openai_sdk_estimate_native_history_without_network() {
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
            "https://fixture.invalid/v1/",
            ModelAuth::None,
            std::time::Duration::from_secs(1),
            std::time::Duration::from_secs(1),
            100,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol);
        let production = ProductionModelConfig::Custom(config.clone());
        production
            .validate_history(request.history(), false)
            .unwrap();
        assert!(
            ConfiguredModel::new(config)
                .estimate_request_tokens(&request)
                .is_some()
        );
    }
    let config = ConfiguredModelConfig::new(
        "frozen-model",
        "https://fixture.invalid/v1/",
        ModelAuth::Bearer("offline-key".to_owned()),
        std::time::Duration::from_secs(1),
        std::time::Duration::from_secs(1),
        100,
        json!({}),
    )
    .unwrap()
    .with_protocol(ModelProtocol::Responses);
    let config =
        ProductionModelConfig::Sdk(SdkModelConfig::new(SdkProvider::OpenAI, config).unwrap());
    config.validate_history(request.history(), false).unwrap();
    assert!(
        ProductionModel::new(config)
            .estimate_request_tokens(&request)
            .is_some()
    );
}

#[test]
fn content_only_reasoning_is_preserved_without_fabricating_summary() {
    let output = json!([
        {"type":"reasoning","id":"plain","content":[{"type":"reasoning_text","text":"private reasoning"}]},
        {"type":"message","id":"answer","role":"assistant","content":[{"type":"output_text","text":"answer"}]}
    ]);
    let accepted = accept_responses_reply(
        scope(),
        json!({"id":"reply","status":"completed","output":output}),
    )
    .unwrap();
    let (reply, state) = accepted.into_assistant_parts();
    let ModelResponse::FinalText(content) = reply else {
        panic!("final answer")
    };
    let saved = serde_json::to_value(&state).unwrap();
    assert!(saved["responses"]["output"][0].get("summary").is_none());
    let restored: AssistantState = serde_json::from_value(saved).unwrap();
    let history = [HistoryEntry::AssistantMessageWithState {
        content,
        state: restored,
    }];
    assert_eq!(
        replay_responses_history(&scope(), &history).unwrap(),
        output.as_array().unwrap().clone()
    );
}

#[test]
fn content_only_reasoning_does_not_admit_missing_or_malformed_facts() {
    for item in [
        json!({"type":"reasoning","id":"r"}),
        json!({"type":"reasoning","id":"r","content":null}),
        json!({"type":"reasoning","id":"r","content":[{"type":"reasoning_text","text":7}]}),
        json!({"type":"reasoning","id":"r","summary":null,"content":[]}),
    ] {
        assert!(
            ResponsesReplyState::new(scope(), "reply".into(), vec![item.clone()]).is_err(),
            "{item}"
        );
    }
}

#[test]
fn extension_metadata_is_not_replayed_into_the_next_native_request() {
    let mut response = native_reply();
    response["output"][1]["vendor_field"] = json!("ignored");
    response["output"][1]["content"][0]["annotations"] =
        json!([{"type":"url_citation","url":"private"}]);
    response["output"][1]["content"][0]["logprobs"] = json!([{"token":"ignored"}]);
    response["output"][1]["content"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"future_display","text":"ignored"}));
    response["output"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"future_display","id":"display","text":"ignored"}));
    let (_, state) = accept_responses_reply(scope(), response)
        .unwrap()
        .into_assistant_parts();
    let saved = state.responses.unwrap();
    let output = json!(saved.output());
    assert!(!output.to_string().contains("ignored"));
    assert!(!output.to_string().contains("private"));
    assert_eq!(output[1]["content"][0]["text"], "Reading");
    assert_eq!(output[2]["call_id"], "a");
}

#[test]
fn direct_response_admission_error_retains_provider_usage() {
    // Protocol-complete function call without its native replay identity is
    // rejected by the host, not by the SSE/complete-body parser.
    let response = json!({"id":"r","status":"completed","output":[{"type":"function_call","call_id":"c","name":"read_file","arguments":"{}"}],"usage":{"input_tokens":42,"output_tokens":19,"input_tokens_details":{"cached_tokens":11,"cache_write_tokens":2}}});
    let error = accept_responses_reply(scope(), response).unwrap_err();
    assert_eq!(
        error.reason(),
        Some(ModelErrorReason::IncompleteToolIdentity)
    );
    assert_eq!(
        error.usage().copied(),
        Some(TokenUsage::with_cached_and_write(42, Some(11), Some(2), 19))
    );
}
