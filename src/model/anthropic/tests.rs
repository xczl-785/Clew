use super::{
    super::configured::wire_tests::{mock_sse_sequence, sse},
    *,
};
use crate::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelCompactor, RepositoryBinding,
    ScriptedTool, SessionIdentity, ToolConcurrency, ToolExecutor, ToolJob, ToolResult, ToolSpec,
    TurnCancellation, TurnInput, mcp::image::VerifiedMcpImage, user_image::PreparedUserImage,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::collections::HashMap;

const PIXEL: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGP4z1D/HwAF/gJ+XplHqgAAAABJRU5ErkJggg==";

struct DeclaredTool(ScriptedTool);

impl DeclaredTool {
    fn once(result: ToolResult) -> Self {
        Self(ScriptedTool::respond_with(result))
    }
    fn empty() -> Self {
        Self(ScriptedTool::from_results([]))
    }
}

impl ToolExecutor for DeclaredTool {
    fn concurrency(&self, tool: &str) -> ToolConcurrency {
        self.0.concurrency(tool)
    }
    fn prepare(&mut self, tool: &str, arguments: &str) -> ToolJob {
        self.0.prepare(tool, arguments)
    }
    fn specifications(&self) -> Vec<ToolSpec> {
        vec![ToolSpec::new(
            "inspect_fixture",
            "Read fixture",
            json!({"type":"object","properties":{}}),
        )]
    }
}

fn wire_reply(blocks: &[Value], reason: &str) -> String {
    let mut frames = vec![json!({"type":"message_start","message":{
        "id":"msg_qa", "type":"message","role":"assistant","content":[],"stop_reason":null,
        "usage":{"input_tokens":5,"output_tokens":0,"cache_read_input_tokens":3,"cache_creation_input_tokens":7}
    }})];
    for (index, block) in blocks.iter().enumerate() {
        let mut start = block.clone();
        if block["type"] == "thinking" {
            start.as_object_mut().unwrap().remove("signature");
        }
        frames.push(json!({"type":"content_block_start","index":index,"content_block":start}));
        if block["type"] == "thinking" {
            frames.push(json!({"type":"content_block_delta","index":index,
                "delta":{"type":"signature_delta","signature":block["signature"]}}));
        }
        frames.push(json!({"type":"content_block_stop","index":index}));
    }
    frames.push(
        json!({"type":"message_delta","delta":{"stop_reason":reason},"usage":{"output_tokens":9}}),
    );
    frames.push(json!({"type":"message_stop"}));
    frames.into_iter().map(sse).collect()
}

fn final_reply(text: &str) -> String {
    wire_reply(&[json!({"type":"text","text":text})], "end_turn")
}

fn signed_call() -> Vec<Value> {
    vec![
        json!({"type":"thinking","thinking":"","signature":"never-print-fixture-signature"}),
        json!({"type":"redacted_thinking","data":"never-print-fixture-redacted"}),
        json!({"type":"text","text":"Checking this."}),
        json!({"type":"tool_use","id":"toolu_one","name":"inspect_fixture","input":{}}),
    ]
}

fn config(base: &str) -> AnthropicModelConfig {
    AnthropicModelConfig::with_base(
        "fixture-model".into(),
        "fixture-never-real".into(),
        2048,
        Duration::from_secs(2),
        Duration::from_secs(4),
        Url::parse(&format!("{base}/")).unwrap(),
    )
    .unwrap()
    .with_thinking(AnthropicThinking::Enabled {
        budget_tokens: 1024,
    })
    .unwrap()
    .with_prefix_cache(true)
}
fn fixture() -> (tempfile::TempDir, std::path::PathBuf, JsonlThreadStore) {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("project");
    std::fs::create_dir(&repo).unwrap();
    let binding = RepositoryBinding::new(repo).unwrap();
    let path = root.path().join("thread.jsonl");
    let store = JsonlThreadStore::create(&path, "fixture-thread", &binding).unwrap();
    (root, path, store)
}
fn identity(session: &str) -> SessionIdentity {
    SessionIdentity::new("fixture-thread", session).unwrap()
}

