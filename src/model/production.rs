//! Production model choice. Legacy SDK configuration uses the fixed-provider raw stream adapter.
#[cfg(test)]
#[path = "production_chat_provider_tests.rs"]
mod chat_provider_tests;
#[cfg(test)]
#[path = "production_deepseek_tests.rs"]
mod deepseek_tests;
#[cfg(test)]
#[path = "production_go_tests.rs"]
mod go_tests;
#[cfg(test)]
#[path = "production_kimi_tests.rs"]
mod kimi_tests;
#[cfg(test)]
#[path = "production_mcp_image_tests.rs"]
mod mcp_image_tests;
#[cfg(test)]
#[path = "production_mimo_tests.rs"]
mod mimo_tests;
#[cfg(test)]
#[path = "production_user_image_tests.rs"]
pub(super) mod user_image_tests;
#[cfg(test)]
mod tests {
    use super::super::configured::wire_tests::{mock, mock_sse_sequence, sse};
    use super::*;
    use crate::{
        CallId, Compactor, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry,
        ModelCompactor, ModelErrorKind, ProviderCallId, ToolSpec,
    };
    use std::time::Duration;

    #[test]
    fn prepared_and_running_capabilities_agree_across_protocols_and_connections() {
        use super::super::{ImageInputFormats, ReasoningEncoding};
        use ModelProtocol::*;
        let transport = |id: &str, base: &str, protocol, formats| {
            ConfiguredModelConfig::new(
                id,
                base,
                ModelAuth::Bearer("not-a-real-secret".into()),
                Duration::from_secs(1),
                Duration::from_secs(2),
                512,
                json!({}),
            )
            .unwrap()
            .with_protocol(protocol)
            .with_image_input(formats)
        };
        let sdk = |provider: SdkProvider, model, base, protocol, formats| {
            ProductionModelConfig::Sdk(
                SdkModelConfig::new(provider, transport(model, base, protocol, formats)).unwrap(),
            )
        };
        let vision = Some(ImageInputFormats {
            png: true,
            jpeg: true,
        });
        let denied = Some(ImageInputFormats::default());
        let openai = SdkProvider::OpenAI;
        let custom = |protocol| {
            ProductionModelConfig::Custom(
                transport("fixture-custom", "http://127.0.0.1:1/v1", protocol, denied)
                    .with_tool_image_input(true)
                    .with_additional_tools(true),
            )
        };
        let gemini = ProductionModelConfig::Gemini(
            super::super::GeminiProviderConfig::developer(
                "fixture-google",
                "gemini-3.8-flash",
                "no-real-key".to_owned(),
                Duration::from_secs(1),
                Duration::from_secs(2),
                512,
            )
            .unwrap()
            .with_image_input(denied),
        );
        for (config, roles, encoding) in [
            (
                sdk(openai, "gpt-6.2-sol", openai.endpoint(), Responses, None),
                (true, true, true, false),
                ReasoningEncoding::ResponsesEffort,
            ),
            (
                sdk(
                    openai,
                    "gpt-6.2-sol",
                    "https://proxy.example/v1",
                    Responses,
                    denied,
                ),
                (false, false, false, false),
                ReasoningEncoding::ResponsesEffort,
            ),
            (
                sdk(openai, "unknown-id", openai.endpoint(), Responses, None),
                (false, false, false, false),
                ReasoningEncoding::ResponsesEffort,
            ),
            (
                sdk(
                    SdkProvider::DeepSeek,
                    "deepseek-v4-pro",
                    SdkProvider::DeepSeek.endpoint(),
                    ChatCompletions,
                    vision,
                ),
                (true, false, false, false),
                ReasoningEncoding::ChatDialect,
            ),
            (
                custom(Responses),
                (false, true, true, false),
                ReasoningEncoding::ResponsesEffort,
            ),
            (
                custom(ChatCompletions),
                (false, false, false, true),
                ReasoningEncoding::ChatDialect,
            ),
            (
                gemini,
                (false, true, false, false),
                ReasoningEncoding::GeminiThinking,
            ),
        ] {
            let prepared = config.capabilities();
            let running = ProductionModel::new(config).capabilities();
            assert_eq!(prepared, running);
            assert_eq!(
                (
                    running.user_images,
                    running.tool_images,
                    running.incremental_tool_declarations,
                    running.mcp_tool_dispatch
                ),
                roles
            );
            assert_eq!(running.reasoning_encoding, encoding);
        }
    }

