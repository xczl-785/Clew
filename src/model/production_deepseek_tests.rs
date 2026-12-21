use super::*;
use crate::model::configured::wire_tests::{mock_sse_sequence, sse};
use crate::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, ProviderCallId,
    ReasoningOptions, ReasoningPolicy,
};
use serde_json::{Value, json};
use std::time::Duration;

fn config(url: &str, policy: ReasoningPolicy) -> SdkModelConfig {
    SdkModelConfig::new(
        SdkProvider::DeepSeek,
        ConfiguredModelConfig::new(
            "deepseek-flash",
            url,
            ModelAuth::Bearer("fixture-key".into()),
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({}),
        )
        .unwrap()
        .with_protocol(ModelProtocol::Responses)
        .with_reasoning(ReasoningOptions {
            dialect: None,
            policy,
        })
        .unwrap(),
    )
    .unwrap()
}

fn terminal(id: &str, output: Value) -> String {
    sse(
        json!({"type":"response.completed", "response":{"id":id,"status":"completed","output":output,"usage":{"input_tokens":123,"output_tokens":7,"input_tokens_details":{"cached_tokens":100}}}}),
    )
}

#[test]
fn deepseek_responses_config_accepts_off_default_and_real_effort_only() {
    for policy in [
        ReasoningPolicy::Off,
        ReasoningPolicy::ServiceDefault,
        ReasoningPolicy::Enabled {
            effort: Some("high".into()),
        },
    ] {
        let frozen = config("https://api.deepseek.com/v1/", policy.clone());
        assert_eq!(frozen.transport.protocol(), ModelProtocol::Responses);
        assert_eq!(frozen.transport.reasoning.policy, policy);
        assert_eq!(frozen.transport.base_url, "https://api.deepseek.com/");
        let request = ModelRequest::new(
            "host policy".into(),
            vec![HistoryEntry::UserMessage("hello".into())],
            vec![],
        )
        .with_cache_root_thread_id(Some("cache-root".into()));
        let body = crate::model::sdk_stream::request_body(
            &request,
            &frozen.transport,
            SdkProvider::DeepSeek,
        )
        .unwrap();
        assert!(
            body.get("include").is_none()
                && body.get("prompt_cache_key").is_none()
                && body.get("store").is_none()
        );
        match policy {
            ReasoningPolicy::Off => assert_eq!(body["reasoning"]["effort"], "none"),
            ReasoningPolicy::ServiceDefault => assert!(body.get("reasoning").is_none()),
            ReasoningPolicy::Enabled { .. } => assert_eq!(body["reasoning"]["effort"], "high"),
        }
    }
    let mut invalid = config("http://127.0.0.1/v1/", ReasoningPolicy::Off).transport;
    invalid.reasoning.policy = ReasoningPolicy::Enabled {
        effort: Some("medium".into()),
    };
    assert!(SdkModelConfig::new(SdkProvider::DeepSeek, invalid).is_err());
}

