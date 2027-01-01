use super::*;
use crate::model::{ConfiguredModelConfig, ReasoningOptions};
use crate::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, ModelResponse,
    ProviderCallId, ReasoningDialect,
};
use std::time::Duration;

fn config(model: &str, endpoint: &str, key: &str) -> ConfiguredModelConfig {
    ConfiguredModelConfig::new(
        model,
        endpoint,
        ModelAuth::Bearer(key.into()),
        Duration::from_secs(2),
        Duration::from_secs(2),
        8192,
        json!({}),
    )
    .unwrap()
}

fn frame(delta: Value, finish: Option<&str>) -> Value {
    json!({"id":"one","choices":[{"index":0,"delta":delta,"finish_reason":finish}]})
}

fn play(frames: &[Value]) -> Result<ModelSample, ModelError> {
    let mut turn = StreamTurn::default();
    for frame in frames {
        turn.push(&frame.to_string())?;
    }
    turn.finish_with_reasoning(&Default::default(), true)
}

#[test]
fn compatible_ids_bind_partial_calls_without_guessing_positions() {
    let partial = frame(
        json!({"tool_calls":[
            {"index":0,"id":"a","function":{"name":"read","arguments":"{"}},
            {"id":"b","function":{"name":"list","arguments":"{}"}}
        ]}),
        None,
    );
    let finish = |delta: Value| frame(json!({"tool_calls":[delta]}), Some("tool_calls"));
    let last = finish(json!({"id":"a","function":{"arguments":"}"}}));
    let sample = play(&[partial.clone(), last.clone()]).unwrap();
    let ModelResponse::ToolCalls(batch) = sample.into_parts().0 else {
        panic!("expected calls")
    };
    assert_eq!(batch.intents()[0].arguments(), "{}");
    assert_eq!(batch.intents()[1].provider_call_id().as_str(), "b");
    let anonymous = frame(
        json!({"tool_calls":[{"index":0,"function":{"name":"read","arguments":"{"}}]}),
        None,
    );
    assert!(play(&[anonymous.clone(), last]).is_ok());
    let independent = finish(json!({"id":"b","function":{"name":"read","arguments":"{}"}}));
    assert!(play(&[anonymous, independent]).is_err());
    for delta in [
        json!({"function":{"arguments":"}"}}),
        json!({"index":0,"id":"b","function":{"arguments":"}"}}),
        json!({"id":"a","index":1,"function":{"arguments":"}"}}),
        json!({"id":"a","function":{"arguments":"\"a\":1,\"\\u0061\":2}"}}),
    ] {
        assert!(play(&[partial.clone(), finish(delta)]).is_err());
    }
}

#[test]
fn explicit_order_can_arrive_after_id_only_deltas() {
    let start = frame(
        json!({"tool_calls":[
            {"id":"b","function":{"name":"list","arguments":"{}"}},
            {"id":"independent","function":{"name":"read","arguments":"{}"}},
            {"id":"a","function":{"name":"list","arguments":"{}"}}
        ]}),
        None,
    );
    let end = frame(
        json!({"tool_calls":[{"index":1,"id":"b"},{"index":0,"id":"a"}]}),
        Some("tool_calls"),
    );
    let ModelResponse::ToolCalls(batch) = play(&[start, end]).unwrap().into_parts().0 else {
        panic!("expected calls")
    };
    let ids = batch
        .intents()
        .iter()
        .map(|call| call.provider_call_id().as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, ["a", "independent", "b"]);
}