    #[tokio::test]
    async fn openai_responses_failures_log_stage_terminal_reason_and_safe_debug_details() {
        use std::sync::{Arc, Mutex};
        #[derive(Clone, Default)]
        struct Capture(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        for (event, expected_stage, expected_reason) in [
            (
                json!({"type":"response.incomplete","response":{"id":"private-id","status":"incomplete","max_output_tokens":8192,"incomplete_details":{"reason":"max_output_tokens"},"usage":{"output_tokens":8192,"output_tokens_details":{"reasoning_tokens":8000}},"output":[],"private":"PRIVATE"}}),
                "stream_event",
                "max_output_tokens",
            ),
            (
                json!({"type":"response.failed","response":{"error":{"code":"server_error","type":"internal_error","message":"PRIVATE"}}}),
                "stream_event",
                "server_error",
            ),
            (
                json!({"type":"response.created","response":{"id":"private-id"}}),
                "stream_finish",
                "Responses stream ended without response.completed",
            ),
        ] {
            let output = Capture::default();
            let writer = output.clone();
            let subscriber = tracing_subscriber::fmt()
                .without_time()
                .with_ansi(false)
                .with_max_level(tracing::Level::DEBUG)
                .with_writer(move || writer.clone())
                .finish();
            let dispatch = tracing::Dispatch::new(subscriber);
            let _guard = tracing::dispatcher::set_default(&dispatch);
            let (url, worker) = mock(sse(event.clone()), 200);
            let mut frozen = config(SdkProvider::OpenAI, url);
            if let ProductionModelConfig::Sdk(config) = &mut frozen {
                config.transport.reasoning.policy = super::super::ReasoningPolicy::ServiceDefault;
                config.transport.max_output_tokens = 8192;
            }
            assert!(
                ProductionModel::new(frozen)
                    .sample(request())
                    .await
                    .is_err()
            );
            worker.join().unwrap();
            let logged = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
            let expected_event = if event["type"] == "response.incomplete" {
                assert!(logged.contains("output_limit_reached"), "{logged}");
                assert!(!logged.contains("responses_protocol_failure"), "{logged}");
                "responses_terminal"
            } else if matches!(event["type"].as_str(), Some("response.failed" | "error")) {
                "responses_service_failure"
            } else {
                "responses_protocol_failure"
            };
            assert!(logged.contains(expected_event), "{logged}");
            assert!(logged.contains(expected_stage), "{logged}");
            assert!(logged.contains(expected_reason), "{logged}");
            assert!(
                !logged.contains("PRIVATE")
                    && !logged.contains("private_secret")
                    && !logged.contains("private-id"),
                "{logged}"
            );
            if event["type"] == "response.incomplete" {
                assert!(
                    logged.contains("output_tokens=8192")
                        && logged.contains("reasoning_tokens=8000"),
                    "{logged}"
                );
            }
        }
    }

    #[tokio::test]
    async fn sdk_responses_run_repository_tools_persist_and_replay_a_fresh_session() {
        use crate::{
            Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, SessionIdentity, ToolRegistry,
        };
        for provider in [SdkProvider::OpenAI, SdkProvider::OpenCodeGo] {
            let unique = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "codebase-openai-sdk-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(root.join("repository")).unwrap();
            std::fs::write(root.join("repository/main.rs"), "fn main() {}\n").unwrap();
            let binding = RepositoryBinding::new(root.join("repository")).unwrap();
            let log = root.join("thread.jsonl");
            let (url, worker) = mock_sse_sequence(vec![
                reasoning_done_events(
                    responses_complete(json!([
                        {"type":"reasoning","summary":[],"encrypted_content":"persisted-opaque"},
                        {"type":"message","role":"assistant","content":[{"type":"output_text","text":"reading the source"}]},
                        {"type":"function_call","status":"completed","call_id":"wire-read","name":"read_file","arguments":"{\"path\":\"main.rs\",\"start_line\":1,\"end_line\":1}"}
                    ])),
                    "persisted-stream-opaque",
                ),
                reply_events(responses_complete(
                    json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"main.rs:1 contains main"}]}]),
                )),
                reply_events(responses_complete(
                    json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"recovered answer"}]}]),
                )),
            ]);
            let mut frozen = config(provider, url);
            if let ProductionModelConfig::Sdk(config) = &mut frozen {
                config.transport.reasoning.policy = super::super::ReasoningPolicy::ServiceDefault;
            }
            let mut agent = Agent::with_tool_executor(
                ProductionModel::new(frozen.clone()),
                ToolRegistry::new(binding.clone()),
                AgentLimits::new(1, 1024 * 1024).unwrap(),
                SessionIdentity::new("sdk-thread", "first-session").unwrap(),
            )
            .with_thread_store(JsonlThreadStore::create(&log, "sdk-thread", &binding).unwrap())
            .unwrap();
            agent.run_turn("read main.rs").await.unwrap();
            drop(agent);
            let mut restored = Agent::with_tool_executor(
                ProductionModel::new(frozen.clone()),
                ToolRegistry::new(binding),
                AgentLimits::new(1, 1024 * 1024).unwrap(),
                SessionIdentity::new("sdk-thread", "second-session").unwrap(),
            )
            .with_thread_store(JsonlThreadStore::open(&log).unwrap())
            .unwrap();
            restored.run_turn("continue").await.unwrap();
            drop(restored);
            let requests = worker.join().unwrap();
            assert_eq!(requests.len(), 3);
            for (headers, body) in &requests {
                if provider == SdkProvider::OpenCodeGo {
                    assert!(headers.starts_with("POST /custom/v1/openai/v1/responses "));
                    assert!(
                        headers
                            .to_ascii_lowercase()
                            .contains("x-opencode-session: sdk-thread")
                    );
                    assert!(body.get("prompt_cache_key").is_none());
                }

                assert_eq!(body["store"], false);
                assert!(body.get("reasoning").is_none());
                assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
                assert!(body.get("previous_response_id").is_none());
                assert_eq!(body["tools"].as_array().unwrap().len(), 4);
            }
            for (_, body) in &requests[1..] {
                let input = body["input"].as_array().unwrap();
                assert!(
                    input
                        .iter()
                        .any(|item| item["encrypted_content"] == "persisted-stream-opaque")
                );
                assert!(
                    input
                        .iter()
                        .any(|item| item["type"] == "function_call"
                            && item["call_id"] == "wire-read")
                );
                assert!(
                    input
                        .iter()
                        .any(|item| item["type"] == "function_call_output"
                            && item["call_id"] == "wire-read"
                            && item["output"].as_str().unwrap().contains("fn main()"))
                );
                assert!(input.iter().any(|item| item["role"] == "assistant"
                    && item["content"][0]["text"] == "reading the source"));
            }
            let persisted = std::fs::read_to_string(&log).unwrap();
            assert!(!persisted.contains("sdk-fake-frozen-key"));
            assert!(persisted.contains("wire-read"));
            assert!(persisted.contains("persisted-stream-opaque"));
            assert!(!persisted.contains("persisted-opaque"));
            assert_eq!(
                std::fs::read_to_string(root.join("repository/main.rs")).unwrap(),
                "fn main() {}\n"
            );
            std::fs::remove_dir_all(&root).unwrap();
            let (url, worker) = mock_reply(responses_complete(json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"compact summary"}]}])).to_string(), 200);
            assert_eq!(
                ModelCompactor::new(ProductionModel::new(config(provider, url)))
                    .compact(&request().with_conversation_thread_id(Some("sdk-thread".into())))
                    .await
                    .unwrap(),
                "compact summary"
            );
            let (_, compact) = worker.join().unwrap();
            assert!(
                compact
                    .get("tools")
                    .is_none_or(|tools| tools.as_array().unwrap().is_empty())
            );
            assert_eq!(compact["reasoning"]["effort"], "none");
        }
    }

    // Existing complete-reply admission fixtures are encoded as terminal SSE facts.
    // Fragmented/pre-terminal behavior has separate raw-event tests below.
    fn reply_events(body: Value) -> String {
        if body.get("choices").is_none() {
            return sse(json!({"type":"response.completed","response":body}));
        }
        let mut choices = body["choices"].as_array().unwrap().clone();
        for choice in &mut choices {
            let mut delta = choice
                .as_object_mut()
                .unwrap()
                .remove("message")
                .unwrap_or(Value::Null);
            if let Some(calls) = delta.get_mut("tool_calls").and_then(Value::as_array_mut) {
                for (index, call) in calls.iter_mut().enumerate() {
                    call["index"] = json!(index);
                }
            }
            choice["delta"] = delta;
        }
        sse(json!({"choices":choices,"usage":body["usage"]})) + "data: [DONE]\n\n"
    }
    fn reasoning_done_events(body: Value, ciphertext: &str) -> String {
        let mut events = String::new();
        for (index, item) in body["output"].as_array().unwrap().iter().enumerate() {
            if item["type"] == "reasoning" {
                let mut done = item.clone();
                done["encrypted_content"] = json!(ciphertext);
                events.push_str(&sse(
                    json!({"type":"response.output_item.done","output_index":index,"item":done}),
                ));
            }
        }
        events + &reply_events(body)
    }
    fn mock_reply(body: String, status: u16) -> (String, std::thread::JoinHandle<(String, Value)>) {
        mock(
            if status == 200 {
                reply_events(serde_json::from_str(&body).unwrap())
            } else {
                body
            },
            status,
        )
    }
    fn responses_complete(mut output: Value) -> Value {
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(1);
        let response_id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        for (index, item) in output.as_array_mut().unwrap().iter_mut().enumerate() {
            if item.get("id").is_none() {
                item["id"] = json!(format!("item-{response_id}-{index}"));
            }
        }
        json!({"id":format!("resp-test-{response_id}"),"model":"gpt-5.4","status":"completed","output":output,"usage":{"input_tokens":123,"output_tokens":11}})
    }

    #[tokio::test]
    async fn api_and_custom_responses_round_trip_preserves_encrypted_state_and_cache_affinity() {
        for custom in [false, true] {
            let first = json!({"id":"resp-native-1","status":"completed","output":[
            {"type":"reasoning","id":"rs-1","summary":[],"encrypted_content":"terminal-opaque-state"},
            {"type":"function_call","id":"fc-1","call_id":"native-call","name":"read_file","arguments":"{}","status":"completed"}
        ],"usage":{"input_tokens":100,"output_tokens":20,"input_tokens_details":{"cached_tokens":50,"cache_write_tokens":10}}});
            let second = json!({"id":"resp-native-2","status":"completed","output":[
                {"type":"message","id":"msg-2","role":"assistant","content":[{"type":"output_text","text":"done","annotations":[]}]}
            ]});
            let summary = json!({"id":"resp-native-3","status":"completed","output":[
                {"type":"reasoning","id":"rs-3","summary":[],"encrypted_content":"compact-state"},
                {"type":"message","id":"msg-3","role":"assistant","content":[{"type":"output_text","text":"summary","annotations":[]}]}
            ]});
            let (url, worker) = mock_sse_sequence(vec![
                reasoning_done_events(first, "opaque-state"),
                reply_events(second),
                reasoning_done_events(summary, "compact-stream-state"),
            ]);
            let transport = ConfiguredModelConfig::new(
                "gpt-6.1-sol",
                url,
                ModelAuth::Bearer("fake-api-key".into()),
                Duration::from_secs(2),
                Duration::from_secs(2),
                1024,
                json!({}),
            )
            .unwrap()
            .with_protocol(super::super::ModelProtocol::Responses)
            .with_reasoning(super::super::ReasoningOptions {
                dialect: None,
                policy: super::super::ReasoningPolicy::Enabled {
                    effort: Some("high".into()),
                },
            })
            .unwrap();
            let scope = transport.responses_scope();
            assert!(!format!("{scope:?}").contains("fake-api-key"));
            let mut rotated = transport.clone();
            rotated.auth = ModelAuth::Bearer("another-fake-key".into());
            assert_ne!(scope, rotated.responses_scope());
            let frozen = if custom {
                ProductionModelConfig::Custom(transport)
            } else {
                ProductionModelConfig::Sdk(
                    SdkModelConfig::new(SdkProvider::OpenAI, transport).unwrap(),
                )
            };
            let mut model = ProductionModel::new(frozen.clone());
            let request = ModelRequest::new(
                "system".into(),
                vec![HistoryEntry::UserMessage("inspect".into())],
                Vec::new(),
            )
            .with_cache_root_thread_id(Some("root-thread".into()));
            let sample = model.sample_with_usage(request.clone()).await.unwrap();
            assert_eq!(sample.usage.unwrap().cached_input_tokens(), Some(50));
            let (reply, state) = sample.into_parts().0.into_assistant_parts();
            assert!(matches!(reply, ModelResponse::ToolCalls(_)));
            let history = vec![
                HistoryEntry::UserMessage("inspect".into()),
                HistoryEntry::FunctionCallBatch(
                    FunctionCallBatch::new(vec![FunctionCall::new(
                        CallId::new(1),
                        ProviderCallId::new("native-call"),
                        "read_file",
                        "{}",
                    )])
                    .with_state(state),
                ),
                HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                    CallId::new(1),
                    "source",
                )),
            ];
            model
                .sample(
                    ModelRequest::new("system".into(), history, Vec::new())
                        .with_cache_root_thread_id(Some("root-thread".into())),
                )
                .await
                .unwrap();
            assert_eq!(
                ModelCompactor::new(ProductionModel::new(frozen))
                    .compact(&request)
                    .await
                    .unwrap(),
                "summary"
            );
            let requests = worker.join().unwrap();
            for (_, body) in &requests {
                assert_eq!(body["reasoning"]["effort"], "high");
                assert_eq!(body["include"], json!(["reasoning.encrypted_content"]));
                assert_eq!(body["prompt_cache_key"], "root-thread");
                assert_eq!(body["store"], false);
            }
            assert!(
                requests[1].1["input"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|item| item["encrypted_content"] == "opaque-state")
            );
        }
    }

    #[tokio::test]
    async fn openai_sdk_preserves_tool_batches_wire_ids_usage_and_stateless_budget() {
        let output = json!([
            {"type":"function_call","status":"completed","call_id":"first","name":"read_file","arguments":"{\"path\":\"main.rs\"}"},
            {"type":"function_call","status":"completed","call_id":"second","name":"list_files","arguments":"{}"}
        ]);
        let (url, worker) = mock_reply(responses_complete(output).to_string(), 200);
        let frozen = config(SdkProvider::OpenAI, url);
        assert_eq!(frozen.protocol(), ModelProtocol::Responses);
        assert!(!format!("{frozen:?}").contains("sdk-fake-frozen-key"));
        let (response, usage) = ProductionModel::new(frozen)
            .sample_with_usage(request())
            .await
            .unwrap()
            .into_parts();
        let ModelResponse::ToolCalls(batch) = response else {
            panic!("complete tools")
        };
        assert_eq!(batch.len(), 2);
        assert_eq!(batch.intents()[1].provider_call_id().as_str(), "second");
        assert_eq!(usage.unwrap().input_tokens(), 123);
        let (headers, body) = worker.join().unwrap();
        assert!(headers.starts_with("POST /custom/v1/responses HTTP/1.1"));
        assert!(
            headers
                .to_lowercase()
                .contains("authorization: bearer sdk-fake-frozen-key")
        );
        assert_eq!(body["store"], false);
        assert_eq!(body["stream"], true);
        assert_eq!(body["max_output_tokens"], 512);
        assert_eq!(body["reasoning"]["effort"], "none");
        assert_eq!(body["instructions"], "instructions");
        assert_eq!(body["tools"][0]["type"], "function");
        assert_eq!(body["tools"][0]["name"], "read_file");
        assert!(body["thinking"].is_null());
        assert!(
            body["input"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["type"] == "function_call_output"
                    && item["call_id"] == "previous-provider-id")
        );
    }

    #[tokio::test]
    async fn openai_sdk_non_reasoning_model_omits_reasoning_parameters() {
        let (url, worker) = mock_reply(responses_complete(json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]}])).to_string(), 200);
        let ProductionModelConfig::Sdk(mut config) = config(SdkProvider::OpenAI, url) else {
            panic!()
        };
        config.transport.model_name = "gpt-4.1".to_owned();
        assert_eq!(
            ProductionModel::new(ProductionModelConfig::Sdk(config))
                .sample(request())
                .await
                .unwrap(),
            ModelResponse::final_text("answer")
        );
        let (_, body) = worker.join().unwrap();
        assert!(body.get("reasoning").is_none());
        assert!(body.get("reasoning_effort").is_none());
    }

    #[tokio::test]
    async fn explicit_refusals_in_both_sdk_protocols_reject_without_leaking_content() {
        let refusal = "private refusal";
        let responses = responses_complete(
            json!([{"type":"message","role":"assistant","content":[{"type":"refusal","refusal":refusal}]}]),
        );
        let chat = sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","refusal":refusal},"finish_reason":"stop"}]}),
        ) + "data: [DONE]\n\n";
        for (provider, (url, worker)) in [
            (SdkProvider::OpenAI, mock_reply(responses.to_string(), 200)),
            (SdkProvider::DeepSeek, mock(chat, 200)),
        ] {
            let error = ProductionModel::new(config(provider, url))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), ModelErrorKind::RequestRejected);
            assert!(!format!("{error:?}").contains(refusal));
            worker.join().unwrap();
        }
    }

    #[tokio::test]
    async fn openai_sdk_rejects_incomplete_unknown_and_opaque_output_atomically() {
        for output in [
            json!([{"type":"function_call","call_id":"call","name":"read_file","arguments":"{}","status":"in_progress"}]),
            json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"answer"}]},{"type":"reasoning","encrypted_content":"private-state","summary":[]}]),
            json!([{"type":"web_search_call"}]),
        ] {
            let (url, worker) = mock_reply(responses_complete(output).to_string(), 200);
            let error = ProductionModel::new(config(SdkProvider::OpenAI, url))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
            assert!(!format!("{error:?}").contains("private-state"));
            worker.join().unwrap();
        }
        for status in ["incomplete", "failed", "in_progress"] {
            let mut body = responses_complete(json!([]));
            body["status"] = json!(status);
            let (url, worker) = mock_reply(body.to_string(), 200);
            assert!(
                ProductionModel::new(config(SdkProvider::OpenAI, url))
                    .sample(request())
                    .await
                    .is_err()
            );
            worker.join().unwrap();
        }
        let (url, worker) = mock_reply(json!({"error":{"message":"private-key"}}).to_string(), 401);
        let error = ProductionModel::new(config(SdkProvider::OpenAI, url))
            .sample(request())
            .await
            .unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::Authentication);
        assert_eq!(
            error.facts(),
            Some(crate::ModelFailureFacts::HttpStatus(401))
        );
        assert!(!format!("{error:?}").contains("private-key"));
        worker.join().unwrap();
    }

    #[tokio::test]
    async fn sdk_reasoning_effort_state_replay_and_compactor_use_one_frozen_policy() {
        for (provider, effort) in [
            (SdkProvider::DeepSeek, Some("low")),
            (SdkProvider::DeepSeek, Some("high")),
            (SdkProvider::DeepSeek, Some("max")),
            (SdkProvider::MimoApi, None),
            (SdkProvider::MimoTokenPlan, None),
        ] {
            let response = complete(
                json!({"role":"assistant","content":"answer","reasoning_content":"new captured state"}),
                json!("stop"),
            );
            let (url, worker) = mock_reply(response.to_string(), 200);
            let ProductionModelConfig::Sdk(mut config) = config(provider, url) else {
                panic!()
            };
            config.transport = config
                .transport
                .with_reasoning(super::super::ReasoningOptions {
                    dialect: provider.reasoning_dialect(),
                    policy: super::super::ReasoningPolicy::Enabled {
                        effort: effort.map(str::to_owned),
                    },
                })
                .unwrap();
            let original = request();
            let history = original
                .history()
                .iter()
                .cloned()
                .map(|entry| match entry {
                    HistoryEntry::FunctionCallBatch(batch) => {
                        HistoryEntry::FunctionCallBatch(batch.with_state(crate::AssistantState {
                            reasoning: Some(crate::ReasoningState {
                                dialect: provider.reasoning_dialect().unwrap(),
                                content: "previous-state".to_owned(),
                            }),
                            text: None,
                            responses: None,
                            gemini: None,
                            anthropic: None,
                            chat: None,
                            process_messages: Vec::new(),
                        }))
                    }
                    entry => entry,
                })
                .collect();
            let request = ModelRequest::new(
                original.instructions().to_owned(),
                history,
                original.tools().to_vec(),
            );
            let frozen = ProductionModelConfig::Sdk(config);
            let sample = ProductionModel::new(frozen.clone())
                .sample(request.clone())
                .await
                .unwrap();
            assert_eq!(
                sample.into_assistant_parts().1.reasoning.unwrap().content,
                "new captured state"
            );
            let (_, body) = worker.join().unwrap();
            assert_eq!(body["thinking"]["type"], "enabled");
            assert_eq!(body["reasoning_effort"].as_str(), effort);
            assert!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|message| message["reasoning_content"] == "previous-state")
            );
            let (url,worker) = mock_reply(complete(json!({"role":"assistant","content":"summary","reasoning_content":"compactor thinking"}),json!("stop")).to_string(),200);
            let ProductionModelConfig::Sdk(mut compact) = frozen else {
                panic!()
            };
            compact.transport.base_url = url + "/";
            let summary =
                ModelCompactor::new(ProductionModel::new(ProductionModelConfig::Sdk(compact)))
                    .compact(&request)
                    .await
                    .unwrap();
            assert_eq!(summary, "summary");
            let (_, body) = worker.join().unwrap();
            assert_eq!(body["thinking"]["type"], "enabled");
            assert_eq!(body["reasoning_effort"].as_str(), effort);
        }
    }
    #[tokio::test]
    async fn enabled_sdk_accepts_tools_without_fabricating_missing_reasoning() {
        for provider in [SdkProvider::DeepSeek, SdkProvider::MimoApi] {
            let response = complete(
                json!({"role":"assistant","content":null,"tool_calls":[{"id":"new-call","type":"function","function":{"name":"read_file","arguments":"{}"}}]}),
                json!("tool_calls"),
            );
            let (url, worker) = mock_reply(response.to_string(), 200);
            let ProductionModelConfig::Sdk(mut config) = config(provider, url) else {
                panic!()
            };
            config.transport = config
                .transport
                .with_reasoning(super::super::ReasoningOptions {
                    dialect: provider.reasoning_dialect(),
                    policy: super::super::ReasoningPolicy::Enabled { effort: None },
                })
                .unwrap();
            let request = ModelRequest::new(
                "instructions".to_owned(),
                vec![HistoryEntry::UserMessage("question".to_owned())],
                request().tools().to_vec(),
            );
            let (reply, state) = ProductionModel::new(ProductionModelConfig::Sdk(config))
                .sample(request)
                .await
                .unwrap()
                .into_assistant_parts();
            assert!(matches!(reply, ModelResponse::ToolCalls(batch) if batch.len() == 1));
            assert!(state.reasoning.is_none());
            worker.join().unwrap();
        }
    }
    fn config(provider: SdkProvider, url: String) -> ProductionModelConfig {
        ProductionModelConfig::Sdk(
            SdkModelConfig::new(
                provider,
                ConfiguredModelConfig::new(
                    "explicit-model-id",
                    url,
                    ModelAuth::Bearer("sdk-fake-frozen-key".to_owned()),
                    Duration::from_secs(2),
                    Duration::from_secs(3),
                    512,
                    json!({}),
                )
                .unwrap()
                .with_protocol(provider.protocol()),
            )
            .unwrap(),
        )
    }
    fn request() -> ModelRequest {
        ModelRequest::new(
            "instructions".to_owned(),
            vec![
                HistoryEntry::UserMessage("inspect".to_owned()),
                HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![FunctionCall::new(
                    CallId::new(99),
                    ProviderCallId::new("previous-provider-id"),
                    "read_file",
                    r#"{"path":"main.rs"}"#,
                )])),
                HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                    CallId::new(99),
                    "source text",
                )),
            ],
            vec![ToolSpec::new(
                "read_file",
                "Read source",
                json!({"type":"object","properties":{"path":{"type":"string"}},"required":["path"]}),
            )],
        )
    }
    fn complete(message: Value, reason: Value) -> Value {
        json!({"id":"mock","model":"explicit-model-id","choices":[{"index":0,"message":message,"finish_reason":reason}],"usage":{"prompt_tokens":123,"completion_tokens":7,"total_tokens":130}})
    }
    #[test]
    fn sdk_terminal_reason_must_agree_with_complete_tool_batch() {
        let call =
            json!({"id":"id","type":"function","function":{"name":"read_file","arguments":"{}"}});
        let compatible = complete(
            json!({"role":"assistant","content":"text","tool_calls":[call.clone()]}),
            json!("stop"),
        );
        assert_eq!(
            complete_turn(&compatible, crate::ReasoningDialect::Deepseek)
                .unwrap()
                .tool_calls
                .len(),
            1
        );
        for body in [
            complete(
                json!({"role":"assistant","content":"text"}),
                json!("tool_calls"),
            ),
            complete(
                json!({"role":"assistant","content":"text","function_call":{"name":"read_file","arguments":"{}"}}),
                json!("function_call"),
            ),
            complete(json!({"role":"assistant","content":"text"}), Value::Null),
            complete(
                json!({"role":"assistant","content":"text","thought_signature":"signature"}),
                json!("stop"),
            ),
        ] {
            assert!(
                complete_turn(&body, crate::ReasoningDialect::Deepseek).is_err(),
                "{body}"
            );
        }
    }

    #[test]
    fn sdk_plaintext_reasoning_is_an_assistant_fact_not_an_unsupported_signature() {
        let body = complete(
            json!({"role":"assistant","content":"answer","reasoning_content":"private thinking"}),
            json!("stop"),
        );
        assert!(complete_turn(&body, crate::ReasoningDialect::Deepseek).is_ok());
    }
    #[tokio::test]
    async fn sdk_clients_send_frozen_auth_thinking_and_history_ids_and_keep_complete_multi_tool_batch()
     {
        for provider in [
            SdkProvider::DeepSeek,
            SdkProvider::MimoApi,
            SdkProvider::MimoTokenPlan,
        ] {
            let body = complete(
                json!({"role":"assistant","content":null,"tool_calls":[
                    {"id":"next-id","type":"function","function":{"name":"read_file","arguments":"{\"path\":\"main.rs\"}"}},
                    {"id":"second-id","type":"function","function":{"name":"list_files","arguments":"{}"}}
                ]}),
                json!("tool_calls"),
            );
            let (url, worker) = mock_reply(body.to_string(), 200);
            let sample = ProductionModel::new(config(provider, url))
                .sample_with_usage(request())
                .await
                .unwrap();
            let (response, usage) = sample.into_parts();
            assert_eq!(usage.unwrap().input_tokens(), 123);
            let ModelResponse::ToolCalls(batch) = response else {
                panic!("complete ordered batch")
            };
            assert_eq!(batch.len(), 2);
            assert_eq!(batch.intents()[1].provider_call_id().as_str(), "second-id");
            let (headers, body) = worker.join().unwrap();
            assert!(
                headers
                    .to_ascii_lowercase()
                    .contains("authorization: bearer sdk-fake-frozen-key")
            );
            assert_eq!(body["thinking"]["type"], "disabled");
            assert_eq!(body["stream"], true);
            assert_eq!(body["stream_options"]["include_usage"], true);
            assert_eq!(body["model"], "explicit-model-id");
            assert!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|message| message["tool_call_id"] == "previous-provider-id")
            );
            assert!(!body.to_string().contains("99"));
            let (url, worker) = mock_reply(
                complete(
                    json!({"role":"assistant","content":"compact summary"}),
                    json!("stop"),
                )
                .to_string(),
                200,
            );
            let frozen = config(provider, url);
            assert!(!format!("{frozen:?}").contains("sdk-fake-frozen-key"));
            let summary = ModelCompactor::new(ProductionModel::new(frozen))
                .compact(&request())
                .await
                .unwrap();
            assert_eq!(summary, "compact summary");
            let (_, compact_body) = worker.join().unwrap();
            assert!(
                compact_body
                    .get("tools")
                    .is_none_or(|tools| tools.as_array().is_some_and(|tools| tools.is_empty()))
            );
            assert_eq!(compact_body["thinking"]["type"], "disabled");
        }
    }
    #[tokio::test]
    async fn sdk_wire_auth_failures_are_safe_and_missing_terminal_is_rejected() {
        for (body, status, kind) in [
            (
                json!({"error":{"message":"private sdk-fake-frozen-key"}}),
                401,
                ModelErrorKind::Authentication,
            ),
            (
                complete(json!({"role":"assistant","content":"partial"}), Value::Null),
                200,
                ModelErrorKind::InvalidResponse,
            ),
        ] {
            let (url, worker) = mock_reply(body.to_string(), status);
            let error = ProductionModel::new(config(SdkProvider::MimoApi, url))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(
                error.facts(),
                (status != 200).then_some(crate::ModelFailureFacts::HttpStatus(status))
            );
            assert!(!format!("{error:?}").contains("sdk-fake-frozen-key"));
            worker.join().unwrap();
        }
    }

    #[tokio::test]
    async fn sdk_wire_http_facts_preserve_classification_and_do_not_expose_error_bodies() {
        for (status, kind, retryable) in [
            (402, ModelErrorKind::RequestRejected, false),
            (403, ModelErrorKind::Authentication, false),
            (421, ModelErrorKind::RequestRejected, false),
            (429, ModelErrorKind::RateLimited, true),
            (503, ModelErrorKind::Unavailable, true),
        ] {
            let (url, worker) =
                mock_reply("<html>private SDK key and message</html>".into(), status);
            let error = ProductionModel::new(config(SdkProvider::MimoApi, url))
                .sample(request())
                .await
                .unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(error.is_retryable(), retryable);
            assert_eq!(
                error.facts(),
                Some(crate::ModelFailureFacts::HttpStatus(status))
            );
            assert!(!format!("{error:?}").contains("private SDK"));
            worker.join().unwrap();
        }
    }
    #[tokio::test]
    async fn fixed_openai_process_stream_precedes_completed_response() {
        use super::super::configured::wire_tests::{Capture, gated_sse};
        use crate::ModelContentUpdate;
        let prefix = sse(
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","id":"process","role":"assistant","phase":"commentary","content":[]}}),
        ) + &sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"checking"}),
        );
        let suffix = sse(
            json!({"type":"response.completed","response":responses_complete(json!([
                {"type":"message","id":"process","role":"assistant","phase":"commentary","content":[{"type":"output_text","text":"checking done"}]},
                {"type":"message","id":"final","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer"}]}
            ]))}),
        );
        let (url, release, worker) = gated_sse(prefix, suffix);
        let mut observer = Capture {
            updates: vec![],
            release: Some(release),
        };
        let result = ProductionModel::new(config(SdkProvider::OpenAI, url))
            .sample_observed(request(), &mut observer)
            .await
            .unwrap();
        worker.join().unwrap();
        let process = observer
            .updates
            .iter()
            .filter_map(|update| match update {
                ModelContentUpdate::ProcessSnapshot(messages) => Some(messages),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(process.first().unwrap()[0].content, "checking");
        assert_eq!(process.first().unwrap()[0].process_index, None);
        assert_eq!(process.last().unwrap()[0].content, "checking done");
        assert_eq!(process.last().unwrap()[0].process_index, Some(0));
        let (reply, state) = result.response.into_assistant_parts();
        assert_eq!(reply, ModelResponse::final_text("answer"));
        assert_eq!(state.process_messages, ["checking done"]);
    }

    #[tokio::test]
    async fn fixed_provider_preview_precedes_terminal_and_keeps_every_tool_delta() {
        use super::super::configured::wire_tests::{Capture, gated_sse};
        use crate::ModelContentUpdate;
        for provider in [
            SdkProvider::DeepSeek,
            SdkProvider::MimoApi,
            SdkProvider::MimoTokenPlan,
        ] {
            let prefix = sse(
                json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"preview"}}]}),
            );
            let suffix = sse(
                json!({"choices":[{"index":0,"delta":{"role":null,"tool_calls":[
                    {"index":0,"id":"a","type":"function","function":{"name":"read_file","arguments":"{"}},
                    {"index":1,"id":"b","type":"function","function":{"name":"list_files","arguments":"{"}}
                ]}}]}),
            ) + &sse(
                json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":1,"id":null,"type":null,"function":{"name":null,"arguments":"}"}},{"index":0,"function":{"arguments":"}"}}]},"finish_reason":"tool_calls"}]}),
            ) + &sse(
                json!({"choices":[],"usage":{"prompt_tokens":123,"completion_tokens":11}}),
            ) + "data: [DONE]\n\n";
            let (url, release, worker) = gated_sse(prefix, suffix);
            let mut observer = Capture {
                updates: vec![],
                release: Some(release),
            };
            let sample = ProductionModel::new(config(provider, url))
                .sample_observed(request(), &mut observer)
                .await
                .unwrap();
            worker.join().unwrap();
            let (response, usage) = sample.into_parts();
            let (response, state) = response.into_assistant_parts();
            let ModelResponse::ToolCalls(calls) = response else {
                panic!("ordered batch")
            };
            assert_eq!(calls.len(), 2);
            assert_eq!(calls.intents()[0].provider_call_id().as_str(), "a");
            assert_eq!(calls.intents()[1].provider_call_id().as_str(), "b");
            assert_eq!(usage.unwrap().input_tokens(), 123);
            assert_eq!(state.text.as_deref(), Some("preview"));
            assert_eq!(
                observer.updates.first(),
                Some(&ModelContentUpdate::Snapshot("preview".into()))
            );
            assert_eq!(
                observer.updates.last(),
                Some(&ModelContentUpdate::Withdrawn)
            );
        }
        let prefix = sse(
            json!({"type":"response.output_text.delta","output_index":0,"content_index":0,"delta":"preview"}),
        );
        let suffix = sse(
            json!({"type":"response.completed","response":responses_complete(json!([{"type":"message","role":"assistant","content":[{"type":"output_text","text":"preview"}]}]))}),
        );
        let (url, release, worker) = gated_sse(prefix, suffix);
        let mut observer = Capture {
            updates: vec![],
            release: Some(release),
        };
        ProductionModel::new(config(SdkProvider::OpenAI, url))
            .sample_observed(request(), &mut observer)
            .await
            .unwrap();
        worker.join().unwrap();
        assert_eq!(
            observer.updates,
            vec![ModelContentUpdate::Snapshot("preview".into())]
        );
    }

    #[tokio::test]
    async fn mimo_stream_accepts_absent_null_or_empty_roles_and_rejects_conflicts() {
        let event = |delta: Value, finish: Value| {
            sse(json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]}))
        };
        let null_start = event(
            json!({"role":null,"reasoning_content":"thinking"}),
            Value::Null,
        );
        let assistant = event(json!({"role":"assistant"}), Value::Null);
        let null_answer = event(
            json!({"role":null,"content":"answer","reasoning_content":" done"}),
            json!("stop"),
        );
        let cases = [
            (assistant.clone() + &null_start + &null_answer, None),
            (null_start.clone() + &assistant + &null_answer, None),
            (null_start.clone() + &null_answer, None),
            (
                event(
                    json!({"content":"answer","reasoning_content":"thinking done"}),
                    json!("stop"),
                ),
                None,
            ),
            (
                event(
                    json!({"role":"","reasoning_content":"thinking"}),
                    Value::Null,
                ) + &event(
                    json!({"role":"","content":"answer","reasoning_content":" done"}),
                    json!("stop"),
                ),
                None,
            ),
            (
                assistant.clone() + &event(json!({"role":"user"}), Value::Null) + &null_answer,
                Some("sdk_delta_role_unexpected_after_assistant"),
            ),
            (
                assistant.clone()
                    + &null_start
                    + &event(json!({"role":""}), Value::Null)
                    + &null_answer,
                None,
            ),
            (
                assistant + &event(json!({"role":7}), Value::Null) + &null_answer,
                Some("sdk_delta_role_non_string_after_assistant"),
            ),
        ];
        for (body, expected_error) in cases {
            let (url, worker) = mock(body + "data: [DONE]\n\n", 200);
            let ProductionModelConfig::Sdk(mut frozen) = config(SdkProvider::MimoTokenPlan, url)
            else {
                panic!()
            };
            frozen.transport = frozen
                .transport
                .with_reasoning(super::super::ReasoningOptions {
                    dialect: Some(crate::ReasoningDialect::Mimo),
                    policy: super::super::ReasoningPolicy::Enabled { effort: None },
                })
                .unwrap();
            let mut model = ProductionModel::new(ProductionModelConfig::Sdk(frozen));
            let result = model
                .sample_with_usage(ModelRequest::new(
                    "instructions".into(),
                    vec![HistoryEntry::UserMessage("hello".into())],
                    request().tools().to_vec(),
                ))
                .await;
            let (_, sent) = worker.join().unwrap();
            assert_eq!(sent["thinking"]["type"], "enabled");
            if let Some(expected) = expected_error {
                assert_eq!(result.unwrap_err().into_parts().2, expected);
            } else {
                let (reply, _) = result.unwrap().into_parts();
                let (reply, state) = reply.into_assistant_parts();
                assert_eq!(reply, ModelResponse::final_text("answer"));
                assert_eq!(state.reasoning.unwrap().content, "thinking done");
            }
        }
    }

    #[tokio::test]
    async fn fixed_provider_stream_rejects_partial_or_contradictory_facts() {
        let tool = json!({"index":0,"id":"a","type":"function","function":{"name":"read_file","arguments":"{}"}});
        let event = |delta: Value, finish: Value| {
            sse(json!({"choices":[{"index":0,"delta":delta,"finish_reason":finish}]}))
        };
        let valid = event(
            json!({"role":"assistant","content":"answer"}),
            json!("stop"),
        );
        let missing_terminal = event(json!({"role":"assistant","content":"partial"}), Value::Null);
        for body in [
            missing_terminal.clone(),
            missing_terminal + "data: [DONE]\n\n",
            event(
                json!({"role":"assistant","tool_calls":[{"index":0,"id":"a","type":"function","function":{"name":"read_file","arguments":"[]"}}]}),
                json!("stop"),
            ) + "data: [DONE]\n\n",
            event(
                json!({"role":"assistant","content":"answer"}),
                json!("tool_calls"),
            ) + "data: [DONE]\n\n",
            event(
                json!({"role":"assistant","function_call":{"name":"old"}}),
                json!("function_call"),
            ) + "data: [DONE]\n\n",
            event(
                json!({"role":"assistant","reasoning":{"invalid":"private opaque"}}),
                json!("stop"),
            ) + "data: [DONE]\n\n",
            event(json!({"role":"assistant"}), json!(7))
                + &event(json!({"tool_calls":[tool.clone()]}), json!("tool_calls"))
                + "data: [DONE]\n\n",
            event(json!({"role":"assistant"}), json!({"invalid":true}))
                + &event(json!({"tool_calls":[tool]}), json!("tool_calls"))
                + "data: [DONE]\n\n",
            valid.clone() + &event(json!({"content":"late"}), Value::Null) + "data: [DONE]\n\n",
            valid.clone() + &event(json!({"content":"late"}), Value::Null),
            valid + "data: {",
        ] {
            let (url, worker) = mock(body, 200);
            let error = ProductionModel::new(config(SdkProvider::DeepSeek, url))
                .sample_with_usage(request())
                .await
                .unwrap_err();
            worker.join().unwrap();
            assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
            assert!(!format!("{error:?}").contains("private"));
        }
    }

    fn chat_compatibility_config(custom: bool, url: String) -> ProductionModelConfig {
        if custom {
            ProductionModelConfig::Custom(
                ConfiguredModelConfig::new(
                    "local-compatible-model",
                    url,
                    ModelAuth::None,
                    Duration::from_secs(2),
                    Duration::from_secs(3),
                    512,
                    json!({}),
                )
                .unwrap(),
            )
        } else {
            config(SdkProvider::DeepSeek, url)
        }
    }

    #[tokio::test]
    async fn chat_production_accepts_stop_tools_clean_eof_and_reasoning_aliases() {
        for custom in [true, false] {
            for done in [false, true] {
                let stream = sse(json!({
                    "id":"chat-1","choices":[{"index":0,"delta":{"role":"assistant","reasoning":"first "},"finish_reason":null}],
                    "usage":{"prompt_tokens":12,"prompt_tokens_details":{"cached_tokens":3}}
                })) + &sse(json!({
                    "id":"chat-1","choices":[{"index":0,"delta":{"role":"","reasoning_content":"second",
                        "content":"calling","tool_calls":[{"index":0,"type":"function","id":"call-1",
                        "function":{"name":"read_file","arguments":"{\"path\":\"main.rs\"}"}}]},"finish_reason":"stop"}],
                    "usage":{"completion_tokens":4}
                })) + &sse(json!({
                    "id":"chat-1","choices":[],"usage":{"completion_tokens":5,"prompt_tokens_details":{"cache_creation_tokens":1}}
                })) + if done { "data: [DONE]\n\n" } else { "" };
                let (url, worker) = mock(stream, 200);
                let result = ProductionModel::new(chat_compatibility_config(custom, url))
                    .sample_with_usage(request())
                    .await
                    .unwrap();
                let (_, wire) = worker.join().unwrap();
                assert!(wire["tools"].is_array());
                let (response, usage) = result.into_parts();
                assert_eq!(
                    usage,
                    Some(crate::TokenUsage::with_cached_and_write(
                        12,
                        Some(3),
                        Some(1),
                        5
                    ))
                );
                let (reply, state) = response.into_assistant_parts();
                let ModelResponse::ToolCalls(batch) = reply else {
                    panic!("expected tool calls")
                };
                assert_eq!(batch.len(), 1);
                assert_eq!(batch.intents()[0].tool_name(), "read_file");
                assert_eq!(batch.intents()[0].arguments(), r#"{"path":"main.rs"}"#);
                assert_eq!(state.text.as_deref(), Some("calling"));
                if custom {
                    assert!(
                        state.reasoning.is_none(),
                        "must not invent a replay dialect"
                    );
                } else {
                    let thought = state.reasoning.unwrap();
                    assert_eq!(thought.dialect, crate::ReasoningDialect::Deepseek);
                    assert_eq!(thought.content, "first second");
                }
            }
        }
    }

    #[tokio::test]
    async fn chat_production_distinguishes_metered_non_natural_terminals_and_named_rate_limit() {
        use crate::ModelErrorReason as Reason;
        let terminal = |delta: Value, reason: &str| {
            sse(json!({
                "id":"chat-1","choices":[{"index":0,"delta":delta,"finish_reason":reason}],
                "usage":{"prompt_tokens":100,"completion_tokens":6}
            }))
        };
        let partial_call = json!({"role":"assistant","tool_calls":[{"index":0,"id":"partial","type":"function",
            "function":{"name":"read_file","arguments":"{"}}]});
        let leading = sse(json!({
            "id":"chat-1","choices":[{"index":0,"delta":{"role":"assistant","content":"preview"},"finish_reason":null}],
            "usage":{"prompt_tokens":100,"completion_tokens":6}
        }));
        let rate = format!(
            "event: error\ndata: {}\n\n",
            json!({"error":{"code":"rate_limit_exceeded"}})
        );
        let overflow = sse(json!({"error":{"code":"context_length_exceeded"}}));
        let cases = [
            (
                terminal(json!({"role":"assistant","content":"part"}), "length"),
                Reason::OutputLimitReached,
                false,
                false,
            ),
            (
                terminal(partial_call.clone(), "length"),
                Reason::OutputLimitReached,
                false,
                false,
            ),
            (
                terminal(partial_call.clone(), "context_length_exceeded"),
                Reason::ContextWindowExceeded,
                false,
                true,
            ),
            (
                terminal(partial_call.clone(), "context_window_exceeded"),
                Reason::ContextWindowExceeded,
                false,
                true,
            ),
            (
                leading.clone() + &overflow,
                Reason::ContextWindowExceeded,
                false,
                true,
            ),
            (
                leading.clone() + &rate,
                Reason::ResponsesStreamRateLimit,
                true,
                false,
            ),
            (
                terminal(json!({"role":"assistant","refusal":"private"}), "stop"),
                Reason::ModelRefusal,
                false,
                false,
            ),
            (
                terminal(partial_call, "stop"),
                Reason::MalformedToolArguments,
                false,
                false,
            ),
            (
                terminal(
                    json!({"role":"assistant","tool_calls":[{"index":0,"type":"function","id":"a","function":{"name":"read_file","arguments":"[]"}}]}),
                    "stop",
                ),
                Reason::MalformedToolArguments,
                false,
                false,
            ),
        ];
        for custom in [true, false] {
            for (body, reason, retry, compact) in &cases {
                let (url, worker) = mock(body.clone(), 200);
                let error = ProductionModel::new(chat_compatibility_config(custom, url))
                    .sample_with_usage(request())
                    .await
                    .unwrap_err();
                worker.join().unwrap();
                assert_eq!(error.reason(), Some(*reason));
                assert_eq!(error.is_retryable(), *retry);
                assert_eq!(error.can_compact_input(), *compact);
                assert_eq!(error.usage(), Some(&crate::TokenUsage::new(100, 6)));
            }
        }
    }

    #[tokio::test]
    async fn chat_production_no_tool_declaration_has_same_boundary_at_eof_and_done() {
        for custom in [true, false] {
            for done in [true, false] {
                for with_call in [true, false] {
                    let delta = if with_call {
                        json!({"role":"assistant","tool_calls":[{"index":0,"type":"function","id":"call-1",
                            "function":{"name":"read_file","arguments":"{}"}}]})
                    } else {
                        json!({"role":"assistant","reasoning":"auxiliary","content":"answer"})
                    };
                    let mut stream =
                        sse(json!({"choices":[{"index":0,"delta":delta,"finish_reason":"stop"}]}));
                    if done {
                        stream.push_str("data: [DONE]\n\n");
                    }
                    let (url, worker) = mock(stream, 200);
                    let request = ModelRequest::new(
                        "rules".into(),
                        vec![HistoryEntry::UserMessage("question".into())],
                        vec![],
                    );
                    let result = ProductionModel::new(chat_compatibility_config(custom, url))
                        .sample(request)
                        .await;
                    let (_, wire) = worker.join().unwrap();
                    assert!(
                        wire["tools"].is_null()
                            || wire["tools"].as_array().is_some_and(Vec::is_empty)
                    );
                    if with_call {
                        let error = result.unwrap_err();
                        assert_eq!(
                            error.reason(),
                            Some(crate::ModelErrorReason::ProviderResponseParse)
                        );
                        assert_eq!(error.into_parts().2, "unexpected Chat tool call");
                    } else {
                        let (reply, state) = result.unwrap().into_assistant_parts();
                        assert_eq!(reply, ModelResponse::final_text("answer"));
                        assert_eq!(state.reasoning.is_none(), custom);
                    }
                }
            }
        }
    }

    #[tokio::test]
    async fn chat_production_metered_in_stream_rate_limit_retries_in_the_agent() {
        let first = sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"discarded draft"}}],
            "usage":{"prompt_tokens":20,"completion_tokens":2}}),
        ) + &sse(json!({"error":{"code":"rate_limit_exceeded"}}));
        let second = sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"answer"},"finish_reason":"stop"}],
            "usage":{"prompt_tokens":20,"completion_tokens":3}}),
        );
        let (url, worker) = mock_sse_sequence(vec![first, second]);
        let mut agent = crate::Agent::new(
            ProductionModel::new(chat_compatibility_config(true, url)),
            crate::AgentLimits::new(1, 1024 * 1024).unwrap(),
            crate::SessionIdentity::new("chat-retry-thread", "chat-retry-session").unwrap(),
        )
        .with_model_request_timing(
            crate::ModelRequestTiming::new(Duration::from_millis(1), Duration::from_secs(5))
                .unwrap(),
        )
        .with_model_retry_policy(crate::ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap();
        assert_eq!(
            agent.run_turn("question").await.unwrap().content(),
            "answer"
        );
        let requests = worker.join().unwrap();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].1["messages"], requests[1].1["messages"]);
        let outputs: Vec<_> = agent
            .trace_records()
            .iter()
            .filter_map(|event| match event.event() {
                crate::TraceEvent::ModelUsageMeasured { output_tokens, .. } => Some(*output_tokens),
                _ => None,
            })
            .collect();
        assert_eq!(outputs, [2, 3]);
    }

    #[test]
    fn fixed_provider_request_fields_preserve_frozen_sdk_policy() {
        for provider in [
            SdkProvider::OpenAI,
            SdkProvider::DeepSeek,
            SdkProvider::MimoApi,
            SdkProvider::MimoTokenPlan,
        ] {
            let ProductionModelConfig::Sdk(config) = config(provider, "http://127.0.0.1/v1".into())
            else {
                panic!()
            };
            let body =
                super::super::sdk_stream::request_body(&request(), &config.transport, provider)
                    .unwrap();
            assert_eq!(body["stream"], true);
            assert!(body.get("tool_choice").is_none());
            assert!(body.get("parallel_tool_calls").is_none());
            if provider == SdkProvider::OpenAI {
                assert_eq!(body["tools"][0]["strict"], false);
                assert_eq!(body["store"], false);
                assert!(body.get("previous_response_id").is_none());
                assert_eq!(body["max_output_tokens"], 512);
            } else {
                assert_eq!(body["tools"][0]["function"]["strict"], false);
                assert_eq!(body["stream_options"]["include_usage"], true);
                assert_eq!(body["max_tokens"], 512);
                assert_eq!(body["thinking"]["type"], "disabled");
            }
        }
    }
}
#[cfg(test)]
use super::chat_wire::complete_turn;
use super::{
    ConfiguredModel, ConfiguredModelConfig, Model, ModelAuth, ModelError, ModelProtocol,
    ModelRequest, ModelResponse, ModelSample, SdkProvider,
};
#[cfg(test)]
use serde_json::Value;
use serde_json::json;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SdkModelConfig {
    provider: SdkProvider,
    transport: ConfiguredModelConfig,
}
impl SdkModelConfig {
    pub fn new(
        provider: SdkProvider,
        transport: ConfiguredModelConfig,
    ) -> Result<Self, &'static str> {
        if !provider.supports_protocol(&transport.model_name, transport.protocol) {
            return Err("SDK protocol is not supported for this model");
        }
        if !matches!(transport.auth, ModelAuth::Bearer(_)) {
            return Err("SDK requires a Bearer key");
        }
        if provider == SdkProvider::Anthropic {
            return Err("Anthropic uses the native Messages adapter");
        }
        if !provider.allows_legacy_thinking_option() && transport.extra_body != json!({}) {
            return Err("this SDK does not accept custom service options");
        }
        if transport.extra_body != json!({})
            && transport.extra_body != json!({"thinking":{"type":"disabled"}})
        {
            return Err("SDK only supports thinking.type=disabled");
        }
        let mut transport = transport;
        let dialect = (transport.protocol == ModelProtocol::ChatCompletions)
            .then(|| provider.reasoning_dialect())
            .flatten();
        if transport.reasoning.dialect.is_none() {
            transport.reasoning.dialect = dialect;
        }
        if transport.reasoning.dialect != dialect {
            return Err("SDK reasoning dialect mismatch");
        }
        provider.validate_reasoning(
            &transport.model_name,
            transport.protocol,
            &transport.reasoning.policy,
        )?;
        if transport.protocol == ModelProtocol::Responses {
            transport.reasoning.validate_responses()?;
            // DeepSeek documents /responses at its API root. Preserve custom routes
            // and all existing Chat URLs; freeze the actual endpoint into replay scope.
            if let Some(base) = provider.normalize_responses_endpoint(&transport.base_url) {
                transport.base_url = base.to_owned();
            }
        } else {
            transport.reasoning.validate()?;
        }
        transport.additional_tools = provider == SdkProvider::OpenAI
            && provider.matches_official_endpoint(&transport.base_url)
            && super::tool_capabilities::supports_additional_tools(
                super::tool_capabilities::Connection::OpenAiSdk,
                &transport.model_name,
            );
        transport.image_capabilities = super::ImageCapabilities::resolve(
            Some(provider),
            transport.protocol,
            &transport.base_url,
            &transport.model_name,
            transport.image_input,
        );
        Ok(Self {
            provider,
            transport,
        })
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProductionModelConfig {
    Custom(ConfiguredModelConfig),
    Sdk(SdkModelConfig),
    Siwc(super::SiwcModelConfig),
    Gemini(super::GeminiProviderConfig),
    Anthropic(super::AnthropicModelConfig),
}
impl ProductionModelConfig {
    pub fn supports_user_image_route(
        provider: SdkProvider,
        protocol: ModelProtocol,
        endpoint: &str,
        model: &str,
    ) -> bool {
        super::ImageCapabilities::resolve(Some(provider), protocol, endpoint, model, None).user()
    }
    /// Resolved image evidence frozen together with this transport's auth/route.
    pub fn image_input(&self) -> Option<super::ImageInputFormats> {
        match self {
            Self::Sdk(config) => config.transport.image_input,
            Self::Custom(config) => config.image_input,
            Self::Gemini(config) => config.wire.image_input,
            Self::Anthropic(config) => config.image_input(),
            Self::Siwc(config) => config.image_input(),
        }
    }
    pub fn capabilities(&self) -> super::ModelCapabilities {
        match self {
            Self::Sdk(config) => config.transport.sdk_capabilities(),
            Self::Siwc(config) => config.capabilities(),
            Self::Custom(config) => config.custom_capabilities(),
            Self::Gemini(config) => config.wire.capabilities(),
            Self::Anthropic(config) => config.capabilities(),
        }
    }
    pub fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }
    pub fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }

    pub fn preference_auth(&self) -> &ModelAuth {
        match self {
            Self::Gemini(config) => config.preference_auth(),
            _ => self.catalog_target().1,
        }
    }

    pub fn catalog_target(&self) -> (&str, &ModelAuth) {
        // Account credentials are acquired by the account connection per request.
        // This legacy key projection intentionally contains no token.
        if matches!(self, Self::Siwc(_)) {
            return ("https://api.openai.com/v1/", &ModelAuth::None);
        }
        let transport = match self {
            Self::Custom(config) => config,
            Self::Sdk(config) => &config.transport,
            Self::Siwc(_) => unreachable!(),
            Self::Gemini(config) => return config.catalog_target(),
            Self::Anthropic(config) => return (config.base_url(), config.auth()),
        };
        (&transport.base_url, &transport.auth)
    }
    pub fn validate_history(
        &self,
        history: &[crate::HistoryEntry],
        has_tools: bool,
    ) -> Result<(), ModelError> {
        match self {
            Self::Custom(config) => config.reasoning.validate_history(history, has_tools),
            Self::Siwc(config) => config.validate_history(history),
            Self::Gemini(_) | Self::Anthropic(_) => {
                super::history_projection::validate_source(history)
            }
            Self::Sdk(config) => config
                .transport
                .reasoning
                .validate_history(history, has_tools),
        }
    }

    /// Auxiliary samples must not rediscover another identity after the
    /// completed Task releases a standard ADC lease.
    pub fn can_reopen_captured_identity(&self) -> bool {
        match self {
            Self::Gemini(config) => config.can_reopen_captured_identity(),
            _ => true,
        }
    }

    pub fn model_name(&self) -> &str {
        match self {
            Self::Custom(config) => config.model_name(),
            Self::Sdk(config) => config.transport.model_name(),
            Self::Siwc(config) => config.model_name(),
            Self::Gemini(config) => &config.wire.model_name,
            Self::Anthropic(config) => config.model_name(),
        }
    }
    pub fn protocol(&self) -> ModelProtocol {
        match self {
            Self::Custom(config) => config.protocol(),
            Self::Sdk(config) => config.transport.protocol(),
            Self::Siwc(_) => ModelProtocol::Responses,
            Self::Gemini(_) => ModelProtocol::GeminiGenerateContent,
            Self::Anthropic(_) => ModelProtocol::AnthropicMessages,
        }
    }
}
pub enum ProductionModel {
    Custom(ConfiguredModel),
    Sdk(SdkModel),
    Siwc(super::SiwcModel),
    Gemini(Result<super::GeminiModel, ModelError>),
    Anthropic(Result<super::AnthropicModel, ModelError>),
}
impl ProductionModel {
    pub fn new(config: ProductionModelConfig) -> Self {
        Self::new_with_transport_policy(config, true, false)
    }