#[tokio::test]
async fn deepseek_automatic_and_explicit_chat_send_different_real_requests() {
    use crate::{
        Agent, AgentLimits, JsonlThreadStore, RepositoryBinding, SessionIdentity, ToolRegistry,
    };
    let provider = SdkProvider::DeepSeek;
    let id = "deepseek-v4-pro";
    let case = tempfile::tempdir().unwrap();
    let repo_path = case.path().join("repo");
    std::fs::create_dir_all(&repo_path).unwrap();
    let repository = RepositoryBinding::new(repo_path).unwrap();
    std::fs::write(
        repository.root().join("fixture.txt"),
        "persisted fixture evidence",
    )
    .unwrap();
    let journal = case.path().join("history.jsonl");
    let store = JsonlThreadStore::create(&journal, "protocol-fixture", &repository).unwrap();
    let (old_url, old_peer) = mock_sse_sequence(vec![
        terminal(
            "earlier-call",
            json!([
                {"type":"reasoning","id":"old-native-reasoning-id","content":[{"type":"reasoning_text","text":"earlier reasoning text"}]},
                {"type":"function_call","id":"old-function","call_id":"old-call",
                 "name":"read_file","arguments":"{\"path\":\"fixture.txt\",\"start_line\":1,\"end_line\":1}"}
            ]),
        ),
        terminal(
            "earlier-answer",
            json!([{
                "type":"message","id":"old-reply","role":"assistant",
                "content":[{"type":"output_text","text":"used fixture"}]
            }]),
        ),
    ]);
    let mut old = Agent::with_tool_executor(
        ProductionModel::new(ProductionModelConfig::Sdk(config(
            &old_url,
            ReasoningPolicy::Enabled {
                effort: Some("high".into()),
            },
        ))),
        ToolRegistry::new(repository),
        AgentLimits::new(2, 1024 * 1024).unwrap(),
        SessionIdentity::new("protocol-fixture", "old-session").unwrap(),
    )
    .with_thread_store(store)
    .unwrap();
    old.run_turn("read fixture.txt").await.unwrap();
    drop(old);
    let before_switch = old_peer.join().unwrap();
    assert_eq!(before_switch.len(), 2);
    assert!(
        before_switch[1]
            .1
            .to_string()
            .contains("persisted fixture evidence")
    );
    let original = std::fs::read(&journal).unwrap();
    let reopened = JsonlThreadStore::open(&journal).unwrap();
    assert!(
        reopened
            .restored_history()
            .entries()
            .iter()
            .any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
    );
    let mut restored = reopened.restored_history().entries().to_vec();
    restored.push(HistoryEntry::UserMessage("summarize the evidence".into()));

    let (base, peer) = mock_sse_sequence(vec![
        terminal(
            "fixture-responses",
            json!([{
                "type":"message","id":"reply","role":"assistant",
                "content":[{"type":"output_text","text":"responses"}]
            }]),
        ),
        sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"chat"},"finish_reason":"stop"}]}),
        ) + "data: [DONE]\n\n",
    ]);
    let selected = provider.automatic_protocol(id, provider.endpoint());
    assert_eq!(selected, ModelProtocol::Responses);
    for protocol in [selected, ModelProtocol::ChatCompletions] {
        let transport = ConfiguredModelConfig::new(
            id,
            provider.endpoint(),
            ModelAuth::Bearer("synthetic".into()),
            Duration::from_secs(2),
            Duration::from_secs(3),
            512,
            json!({}),
        )
        .unwrap()
        .with_protocol(protocol);
        let config = SdkModelConfig::new(provider, transport).unwrap();
        // Resolve the official route first; substitute the isolated peer only at
        // the transport boundary, without suggesting a proxy automatically opts in.
        let url = reqwest::Url::parse(&format!("{base}/")).unwrap();
        let mut model =
            ProductionModel::Sdk(SdkModel::with_transport_url(config, false, true, url));
        model
            .sample(ModelRequest::new("rules".into(), restored.clone(), vec![]))
            .await
            .unwrap();
    }
    let actual = peer.join().unwrap();
    for (_, body) in &actual {
        let wire = body.to_string();
        assert!(wire.contains("persisted fixture evidence"));
        // The native response object stays scoped to the original connection.
        // Our existing portable projection may keep its allowed plaintext.
        assert!(!wire.contains("old-native-reasoning-id"));
        assert!(!wire.contains("old-function"));
    }
    let input = actual[0].1["input"].as_array().unwrap();
    assert!(!input.iter().any(|item| item["type"] == "reasoning"));
    let response_call = input
        .iter()
        .find(|item| item["type"] == "function_call")
        .unwrap();
    let response_output = input
        .iter()
        .find(|item| item["type"] == "function_call_output")
        .unwrap();
    assert_eq!(response_call["call_id"], response_output["call_id"]);
    let messages = actual[1].1["messages"].as_array().unwrap();
    let chat_call = messages
        .iter()
        .find(|item| item["tool_calls"].is_array())
        .unwrap();
    let chat_output = messages.iter().find(|item| item["role"] == "tool").unwrap();
    assert_eq!(
        chat_call["tool_calls"][0]["id"],
        chat_output["tool_call_id"]
    );
    assert_eq!(std::fs::read(&journal).unwrap(), original);
    assert_eq!(
        actual[0].0.lines().next(),
        Some("POST /custom/v1/responses HTTP/1.1")
    );
    assert!(actual[0].1.get("input").is_some() && actual[0].1.get("messages").is_none());
    assert_eq!(
        actual[1].0.lines().next(),
        Some("POST /custom/v1/chat/completions HTTP/1.1")
    );
    assert!(actual[1].1.get("messages").is_some() && actual[1].1.get("input").is_none());
}

#[tokio::test]
async fn deepseek_responses_phase_update_survives_stream_and_next_request() {
    let item = json!({"type":"message","id":"m","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer"}]});
    let mut snapshot = item.clone();
    snapshot["content"][0]["annotations"] =
        json!([{"type":"url_citation","url":"https://example.invalid"}]);
    let body = sse(
        json!({"type":"response.output_item.added","output_index":0,"item":{"id":"m","type":"message","role":"assistant","phase":"commentary","content":[]}}),
    ) + &sse(
        json!({"type":"response.output_text.delta","output_index":0,"item_id":"m","content_index":0,"delta":"answer"}),
    ) + &sse(json!({"type":"response.output_item.done","output_index":0,"item":item}))
        + &terminal("first", json!([snapshot]));
    let (url, worker) = mock_sse_sequence(vec![
        body,
        terminal(
            "second",
            json!([{"type":"message","id":"n","role":"assistant","content":[{"type":"output_text","text":"ok"}]}]),
        ),
    ]);
    let mut model = ProductionModel::new(ProductionModelConfig::Sdk(config(
        &url,
        ReasoningPolicy::Enabled {
            effort: Some("low".into()),
        },
    )));
    let mut history = vec![HistoryEntry::UserMessage("hello".into())];
    let response = model
        .sample(ModelRequest::new("rules".into(), history.clone(), vec![]))
        .await
        .unwrap();
    let (reply, state) = response.into_assistant_parts();
    assert_eq!(reply, ModelResponse::final_text("answer"));
    history.push(HistoryEntry::AssistantMessageWithState {
        content: "answer".into(),
        state,
    });
    history.push(HistoryEntry::UserMessage("again".into()));
    model
        .sample(ModelRequest::new("rules".into(), history, vec![]))
        .await
        .unwrap();
    let requests = worker.join().unwrap();
    assert!(requests[1].1["input"].as_array().unwrap().contains(&item));
}

