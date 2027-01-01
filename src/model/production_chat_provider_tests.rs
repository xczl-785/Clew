use super::*;
use crate::model::configured::wire_tests::{mock_sse_sequence, sse};
use crate::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, ProviderCallId,
    ReasoningOptions, ReasoningPolicy,
};
use serde_json::json;
use std::time::Duration;

fn config(
    provider: SdkProvider,
    model: &str,
    url: &str,
    policy: ReasoningPolicy,
) -> SdkModelConfig {
    SdkModelConfig::new(
        provider,
        ConfiguredModelConfig::new(
            model,
            url,
            ModelAuth::Bearer("fixture-key".into()),
            Duration::from_secs(2),
            Duration::from_secs(3),
            8192,
            json!({}),
        )
        .unwrap()
        .with_reasoning(ReasoningOptions {
            dialect: provider.reasoning_dialect(),
            policy,
        })
        .unwrap(),
    )
    .unwrap()
}

#[tokio::test]
async fn glm_minimax_sdk_wire_and_restored_reasoning_keep_complete_tool_history() {
    for (provider, model, effort) in [
        (SdkProvider::Glm, "glm-5.3", "high"),
        (SdkProvider::MiniMax, "MiniMax-M3.1-Flash", "xhigh"),
    ] {
        let first = sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","reasoning_content":"exact thought\n","tool_calls":[{"index":0,"id":"wire-call","type":"function","function":{"name":"read_file","arguments":"{}"}}]},"finish_reason":"tool_calls"}]}),
        ) + "data: [DONE]\n\n";
        let final_reply = sse(
            json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"done"},"finish_reason":"stop"}]}),
        ) + "data: [DONE]\n\n";
        let (url, worker) = mock_sse_sequence(vec![first, final_reply]);
        let mut model_instance = ProductionModel::new(ProductionModelConfig::Sdk(config(
            provider,
            model,
            &url,
            ReasoningPolicy::Enabled {
                effort: Some(effort.into()),
            },
        )));
        let reply = model_instance
            .sample(ModelRequest::new(
                "instructions".into(),
                vec![HistoryEntry::UserMessage("inspect".into())],
                vec![crate::ToolSpec::new(
                    "read_file",
                    "Read file",
                    json!({"type":"object"}),
                )],
            ))
            .await
            .unwrap();
        let (reply, state) = reply.into_assistant_parts();
        assert!(matches!(reply, ModelResponse::ToolCalls(_)));
        assert_eq!(state.reasoning.as_ref().unwrap().content, "exact thought\n");
        let restored = serde_json::from_str(&serde_json::to_string(&state).unwrap()).unwrap();
        let history = vec![
            HistoryEntry::UserMessage("inspect".into()),
            HistoryEntry::FunctionCallBatch(
                FunctionCallBatch::new(vec![FunctionCall::new(
                    CallId::new(1),
                    ProviderCallId::new("wire-call"),
                    "read_file",
                    "{}",
                )])
                .with_state(restored),
            ),
            HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(CallId::new(1), "source")),
        ];
        assert_eq!(
            model_instance
                .sample(ModelRequest::new("instructions".into(), history, vec![]))
                .await
                .unwrap()
                .into_assistant_parts()
                .0,
            ModelResponse::final_text("done")
        );
        let requests = worker.join().unwrap();
        for (headers, body) in &requests {
            assert!(headers.starts_with("POST /custom/v1/chat/completions "));
            assert_eq!(body["model"], model);
            assert_eq!(body["reasoning_effort"], effort);
            if provider == SdkProvider::MiniMax {
                assert_eq!(body["reasoning_split"], true);
                assert_eq!(body["thinking"]["type"], "adaptive");
                assert_eq!(body["max_completion_tokens"], 8192);
                assert!(body.get("max_tokens").is_none());
            } else {
                assert_eq!(
                    body["thinking"],
                    json!({"type":"enabled","clear_thinking":false})
                );
                assert_eq!(body["max_tokens"], 8192);
            }
        }
        let assistant = requests[1].1["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["role"] == "assistant")
            .unwrap();
        assert_eq!(assistant["reasoning_content"], "exact thought\n");
        assert_eq!(assistant["tool_calls"][0]["id"], "wire-call");
    }
}

#[test]
fn new_chat_provider_does_not_infer_model_name_suffixes_or_openai_budgets() {
    let frozen = config(
        SdkProvider::Glm,
        "gpt-5-high",
        "http://127.0.0.1/v1",
        ReasoningPolicy::ServiceDefault,
    );
    let body = crate::model::sdk_stream::request_body(
        &ModelRequest::new("instructions".into(), vec![], vec![]),
        &frozen.transport,
        SdkProvider::Glm,
    )
    .unwrap();
    assert_eq!(body["model"], "gpt-5-high");
    assert!(body.get("reasoning_effort").is_none());
    assert_eq!(body["max_tokens"], 8192);
}