    /// A one-shot request may not redirect or retry to another target. Ordinary
    /// sessions retain their existing HTTP behavior.
    pub fn new_fixed_target(config: ProductionModelConfig) -> Self {
        Self::new_with_transport_policy(config, false, true)
    }

    pub fn new_desktop_probe(config: ProductionModelConfig) -> Self {
        Self::new_with_transport_policy(config, false, false)
    }

    fn new_with_transport_policy(
        config: ProductionModelConfig,
        follow_redirects: bool,
        no_retry: bool,
    ) -> Self {
        match config {
            ProductionModelConfig::Custom(config) => Self::Custom(
                ConfiguredModel::new_with_transport_policy(config, follow_redirects, no_retry),
            ),
            ProductionModelConfig::Sdk(config) => Self::Sdk(SdkModel::new_with_transport_policy(
                config,
                follow_redirects,
                no_retry,
            )),
            ProductionModelConfig::Siwc(config) => Self::Siwc(super::SiwcModel::new(config)),
            ProductionModelConfig::Gemini(config) => Self::Gemini(config.connect()),
            ProductionModelConfig::Anthropic(config) => {
                Self::Anthropic(super::AnthropicModel::new(config))
            }
        }
    }
}
impl Model for ProductionModel {
    fn sampling_scope(&self) -> Option<Box<dyn Send>> {
        match self {
            Self::Gemini(Ok(model)) => model.sampling_scope(),
            _ => None,
        }
    }