#[tokio::test]
async fn deepseek_responses_tools_replay_exact_plaintext_state_and_host_roles() {
    let reasoning = json!({"type":"reasoning","id":"reason-1","content":[{"type":"reasoning_text","text":"private continuation"}]});
    let calls = json!([
        reasoning.clone(),
        {"type":"function_call","id":"item-a","call_id":"call-a","name":"read_file","arguments":"{}"},
        {"type":"function_call","id":"item-b","call_id":"call-b","name":"read_file","arguments":"{}"}
    ]);
    let final_output = json!([{ "type":"message","id":"answer","role":"assistant","content":[{"type":"output_text","text":"done"}]}]);
    let (url, worker) = mock_sse_sequence(vec![
        terminal("reply-1", calls),
        terminal("reply-2", final_output),
    ]);
    let mut model = ProductionModel::new(ProductionModelConfig::Sdk(config(
        &url,
        ReasoningPolicy::Enabled {
            effort: Some("high".into()),
        },
    )));
    let update = crate::world_state::WorldStateSnapshot {
        sections: std::collections::BTreeMap::from([(
            crate::world_state::WorldStateSectionId::Permissions,
            "new host policy".into(),
        )]),
        tool_catalog: None,
        tool_prefix: None,
        tool_prefix_replacements_blocked: false,
        project_rules: None,
    }
    .full_update();
    let host_update = update.render();
    let history = vec![
        HistoryEntry::CompactionSummary("previous facts".into()),
        HistoryEntry::UserMessage("inspect".into()),
        HistoryEntry::WorldState(update),
    ];
    let tools = vec![crate::ToolSpec::new(
        "read_file",
        "read source",
        json!({"type":"object","properties":{}}),
    )];
    let req = ModelRequest::new("host policy".into(), history.clone(), tools.clone())
        .with_cache_root_thread_id(Some("thread-root".into()));
    let sample = model.sample_with_usage(req).await.unwrap();
    assert_eq!(sample.usage.unwrap().input_tokens(), 123);
    let (reply, state) = sample.response.into_assistant_parts();
    let ModelResponse::ToolCalls(batch) = reply else {
        panic!("complete batch")
    };
    assert_eq!(batch.len(), 2);
    assert!(state.responses.is_some());
    let restored: crate::AssistantState =
        serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
    let mut next = history;
    next.push(HistoryEntry::FunctionCallBatch(
        FunctionCallBatch::new(vec![
            FunctionCall::new(
                CallId::new(1),
                ProviderCallId::new("call-a"),
                "read_file",
                "{}",
            ),
            FunctionCall::new(
                CallId::new(2),
                ProviderCallId::new("call-b"),
                "read_file",
                "{}",
            ),
        ])
        .with_state(restored),
    ));
    next.push(HistoryEntry::FunctionCallOutput(
        FunctionCallOutput::success(CallId::new(1), "first"),
    ));
    next.push(HistoryEntry::FunctionCallOutput(
        FunctionCallOutput::success(CallId::new(2), "second"),
    ));
    let final_reply = model
        .sample(ModelRequest::new("host policy".into(), next, tools))
        .await
        .unwrap();
    assert_eq!(
        final_reply.into_assistant_parts().0,
        ModelResponse::final_text("done")
    );
    let requests = worker.join().unwrap();
    for (headers, body) in &requests {
        assert!(headers.starts_with("POST /custom/v1/responses "));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-key")
        );
        assert!(body.get("prompt_cache_key").is_none());
        assert!(body.get("include").is_none());
        assert!(body.get("store").is_none());
        assert_eq!(body["reasoning"]["effort"], "high");
        assert_eq!(body["input"][0]["role"], "system");
        let summary = body["input"][0]["content"].as_str().unwrap();
        assert!(summary.contains("model-generated compaction summary"));
        assert!(summary.ends_with("> previous facts"));
        assert_eq!(body["input"][1]["role"], "user");
        assert_eq!(body["input"][2]["role"], "system");
        assert_eq!(body["input"][2]["content"], host_update);
        assert_eq!(body["tools"][0]["name"], "read_file");
    }
    let input = requests[1].1["input"].as_array().unwrap();
    assert!(input.contains(&reasoning));
    assert_eq!(
        input
            .iter()
            .filter(|v| v["type"] == "function_call")
            .count(),
        2
    );
    assert_eq!(
        input
            .iter()
            .filter(|v| v["type"] == "function_call_output")
            .count(),
        2
    );
}
