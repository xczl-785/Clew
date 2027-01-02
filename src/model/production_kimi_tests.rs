use super::*;
use crate::model::configured::wire_tests::{mock_sse_sequence, sse};
use crate::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, ProviderCallId,
    ReasoningOptions, ReasoningPolicy,
};
use serde_json::{Value, json};
use std::time::Duration;

fn config(url: &str) -> SdkModelConfig {
    SdkModelConfig::new(
        SdkProvider::Kimi,
        ConfiguredModelConfig::new(
            "kimi-k3.1-pro",
            url,
            ModelAuth::Bearer("fixture-kimi-key".into()),
            Duration::from_secs(2),
            Duration::from_secs(3),
            8192,
            json!({}),
        )
        .unwrap()
        .with_protocol(ModelProtocol::Responses)
        .with_reasoning(ReasoningOptions {
            dialect: None,
            policy: ReasoningPolicy::ServiceDefault,
        })
        .unwrap(),
    )
    .unwrap()
}

fn completed(id: &str, output: Value) -> String {
    sse(
        json!({"type":"response.completed","response":{"id":id,"status":"completed","output":output,"usage":{"input_tokens":123,"output_tokens":7,"input_tokens_details":{"cached_tokens":100,"cache_write_tokens":10}}}}),
    )
}

#[test]
fn kimi_sdk_accepts_provider_model_and_effort_names_but_rejects_off() {
    let mut transport = config("http://127.0.0.1/v1").transport;
    transport.reasoning.policy = ReasoningPolicy::Off;
    assert!(SdkModelConfig::new(SdkProvider::Kimi, transport.clone()).is_err());
    for effort in ["high", "medium", "future-tier_1"] {
        transport.reasoning.policy = ReasoningPolicy::Enabled {
            effort: Some(effort.into()),
        };
        let frozen = SdkModelConfig::new(SdkProvider::Kimi, transport.clone()).unwrap();
        let request = ModelRequest::new(
            "instructions".into(),
            vec![HistoryEntry::UserMessage("hello".into())],
            vec![],
        );
        let body =
            crate::model::sdk_stream::request_body(&request, &frozen.transport, SdkProvider::Kimi)
                .unwrap();
        assert_eq!(body["reasoning"]["effort"], effort);
    }
    transport.model_name = "unknown-kimi-model".into();
    assert!(SdkModelConfig::new(SdkProvider::Kimi, transport.clone()).is_ok());
    transport.reasoning.policy = ReasoningPolicy::Enabled {
        effort: Some("invalid token".into()),
    };
    assert!(SdkModelConfig::new(SdkProvider::Kimi, transport).is_err());
}

#[tokio::test]
async fn kimi_responses_replay_summary_and_tool_ids_without_openai_optional_fields() {
    let reason = json!({"type":"reasoning","id":"reason-kimi","summary":[{"type":"summary_text","text":"saved thought"}],"encrypted_content":null});
    let first = json!([reason.clone(),{"type":"function_call","id":"item-kimi","call_id":"call-kimi","name":"read_file","arguments":"{}"}]);
    let final_output = json!([{ "type":"message","id":"answer-kimi","role":"assistant","content":[{"type":"output_text","text":"done"}]}]);
    let (url, worker) = mock_sse_sequence(vec![
        completed("reply-kimi-1", first),
        completed("reply-kimi-2", final_output),
    ]);
    let mut model = ProductionModel::new(ProductionModelConfig::Sdk(config(&url)));
    let history = vec![HistoryEntry::UserMessage("inspect".into())];
    let req = ModelRequest::new("instructions".into(), history.clone(), vec![])
        .with_cache_root_thread_id(Some("cache-root".into()));
    let sample = model.sample_with_usage(req).await.unwrap();
    assert_eq!(
        sample.usage.as_ref().unwrap().cache_write_input_tokens(),
        Some(10)
    );
    let (reply, state) = sample.response.into_assistant_parts();
    assert!(matches!(reply, ModelResponse::ToolCalls(_)));
    assert!(state.responses.as_ref().unwrap().output().contains(&reason));
    let restored = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
    let mut history = history;
    history.push(HistoryEntry::FunctionCallBatch(
        FunctionCallBatch::new(vec![FunctionCall::new(
            CallId::new(1),
            ProviderCallId::new("call-kimi"),
            "read_file",
            "{}",
        )])
        .with_state(restored),
    ));
    history.push(HistoryEntry::FunctionCallOutput(
        FunctionCallOutput::success(CallId::new(1), "source"),
    ));
    assert_eq!(
        model
            .sample(ModelRequest::new("instructions".into(), history, vec![]))
            .await
            .unwrap()
            .into_assistant_parts()
            .0,
        ModelResponse::final_text("done")
    );
    let requests = worker.join().unwrap();
    for (headers, body) in &requests {
        assert!(headers.starts_with("POST /custom/v1/responses "));
        assert!(
            headers
                .to_ascii_lowercase()
                .contains("authorization: bearer fixture-kimi-key")
        );
        assert!(body.get("include").is_none() && body.get("prompt_cache_key").is_none());
        assert!(body.get("reasoning").is_none());
    }
    let input = requests[1].1["input"].as_array().unwrap();
    let thought = input.iter().find(|v| v["type"] == "reasoning").unwrap();
    assert_eq!(thought["summary"], reason["summary"]);
    assert!(thought.get("encrypted_content").is_none());
    assert!(
        input
            .iter()
            .any(|v| v["type"] == "function_call_output" && v["call_id"] == "call-kimi")
    );
}