    fn project_rule_projection_scope(&self) -> Option<String> {
        match self {
            Self::Custom(model) => model.project_rule_projection_scope(),
            Self::Siwc(model) => model.project_rule_projection_scope(),
            Self::Gemini(model) => model.as_ref().ok()?.project_rule_projection_scope(),
            Self::Anthropic(model) => model.as_ref().ok()?.project_rule_projection_scope(),
            Self::Sdk(model) => {
                let backend = format!("sdk:{}", model.provider.canonical_backend());
                Some(super::hash_project_rule_route(
                    &backend,
                    model.config.protocol,
                    &model.endpoint,
                    &model.config.model_name,
                    &model.config.credential_scope(),
                ))
            }
        }
    }

    fn capabilities(&self) -> super::ModelCapabilities {
        match self {
            Self::Sdk(model) => model.config.sdk_capabilities(),
            Self::Custom(model) => model.capabilities(),
            Self::Siwc(model) => model.capabilities(),
            Self::Gemini(Ok(model)) => model.capabilities(),
            Self::Anthropic(Ok(model)) => model.capabilities(),
            Self::Gemini(Err(_)) | Self::Anthropic(Err(_)) => super::ModelCapabilities::default(),
        }
    }

    fn supports_user_images(&self) -> bool {
        self.capabilities().user_images
    }
    fn supports_tool_images(&self) -> bool {
        self.capabilities().tool_images
    }
    fn supports_incremental_tool_declarations(&self) -> bool {
        self.capabilities().incremental_tool_declarations
    }
    fn supports_mcp_tool_dispatch(&self) -> bool {
        self.capabilities().mcp_tool_dispatch
    }

    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn super::ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        if request.has_user_images() && !self.supports_user_images() {
            return Err(ModelError::new(
                super::ModelErrorKind::RequestRejected,
                "selected model does not support user image attachments",
            ));
        }
        match self {
            Self::Custom(model) => model.sample_observed(request, observer).await,
            Self::Sdk(model) => model.sample_observed(request, observer).await,
            Self::Siwc(model) => model.sample_observed(request, observer).await,
            Self::Gemini(Ok(model)) => model.sample_observed(request, observer).await,
            Self::Anthropic(Ok(model)) => model.sample_observed(request, observer).await,
            Self::Gemini(Err(error)) | Self::Anthropic(Err(error)) => Err(error.clone()),
        }
    }
    fn supports_new_context_compaction(&self) -> bool {
        !matches!(self, Self::Gemini(_) | Self::Anthropic(_))
    }
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        if request.has_user_images() && !self.supports_user_images() {
            return Err(ModelError::new(
                super::ModelErrorKind::RequestRejected,
                "selected model does not support user image attachments",
            ));
        }
        match self {
            Self::Custom(model) => model.sample_with_usage(request).await,
            Self::Sdk(model) => model.sample_with_usage(request).await,
            Self::Siwc(model) => model.sample_with_usage(request).await,
            Self::Gemini(Ok(model)) => model.sample_with_usage(request).await,
            Self::Anthropic(Ok(model)) => model.sample_with_usage(request).await,
            Self::Gemini(Err(error)) | Self::Anthropic(Err(error)) => Err(error.clone()),
        }
    }
    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        match self {
            Self::Siwc(model) => model.estimate_request_tokens(request),
            Self::Gemini(model) => model.as_ref().ok()?.estimate_request_tokens(request),
            Self::Anthropic(model) => model.as_ref().ok()?.estimate_request_tokens(request),
            Self::Custom(model) => model.estimate_request_tokens(request),
            Self::Sdk(model) => {
                super::sdk_stream::estimate_request_tokens(request, &model.config, model.provider)
            }
        }
    }
}
pub struct SdkModel {
    provider: SdkProvider,
    client: crate::HttpClient,
    image_client: Option<crate::HttpClient>,
    endpoint: String,
    config: ConfiguredModelConfig,
}
impl SdkModel {
    fn new_with_transport_policy(
        config: SdkModelConfig,
        follow_redirects: bool,
        no_retry: bool,
    ) -> Self {
        let url = reqwest::Url::parse(&config.transport.base_url).expect("validated SDK URL");
        Self::with_transport_url(config, follow_redirects, no_retry, url)
    }