#[test]
fn unknown_model_defaults_do_not_grant_either_image_role() {
    let bare = config("http://127.0.0.1:1/v1");
    let cap = bare.capabilities();
    assert!(!cap.user_images && !cap.tool_images);
    assert!(!cap.incremental_tool_declarations && !cap.mcp_tool_dispatch);
    assert_eq!(
        cap.reasoning_encoding,
        super::super::ReasoningEncoding::AnthropicThinking
    );
    let cap = bare
        .clone()
        .with_image_capabilities(None, true)
        .capabilities();
    assert!(!cap.user_images && cap.tool_images);
    let cap = bare
        .with_image_capabilities(
            Some(crate::ImageInputFormats {
                png: true,
                jpeg: true,
            }),
            false,
        )
        .capabilities();
    assert!(cap.user_images && !cap.tool_images);
}

#[tokio::test]
async fn actual_agent_submits_user_png_and_verified_tool_png_in_separate_wire_roles() {
    verify_image_exchange(true).await;
    verify_image_exchange(false).await;
}

async fn verify_image_exchange(user_png: bool) {
    let (base, peer) = mock_sse_sequence(vec![
        wire_reply(&signed_call(), "tool_use"),
        wire_reply(
            &[
                json!({"type":"thinking","thinking":"","signature":"after-tool-image-fixture"}),
                json!({"type":"text","text":"Found the diagram."}),
            ],
            "end_turn",
        ),
        final_reply("Continued after reopen."),
    ]);
    let config = config(&base).with_image_capabilities(
        Some(crate::ImageInputFormats {
            png: true,
            jpeg: true,
        }),
        true,
    );
    let user = PreparedUserImage::prepare(&STANDARD.decode(PIXEL).unwrap()).unwrap();
    let tool = VerifiedMcpImage::from_mcp("image/png", PIXEL).unwrap();
    let (_root, path, store) = fixture();
    let limits = AgentLimits::new(3, 1024 * 1024).unwrap();
    let mut agent = Agent::with_tool_executor(
        AnthropicModel::new(config.clone()).unwrap(),
        DeclaredTool::once(ToolResult::success("verified pixels").with_mcp_images(vec![tool])),
        limits,
        identity("initial"),
    )
    .with_thread_store(store)
    .unwrap();
    let cancel = TurnCancellation::new();
    let answer = agent
        .run_turn_with_steering(
            TurnInput::with_attachments(
                "pictured",
                "inspect both",
                if user_png { vec![user] } else { vec![] },
            )
            .unwrap(),
            &cancel,
        )
        .await
        .unwrap();
    assert_eq!(answer.content(), "Found the diagram.");
    let (_, executor, _, _) = agent.into_components();
    assert_eq!(executor.0.received_invocations().len(), 1);

    let reopened = JsonlThreadStore::open(&path).unwrap();
    let history_debug = format!("{:?}", reopened.restored_history());
    assert!(!history_debug.contains("never-print-fixture-signature"));
    let responses = crate::replay_responses_history(
        &crate::ResponsesReplayScope {
            connection: "other".into(),
            endpoint: "https://example.invalid/v1/responses".into(),
            model: "different".into(),
        },
        reopened.restored_history().entries(),
    )
    .unwrap();
    let portable = json!(responses).to_string();
    assert!(portable.contains("verified pixels") && portable.contains("toolu_one"));
    assert!(!portable.contains("never-print-fixture-signature"));
    assert!(!portable.contains("after-tool-image-fixture"));
    let mut fresh = Agent::with_tool_executor(
        AnthropicModel::new(config).unwrap(),
        DeclaredTool::empty(),
        limits,
        identity("reopened"),
    )
    .with_thread_store(reopened)
    .unwrap();
    assert_eq!(
        fresh.run_turn("continue").await.unwrap().content(),
        "Continued after reopen."
    );
    let actual = peer.join().unwrap();
    assert_eq!(actual.len(), 3);
    for (headers, _) in &actual {
        let headers = headers.to_ascii_lowercase();
        assert!(headers.starts_with("post /custom/v1/messages "));
        assert!(headers.contains("anthropic-version: 2026-10-21"));
        assert!(headers.contains("x-api-key: fixture-never-real"));
        assert!(!headers.contains("authorization:"));
    }
    let initial = &actual[0].1;
    let followup = &actual[1].1;
    assert_eq!(initial["system"], followup["system"]);
    assert_eq!(initial["tools"], followup["tools"]);
    assert_eq!(initial["tools"][0]["name"], "inspect_fixture");
    assert_eq!(
        initial["system"][0]["cache_control"],
        json!({"type":"ephemeral"})
    );
    assert_eq!(
        initial["thinking"],
        json!({"type":"enabled","budget_tokens":1024})
    );
    let prior_user_image = initial["messages"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|m| m["content"].as_array().unwrap())
        .find(|block| block["type"] == "image");
    assert_eq!(
        prior_user_image.map(|block| block["source"]["media_type"].as_str().unwrap()),
        user_png.then_some("image/png")
    );
    let messages = followup["messages"].as_array().unwrap();
    let assistant = messages.iter().find(|m| m["role"] == "assistant").unwrap();
    assert_eq!(assistant["content"], json!(signed_call()));
    let result = &messages.last().unwrap()["content"][0];
    assert_eq!(result["type"], "tool_result");
    assert_eq!(result["tool_use_id"], "toolu_one");
    assert_eq!(
        result["content"][0],
        json!({"type":"text","text":"verified pixels"})
    );
    assert_eq!(result["content"][1]["type"], "image");
    assert_eq!(result["content"][1]["source"]["type"], "base64");
    let cold = actual[2].1.to_string();
    assert_eq!(cold.contains("never-print-fixture-signature"), !user_png);
    assert_eq!(cold.contains("never-print-fixture-redacted"), !user_png);
    assert!(!cold.contains("after-tool-image-fixture"));
    assert!(!cold.contains("\"type\":\"image\""));
    assert!(cold.contains("verified pixels") && cold.contains("toolu_one"));
    assert!(!std::fs::read_to_string(path).unwrap().contains(PIXEL));
}