#[test]
fn usage_tails_settle_independent_counts_and_never_reopen_the_reply() {
    let mut done = frame(json!({"content":"ok"}), Some("stop"));
    done["choices"][0]["usage"] =
        json!({"prompt_tokens":6,"completion_tokens":2,"prompt_cache_hit_tokens":0});
    let mut tail = frame(json!({}), Some("stop"));
    tail["model"] = json!("alias");
    tail["usage"] = json!({"prompt_tokens":6,"prompt_tokens_details":{"cache_creation_tokens":1}});
    let (_, usage) = play(&[done.clone(), tail.clone(), tail.clone()])
        .unwrap()
        .into_parts();
    assert_eq!(
        usage,
        Some(TokenUsage::with_cached_and_write(6, Some(0), Some(1), 2))
    );
    let mut conflict = tail.clone();
    conflict["usage"]["completion_tokens"] = json!(3);
    let partial = play(&[done.clone(), conflict]).unwrap();
    assert_eq!(partial.context_input(), Some(6));
    assert_eq!(
        partial.into_parts().1,
        Some(TokenUsage::with_cached_and_write(6, Some(0), Some(1), 3))
    );
    for bad in [
        json!({"id":"other","choices":[]}),
        json!({"object":"text_completion","choices":[]}),
        json!({"choices":[],"delta":{"content":"more"}}),
        json!({"choices":[{"delta":{"tool_calls":[{}]},"finish_reason":"stop"}],"usage":{"total_tokens":8}}),
        json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":{"total_tokens":8}}),
    ] {
        assert!(play(&[done.clone(), bad]).is_err());
    }
}

#[test]
fn confirmed_context_overflow_keeps_compaction_signal_and_metered_usage() {
    for code in ["context_length_exceeded", "context_window_exceeded"] {
        let overflow =
            json!({"error":{"code":code},"usage":{"prompt_tokens":100,"completion_tokens":5}});
        for delta in [
            json!({"role":"assistant"}),
            json!({"content":"partial"}),
            json!({"reasoning_content":"private"}),
            json!({"tool_calls":[{"id":"a"}]}),
        ] {
            let mut turn = StreamTurn::default();
            turn.push(&frame(delta, None).to_string()).unwrap();
            let error = turn.push(&overflow.to_string()).unwrap_err();
            assert!(error.can_compact_input());
            assert_eq!(
                error.reason(),
                Some(ModelErrorReason::ContextWindowExceeded)
            );
            assert_eq!(turn.usage.result(), Some(TokenUsage::new(100, 5)));
        }
        // Error and business content in the same frame remain contradictory.
        let contradictory =
            json!({"error":{"code":code},"choices":[{"index":0,"delta":{"content":"wrong"}}]});
        let error = StreamTurn::default()
            .push(&contradictory.to_string())
            .unwrap_err();
        assert!(!error.can_compact_input());
    }
}