    fn with_transport_url(
        config: SdkModelConfig,
        follow_redirects: bool,
        no_retry: bool,
        url: reqwest::Url,
    ) -> Self {
        let SdkModelConfig {
            provider,
            transport: config,
        } = config;
        let http_builder = || {
            crate::http_client_builder()
                .connect_timeout(config.connect_timeout)
                .read_timeout(config.read_timeout)
        };
        let mut http = http_builder();
        if !follow_redirects {
            http = http.no_redirects();
        }
        if no_retry {
            http = http.no_retries();
        }
        // Redirects must never move an image-bearing body, even if reqwest would
        // drop authorization. Ordinary text requests keep the existing client.
        let image_client = (super::sdk_stream::supports_mcp_images(&config, provider)
            || super::sdk_stream::supports_user_images(&config, provider))
        .then(|| {
            http_builder()
                .no_redirects()
                .no_retries()
                .build()
                .expect("fixed-provider image HTTP client")
        });
        let endpoint = url
            .join(provider.generation_path(config.protocol))
            .expect("validated endpoint")
            .into();
        Self {
            provider,
            client: http.build().expect("fixed-provider HTTP client"),
            image_client,
            endpoint,
            config,
        }
    }
    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        self.sample_observed(request, &mut super::IgnoreModelContent)
            .await
    }
    async fn sample_observed(
        &mut self,
        request: ModelRequest,
        observer: &mut dyn super::ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        let go_session = if self.provider == SdkProvider::OpenCodeGo {
            Some(request.conversation_thread_id().ok_or_else(|| {
                ModelError::new(
                    super::ModelErrorKind::RequestRejected,
                    "OpenCode Go requires a conversation identity",
                )
            })?)
        } else {
            None
        };
        self.config
            .reasoning
            .validate_history(request.history(), !request.tools().is_empty())
            .inspect_err(|error| {
                if self.config.protocol == ModelProtocol::Responses {
                    super::responses_diagnostics::failure(
                        "request_projection",
                        &error.diagnostic,
                        None,
                        0,
                    );
                }
            })?;
        let body = super::sdk_stream::request_body(&request, &self.config, self.provider)
            .inspect_err(|error| {
                if self.config.protocol == ModelProtocol::Responses {
                    super::responses_diagnostics::failure(
                        "request_projection",
                        &error.diagnostic,
                        None,
                        0,
                    );
                }
            })?;
        let client = if super::sdk_stream::has_images(&body) {
            self.image_client.as_ref().ok_or_else(|| {
                ModelError::new(
                    super::ModelErrorKind::RequestRejected,
                    "unverified image route",
                )
            })?
        } else {
            &self.client
        };
        observer.request_started();
        let response =
            super::sdk_stream::send(client, &self.endpoint, &self.config.auth, &body, go_session)
                .await?;
        match self.config.protocol {
            ModelProtocol::Responses => {
                super::responses::read_stream_with_scope(
                    response,
                    observer,
                    self.config
                        .reasoning
                        .policy
                        .may_reason()
                        .then(|| self.provider.responses_scope(&self.config)),
                )
                .await
            }
            ModelProtocol::ChatCompletions => {
                super::chat_wire::read_scoped_stream(
                    response,
                    &self.config.reasoning,
                    body.get("tools")
                        .and_then(serde_json::Value::as_array)
                        .is_some_and(|tools| !tools.is_empty()),
                    super::chat_wire::StreamContract::SdkStrict,
                    Some(self.config.chat_scope(Some(self.provider))),
                    observer,
                )
                .await
            }
            ModelProtocol::GeminiGenerateContent | ModelProtocol::AnthropicMessages => {
                unreachable!("SDK protocol validated")
            }
        }
    }
}