#[tokio::test]
async fn matching_cold_text_route_keeps_signature_then_compaction_rebuilds_without_it() {
    let (base, peer) = mock_sse_sequence(vec![
        wire_reply(&signed_call(), "tool_use"),
        final_reply("original answer"),
        final_reply("same route recovered"),
        final_reply("summary for recovery"),
        final_reply("continued after compact"),
    ]);
    let config = config(&base);
    let (_root, path, store) = fixture();
    let limits = AgentLimits::new(3, 1024 * 1024).unwrap();
    let mut first = Agent::with_tool_executor(
        AnthropicModel::new(config.clone()).unwrap(),
        DeclaredTool::once(ToolResult::success("old tool result")),
        limits,
        identity("initial"),
    )
    .with_thread_store(store)
    .unwrap();
    assert_eq!(
        first.run_turn("inspect this").await.unwrap().content(),
        "original answer"
    );
    drop(first);
    let mut second = Agent::with_tool_executor(
        AnthropicModel::new(config.clone()).unwrap(),
        DeclaredTool::empty(),
        limits,
        identity("reopened"),
    )
    .with_auto_compactor(
        ModelCompactor::new(AnthropicModel::new(config).unwrap()),
        500_000,
    )
    .unwrap()
    .with_thread_store(JsonlThreadStore::open(&path).unwrap())
    .unwrap();
    assert_eq!(
        second.run_turn("continue").await.unwrap().content(),
        "same route recovered"
    );
    second
        .run_compaction(&TurnCancellation::new())
        .await
        .unwrap();
    assert_eq!(
        second
            .run_turn("resume once compacted")
            .await
            .unwrap()
            .content(),
        "continued after compact"
    );
    let actual = peer.join().unwrap();
    assert!(
        actual[2]
            .1
            .to_string()
            .contains("never-print-fixture-signature")
    );
    let sampled = actual[4].1.to_string();
    assert!(sampled.contains("summary for recovery"));
    assert!(!sampled.contains("never-print-fixture-signature"));
    assert!(!sampled.contains("never-print-fixture-redacted"));
    let journal = std::fs::read_to_string(&path).unwrap();
    assert!(journal.contains("never-print-fixture-signature"));
    assert_eq!(
        journal.matches(r#""event":"function_call_output""#).count(),
        1
    );
}

#[test]
fn encoded_attachment_budget_and_unknown_capability_fail_before_http() {
    let pixels = PreparedUserImage::prepare(&STANDARD.decode(PIXEL).unwrap()).unwrap();
    let history = vec![HistoryEntry::UserMessageWithImages {
        content: "attached".into(),
        attachments: vec![pixels.reference().clone(); 21],
    }];
    let request = ModelRequest::new("rules".into(), history, vec![])
        .with_user_images(HashMap::from([(0, vec![pixels; 21])]));
    let config = config("http://127.0.0.1:1/v1");
    assert_eq!(
        config.request_body(&request).unwrap_err().kind(),
        ModelErrorKind::RequestRejected
    );
    let config = config.with_image_capabilities(
        Some(crate::ImageInputFormats {
            png: true,
            jpeg: true,
        }),
        false,
    );
    assert_eq!(
        config.request_body(&request).unwrap_err().kind(),
        ModelErrorKind::RequestRejected
    );
}

#[test]
fn sends_full_top_level_tools_and_stable_explicit_cache_anchor_without_other_routers() {
    let config = config("http://127.0.0.1:1/v1")
        .with_thinking(AnthropicThinking::Adaptive {
            effort: Some(AnthropicEffort::High),
        })
        .unwrap();
    let body = |tool: &str| {
        config
            .request_body(&ModelRequest::new(
                "stable instructions".into(),
                vec![HistoryEntry::UserMessage("work".into())],
                vec![crate::ToolSpec::new(
                    tool,
                    "fixture",
                    json!({"type":"object","properties":{}}),
                )],
            ))
            .unwrap()
    };
    let first = body("find_before");
    let changed = body("find_after");
    assert_eq!(first["system"], changed["system"]);
    assert_eq!(first["output_config"]["effort"], "high");
    assert_eq!(first["thinking"]["type"], "adaptive");
    assert_eq!(first["tools"][0]["name"], "find_before");
    assert_eq!(changed["tools"][0]["name"], "find_after");
    assert_eq!(changed["tools"][0]["input_schema"]["type"], "object");
    assert!(changed.get("additional_tools").is_none());
    assert!(!changed.to_string().contains("call_mcp_tool"));
}

fn interrupted_tool_reply(kind: &str) -> String {
    [
        json!({"type":"message_start","message":{"id":"msg_fail","type":"message",
            "role":"assistant","content":[],"stop_reason":null}}),
        json!({"type":"content_block_start","index":0,
            "content_block":{"type":"tool_use","id":"toolu_uncertain","name":"must_not_run","input":{}}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"error","error":{"type":kind,"message":"hidden supplier refusal details"}}),
    ].into_iter().map(sse).collect()
}

#[tokio::test]
async fn stream_overload_retries_only_current_sample_without_reexecuting_committed_tools() {
    let (base, peer) = mock_sse_sequence(vec![
        wire_reply(&signed_call(), "tool_use"),
        interrupted_tool_reply("overloaded_error"),
        final_reply("recovered"),
    ]);
    let (_root, path, store) = fixture();
    let mut agent = Agent::with_tool_executor(
        AnthropicModel::new(config(&base)).unwrap(),
        ScriptedTool::respond_with(ToolResult::success("committed once")),
        AgentLimits::new(3, 1024 * 1024).unwrap(),
        identity("retry"),
    )
    .with_model_request_timing(
        crate::ModelRequestTiming::new(Duration::from_millis(25), Duration::from_secs(4)).unwrap(),
    )
    .with_model_retry_policy(crate::ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
    .unwrap()
    .with_thread_store(store)
    .unwrap();
    assert_eq!(
        agent.run_turn("inspect").await.unwrap().content(),
        "recovered"
    );
    let (_, executor, _, _) = agent.into_components();
    assert_eq!(executor.received_invocations().len(), 1);
    let actual = peer.join().unwrap();
    assert_eq!(actual[1].1, actual[2].1);
    assert!(actual[2].1.to_string().contains("committed once"));
    assert!(
        !std::fs::read_to_string(path)
            .unwrap()
            .contains("toolu_uncertain")
    );
}

#[tokio::test]
async fn output_limit_keeps_usage_without_executing_or_replaying_a_truncated_tool() {
    let truncated: String = [
        json!({"type":"message_start","message":{"id":"msg_limit","type":"message",
            "role":"assistant","content":[],"stop_reason":null,
            "usage":{"input_tokens":5,"output_tokens":0,"cache_read_input_tokens":3,
                     "cache_creation_input_tokens":7}}}),
        json!({"type":"content_block_start","index":0,
            "content_block":{"type":"text","text":"unfinished response"}}),
        json!({"type":"content_block_stop","index":0}),
        json!({"type":"content_block_start","index":1,
            "content_block":{"type":"tool_use","id":"toolu_truncated","name":"must_not_run","input":{}}}),
        json!({"type":"content_block_delta","index":1,
            "delta":{"type":"input_json_delta","partial_json":"{\"path\":"}}),
        json!({"type":"content_block_stop","index":1}),
        json!({"type":"message_delta","delta":{"stop_reason":"max_tokens"},
            "usage":{"output_tokens":16384}}),
        json!({"type":"message_stop"}),
    ].into_iter().map(sse).collect();
    let (base, peer) = mock_sse_sequence(vec![truncated, final_reply("continued safely")]);
    let (_root, path, store) = fixture();
    let mut agent = Agent::with_tool_executor(
        AnthropicModel::new(config(&base)).unwrap(),
        ScriptedTool::respond_with(ToolResult::success("must not run")),
        AgentLimits::new(3, 1024 * 1024).unwrap(),
        identity("limit"),
    )
    .with_thread_store(store)
    .unwrap();
    assert!(matches!(
        agent.run_turn("inspect").await,
        Err(crate::TurnError::Model {
            kind: ModelErrorKind::RequestRejected,
            reason: Some(crate::ModelErrorReason::OutputLimitReached),
            ..
        })
    ));
    let first_log = std::fs::read_to_string(&path).unwrap();
    assert!(!first_log.contains("toolu_truncated"));
    assert!(!first_log.contains("unfinished response"));
    assert_eq!(
        first_log
            .lines()
            .filter(|line| {
                serde_json::from_str::<Value>(line).unwrap()["event"] == "model_usage_recorded"
            })
            .count(),
        1
    );
    assert_eq!(
        agent.run_turn("continue").await.unwrap().content(),
        "continued safely"
    );
    let (_, executor, _, _) = agent.into_components();
    assert!(executor.received_invocations().is_empty());
    let requests = peer.join().unwrap();
    assert_eq!(requests.len(), 2);
    let continuation = requests[1].1.to_string();
    assert!(!continuation.contains("toolu_truncated"));
    assert!(!continuation.contains("unfinished response"));
    let restored = JsonlThreadStore::open(path).unwrap();
    assert_eq!(restored.usage_snapshot().requests, 2);
    assert_eq!(restored.usage_snapshot().input_tokens, 30);
    assert_eq!(restored.usage_snapshot().output_tokens, 16393);
}

#[tokio::test]
async fn stop_after_sse_error_does_not_retry_or_commit_an_announced_tool() {
    use crate::{ObservationDeliveryError, RunObservation, RunObserver, TraceEvent, TurnError};
    struct CancelOnRetry(TurnCancellation);
    impl RunObserver for CancelOnRetry {
        fn observe(&mut self, view: &RunObservation) -> Result<(), ObservationDeliveryError> {
            if matches!(view, RunObservation::Trace(record)
                if matches!(record.event(), TraceEvent::ModelRetryScheduled{..}))
            {
                self.0.cancel();
            }
            Ok(())
        }
    }
    let (base, peer) = mock_sse_sequence(vec![interrupted_tool_reply("overloaded_error")]);
    let (_root, path, store) = fixture();
    let cancel = TurnCancellation::new();
    let mut agent = Agent::with_tool_executor(
        AnthropicModel::new(config(&base)).unwrap(),
        ScriptedTool::respond_with(ToolResult::success("must not run")),
        AgentLimits::new(3, 1024 * 1024).unwrap(),
        identity("stop"),
    )
    .with_model_request_timing(
        crate::ModelRequestTiming::new(Duration::from_millis(25), Duration::from_secs(4)).unwrap(),
    )
    .with_model_retry_policy(crate::ModelRetryPolicy::new(2, Duration::from_secs(1)).unwrap())
    .unwrap()
    .with_run_observer(CancelOnRetry(cancel.clone()))
    .with_thread_store(store)
    .unwrap();
    assert!(matches!(
        agent
            .run_turn_with_cancellation("stop fixture", &cancel)
            .await,
        Err(TurnError::Cancelled)
    ));
    let (_, executor, _, _) = agent.into_components();
    assert!(executor.received_invocations().is_empty());
    assert_eq!(peer.join().unwrap().len(), 1);
    assert!(
        !std::fs::read_to_string(path)
            .unwrap()
            .contains("toolu_uncertain")
    );
}

#[tokio::test]
async fn actual_http_spend_cap_is_not_retryable_and_provider_detail_is_not_exposed() {
    let (base, peer) = super::super::configured::wire_tests::mock_json(
        json!({"type":"error","error":{"type":"rate_limit_error","message":"private upstream detail",
              "details":{"error_code":"enforced_spend_limit_reached"}}}).to_string(), 429
    );
    let mut model = AnthropicModel::new(config(&base)).unwrap();
    let error = model
        .sample(ModelRequest::new(
            "rules".into(),
            vec![HistoryEntry::UserMessage("hello".into())],
            vec![],
        ))
        .await
        .unwrap_err();
    assert!(!error.is_retryable());
    assert_eq!(error.kind(), ModelErrorKind::RequestRejected);
    assert_eq!(
        error.reason(),
        Some(crate::ModelErrorReason::ProviderQuotaExhausted)
    );
    assert!(matches!(
        error.facts(),
        Some(crate::ModelFailureFacts::HttpStatus(429))
    ));
    assert!(!format!("{error:?}").contains("private upstream detail"));
    peer.join().unwrap();
}

#[tokio::test]
async fn changed_top_level_tools_strip_signatures_without_detaching_historical_results() {
    use crate::{CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, ToolSpec};
    let (base, peer) = mock_sse_sequence(vec![wire_reply(&signed_call(), "tool_use")]);
    let config = config(&base);
    let tool = |label: &str| {
        ToolSpec::new(
            "inspect_fixture",
            label,
            json!({"type":"object","properties":{}}),
        )
    };
    let question = HistoryEntry::UserMessage("work".into());
    let original = ModelRequest::new(
        "rules".into(),
        vec![question.clone()],
        vec![tool("old schema")],
    );
    let mut model = AnthropicModel::new(config.clone()).unwrap();
    let (response, state) = model.sample(original).await.unwrap().into_assistant_parts();
    assert!(matches!(response, ModelResponse::ToolCalls(_)));
    assert_eq!(peer.join().unwrap().len(), 1);
    let id = CallId::new(1);
    let history = vec![
        question,
        HistoryEntry::FunctionCallBatch(
            FunctionCallBatch::new(vec![FunctionCall::new(
                id,
                ProviderCallId::new("toolu_one"),
                "inspect_fixture",
                "{}",
            )])
            .with_state(state),
        ),
        HistoryEntry::FunctionCallOutput(FunctionCallOutput::failure(id, "real prior denial")),
    ];
    let make = |description| {
        config
            .request_body(&ModelRequest::new(
                "rules".into(),
                history.clone(),
                vec![tool(description)],
            ))
            .unwrap()
    };
    let compatible = make("old schema");
    assert!(
        compatible
            .to_string()
            .contains("never-print-fixture-signature")
    );
    let changed = make("new schema");
    let text = changed.to_string();
    assert!(!text.contains("never-print-fixture-signature"));
    assert!(!text.contains("never-print-fixture-redacted"));
    assert_eq!(changed["tools"][0]["description"], "new schema");
    assert!(!text.contains("\"type\":\"tool_result\""));
    assert!(!text.contains("\"type\":\"tool_use\""));
    assert!(text.contains("Historical tool call toolu_one: inspect_fixture"));
    assert!(text.contains("Historical tool result toolu_one: inspect_fixture, error"));
    assert!(text.contains("real prior denial"));
}

#[tokio::test]
async fn deferred_mcp_host_search_is_an_ordinary_messages_tool() {
    use crate::{CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput};
    let name = crate::tools::MCP_TOOL_SEARCH;
    let loaded_name = "mcp__fixture__get_issue";
    let search = ToolSpec::new(
        name,
        "Find available fixture tools",
        json!({"type":"object","properties":{"query":{"type":"string"}},"required":["query"]}),
    );
    let loaded = ToolSpec::new(
        loaded_name,
        "Get the fixture issue",
        json!({"type":"object","properties":{}}),
    );
    let tool = |id, name, input| {
        wire_reply(
            &[json!({"type":"tool_use","id":id,"name":name,"input":input})],
            "tool_use",
        )
    };
    let (base, peer) = mock_sse_sequence(vec![
        tool("toolu_search", name, json!({"query":"get_issue"})),
        tool("toolu_read", loaded_name, json!({})),
        final_reply("fixture finished"),
    ]);
    let mut model = AnthropicModel::new(config(&base)).unwrap();
    let mut history = vec![HistoryEntry::UserMessage("Get the fixture issue.".into())];
    for (step, (expected, output)) in [(name, "get_issue loaded"), (loaded_name, "fixture result")]
        .into_iter()
        .enumerate()
    {
        let specs = if step == 0 {
            vec![search.clone()]
        } else {
            vec![search.clone(), loaded.clone()]
        };
        let (response, state) = model
            .sample(
                ModelRequest::new("rules".into(), history.clone(), vec![])
                    .with_request_local_tools(specs),
            )
            .await
            .unwrap()
            .into_assistant_parts();
        let ModelResponse::ToolCalls(calls) = response else {
            panic!("expected ordinary tool call")
        };
        let [call] = calls.intents() else {
            panic!("expected one tool call")
        };
        assert_eq!(call.tool_name(), expected);
        let id = CallId::new(step as u64 + 1);
        history.push(HistoryEntry::FunctionCallBatch(
            FunctionCallBatch::new(vec![FunctionCall::new(
                id,
                call.provider_call_id().clone(),
                expected,
                call.arguments(),
            )])
            .with_state(state),
        ));
        history.push(HistoryEntry::FunctionCallOutput(
            FunctionCallOutput::success(id, output),
        ));
    }
    assert_eq!(
        model
            .sample(
                ModelRequest::new("rules".into(), history, vec![])
                    .with_request_local_tools(vec![search, loaded])
            )
            .await
            .unwrap()
            .into_assistant_parts()
            .0,
        ModelResponse::final_text("fixture finished")
    );
    let requests = peer.join().unwrap();
    let names = |body: &Value| {
        body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|spec| spec["name"].as_str().unwrap().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(&requests[0].1), [name]);
    assert_eq!(names(&requests[1].1), [name, loaded_name]);
    assert_eq!(requests[1].1["tools"], requests[2].1["tools"]);
    // Adding a Messages tool changes the frozen native prefix. Historical
    // search Call/Output is carried as an explicit portable historical pair.
    let replay = requests[1].1["messages"].to_string();
    assert!(replay.contains("Historical tool call toolu_search: tool_search"));
    assert!(replay.contains("Historical tool result toolu_search: tool_search"));
    assert!(replay.contains("get_issue loaded"));
    // Once the declarations are stable, native tool_result pairing resumes.
    let replay = requests[2].1["messages"].to_string();
    assert!(replay.contains("\"type\":\"tool_result\""));
    assert!(replay.contains("\"tool_use_id\":\"toolu_read\""));
    assert!(replay.contains("fixture result"));
}

#[test]
fn assistant_tail_can_be_estimated_for_checkpoint_but_cannot_be_sent() {
    let config = config("http://127.0.0.1:1/v1");
    let request = ModelRequest::new(
        String::new(),
        vec![
            HistoryEntry::UserMessage("question".into()),
            HistoryEntry::AssistantMessage("answer".into()),
        ],
        vec![],
    );
    assert!(config.request_body(&request).is_err());
    assert!(
        AnthropicModel::new(config)
            .unwrap()
            .estimate_request_tokens(&request)
            .is_some()
    );
}

#[test]
fn project_memory_is_a_user_message_not_system_authority() {
    let config = AnthropicModelConfig::new(
        "fixture",
        "synthetic".into(),
        1024,
        Duration::from_secs(1),
        Duration::from_secs(1),
    )
    .unwrap();
    let request = ModelRequest::new(
        "fixed".into(),
        vec![HistoryEntry::UserMessage("task".into())],
        vec![],
    )
    .with_memory_context(Some("BOUND_MEMORY_SENTINEL".into()));
    let body = config.request_body(&request).unwrap();
    assert!(!body["system"].to_string().contains("BOUND_MEMORY_SENTINEL"));
    let message = body["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m.to_string().contains("BOUND_MEMORY_SENTINEL"))
        .unwrap();
    assert_eq!(message["role"], "user");
}

#[test]
fn adaptive_effort_preserves_forward_compatible_token_on_wire() {
    let config = config("http://127.0.0.1:1/v1")
        .with_thinking(AnthropicThinking::Adaptive {
            effort: AnthropicEffort::from_token("ultra-fast_v2"),
        })
        .unwrap();
    let body = config
        .request_body(&ModelRequest::new(
            "fixture".into(),
            vec![HistoryEntry::UserMessage("hello".into())],
            vec![],
        ))
        .unwrap();
    assert_eq!(body["output_config"]["effort"], "ultra-fast_v2");
    assert!(AnthropicEffort::from_token("bad level").is_none());
}