#[test]
fn named_error_and_corrupt_bytes_are_not_accepted_as_chat() {
    let mut decoder = SseDecoder {
        chat: true,
        ..Default::default()
    };
    let frames = decoder
        .push(b"event: error\rdata: {\"choices\":[]}\r\r")
        .unwrap();
    assert_eq!(frames.len(), 1);
    assert!(StreamTurn::default().push(&frames[0]).is_err());
    let mut decoder = SseDecoder::default();
    assert!(decoder.push(b"data: \xff\r\r").is_err());
    let mut decoder = SseDecoder::default();
    assert_eq!(decoder.push(b"data: a\r\r").unwrap(), ["a"]);
    assert!(decoder.is_complete());
    let mut turn = StreamTurn::default();
    assert!(turn.push(r#"{"choices":[],"\u0063hoices":[]}"#).is_err());
}

#[test]
fn chat_decoder_preserves_complete_metered_prefix_before_bad_utf8() {
    let mut decoder = SseDecoder {
        chat: true,
        ..Default::default()
    };
    let mut frames = Vec::new();
    let body = b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":9,\"completion_tokens\":2}}\n\ndata: \xff\n\n";
    assert!(decoder.push_into(body, &mut frames).is_err());
    assert_eq!(frames.len(), 1);
    let mut turn = StreamTurn::default();
    turn.push(&frames[0]).unwrap();
    assert_eq!(turn.usage.result(), Some(TokenUsage::new(9, 2)));
}

#[test]
fn clean_eof_requires_only_finished_content_and_retains_explicit_minimax_error() {
    let options = ReasoningOptions {
        dialect: Some(ReasoningDialect::Minimax),
        ..Default::default()
    };
    for (dialect, status, ok) in [
        (options.dialect, Some(0), true),
        (options.dialect, None, true),
        (options.dialect, Some(1), false),
        (None, Some(0), true),
        (None, None, true),
    ] {
        let mut turn = StreamTurn {
            dialect,
            ..Default::default()
        };
        turn.push(&frame(json!({"content":"ok"}), Some("stop")).to_string())
            .unwrap();
        let res = if let Some(code) = status {
            turn.push(&json!({"choices":[],"base_resp":{"status_code":code}}).to_string())
        } else {
            Ok(())
        };
        assert_eq!(res.and_then(|_| turn.finish(&options, false)).is_ok(), ok);
    }
    let refusal = frame(
        json!({"refusal":"no","tool_calls":[{"id":"a","function":{"name":"read","arguments":"{}"}}]}),
        Some("tool_calls"),
    );
    assert_eq!(
        play(&[refusal]).unwrap_err().kind(),
        ModelErrorKind::RequestRejected
    );
}

#[test]
fn signed_parallel_calls_round_trip_only_under_the_original_chat_scope() {
    let cfg = config("alias", "https://gateway.example/v1", "first");
    let mut turn = StreamTurn {
        scope: Some(cfg.chat_scope(None)),
        ..Default::default()
    };
    turn.push(&frame(json!({"role":"assistant","content":"calling","extra_content":{"google":{"thought_signature":"message-secret"}},
         "tool_calls":[
            {"id":"a","function":{"name":"read","arguments":"{}"},"extra_content":{"google":{"thought_signature":"tool-secret"}}},
            {"id":"b","function":{"name":"read","arguments":"{}"}}
         ]}),Some("stop")).to_string()).unwrap();
    let (_, saved) = turn
        .finish(&Default::default(), true)
        .unwrap()
        .into_parts()
        .0
        .into_assistant_parts();
    assert!(!format!("{saved:?}").contains("-secret"));
    assert!(saved.public_transcript(true).chat.is_none());
    let cold =
        serde_json::from_str::<crate::AssistantState>(&serde_json::to_string(&saved).unwrap())
            .unwrap();
    let batch = FunctionCallBatch::new(vec![
        FunctionCall::new(CallId::new(1), ProviderCallId::new("a"), "read", "{}"),
        FunctionCall::new(CallId::new(2), ProviderCallId::new("b"), "read", "{}"),
    ])
    .with_state(cold);
    let request = ModelRequest::new(
        "test".into(),
        vec![
            HistoryEntry::AssistantMessage("previous".into()),
            HistoryEntry::FunctionCallBatch(batch),
            HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(CallId::new(1), "ok")),
            HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(CallId::new(2), "ok")),
        ],
        vec![],
    );
    let body = custom_body(&request, &cfg).unwrap();
    let assistant = &body["messages"][2];
    assert_eq!(
        assistant["extra_content"]["google"]["thought_signature"],
        "message-secret"
    );
    assert_eq!(
        assistant["tool_calls"][0]["extra_content"]["google"]["thought_signature"],
        "tool-secret"
    );
    assert!(assistant["tool_calls"][1].get("extra_content").is_none());
    for other in [
        config("alias", "https://gateway.example/v1", "other"),
        config("alias", "https://other.example/v1", "first"),
        config("another", "https://gateway.example/v1", "first"),
    ] {
        assert!(
            !custom_body(&request, &other)
                .unwrap()
                .to_string()
                .contains("-secret")
        );
    }
}

#[test]
fn only_official_custom_chat_budgets_use_the_openai_family_key() {
    let request = ModelRequest::new("test".into(), vec![], vec![]);
    for (endpoint, model, completion) in [
        ("https://api.openai.com/v1", "gpt-5.1-codex-max", true),
        ("https://api.openai.com/v1", "o3", true),
        ("https://api.openai.com/v1", "o30", false),
        ("https://api.openai.com/v1", "gpt.5", false),
        ("https://gateway.example/v1", "o3", false),
    ] {
        let body = custom_body(&request, &config(model, endpoint, "key")).unwrap();
        assert_eq!(body["model"], model);
        assert_eq!(body.get("max_completion_tokens").is_some(), completion);
        assert_eq!(body.get("max_tokens").is_some(), !completion);
    }
}
