use super::*;
use crate::model::configured::wire_tests::{mock_sse_sequence, sse};
use crate::{HistoryEntry, ReasoningOptions, ReasoningPolicy};
use serde_json::json;
use std::time::Duration;

fn config(url: &str, policy: ReasoningPolicy) -> SdkModelConfig {
    SdkModelConfig::new(
        SdkProvider::OpenCodeGo,
        ConfiguredModelConfig::new(
            "gateway-model",
            url,
            ModelAuth::Bearer("fixture-go-key".into()),
            Duration::from_secs(1),
            Duration::from_secs(2),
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

fn response() -> String {
    sse(
        json!({"type":"response.completed","response":{"id":"reply-go","status":"completed","output":[{"type":"message","id":"answer-go","role":"assistant","content":[{"type":"output_text","text":"done"}]}],"usage":{"input_tokens":12,"output_tokens":3}}}),
    )
}

#[tokio::test]
async fn go_requires_thread_identity_before_attempting_a_generation() {
    let mut model = ProductionModel::new(ProductionModelConfig::Sdk(config(
        "http://127.0.0.1:9/",
        ReasoningPolicy::ServiceDefault,
    )));
    let error = model
        .sample(ModelRequest::new("instructions".into(), vec![], vec![]))
        .await
        .unwrap_err();
    assert_eq!(error.kind(), super::super::ModelErrorKind::RequestRejected);
    assert!(!error.is_retryable());
}

#[tokio::test]
async fn go_generation_uses_gateway_path_own_ua_and_thread_session_across_model_instances() {
    let (url, worker) = mock_sse_sequence(vec![response(), response()]);
    let request = ModelRequest::new(
        "instructions".into(),
        vec![HistoryEntry::UserMessage("hello".into())],
        vec![],
    )
    .with_conversation_thread_id(Some("thread-main".into()))
    .with_cache_root_thread_id(Some("different-cache-root".into()));
    for policy in [
        ReasoningPolicy::ServiceDefault,
        ReasoningPolicy::Enabled {
            effort: Some("max".to_owned()),
        },
    ] {
        let mut model = ProductionModel::new(ProductionModelConfig::Sdk(config(&url, policy)));
        let (reply, usage) = model
            .sample_with_usage(request.clone())
            .await
            .unwrap()
            .into_parts();
        let (reply, state) = reply.into_assistant_parts();
        assert_eq!(reply, ModelResponse::final_text("done"));
        assert_eq!(
            state.responses.as_ref().unwrap().scope().endpoint,
            format!("{url}/openai/v1/responses")
        );
        assert_eq!(usage.unwrap().input_tokens(), 12);
    }
    for ((headers, body), expected_effort) in
        worker.join().unwrap().into_iter().zip([None, Some("max")])
    {
        let headers = headers.to_ascii_lowercase();
        assert!(headers.starts_with("post /custom/v1/openai/v1/responses "));
        assert!(headers.contains("x-opencode-session: thread-main\r\n"));
        assert!(headers.contains(concat!("user-agent: clew/", env!("CARGO_PKG_VERSION"))));
        assert!(headers.contains("authorization: bearer fixture-go-key"));
        assert!(!headers.contains("different-cache-root"));
        assert!(body.get("prompt_cache_key").is_none());
        assert_eq!(
            body.pointer("/reasoning/effort")
                .and_then(serde_json::Value::as_str),
            expected_effort
        );
        assert_eq!(body["model"], "gateway-model");
    }
}

#[tokio::test]
async fn go_responses_terminal_length_and_refusal_keep_usage() {
    use crate::{ModelErrorReason, TokenUsage};
    let usage =
        json!({"input_tokens":42,"output_tokens":19,"input_tokens_details":{"cached_tokens":11}});
    let truncated = json!({"type":"message","id":"m","role":"assistant","status":"incomplete","content":[{"type":"output_text","text":"partial"}]});
    let limit = sse(json!({"type":"response.output_item.done","output_index":0,"item":truncated}))
        + &sse(
            json!({"type":"response.incomplete","response":{"id":"r","status":"incomplete","output":[truncated],"incomplete_details":{"reason":"max_output_tokens"},"usage":usage}}),
        );
    let refusal = sse(
        json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"message","id":"m","role":"assistant","content":[{"type":"refusal","refusal":"private"}]}],"usage":usage}}),
    );
    let (url, worker) = mock_sse_sequence(vec![limit, refusal]);
    let request = ModelRequest::new(
        "instructions".into(),
        vec![HistoryEntry::UserMessage("hello".into())],
        vec![],
    )
    .with_conversation_thread_id(Some("thread-main".into()));
    for reason in [
        ModelErrorReason::OutputLimitReached,
        ModelErrorReason::ModelRefusal,
    ] {
        let mut model = ProductionModel::new(ProductionModelConfig::Sdk(config(
            &url,
            ReasoningPolicy::ServiceDefault,
        )));
        let error = model.sample(request.clone()).await.unwrap_err();
        assert_eq!(error.reason(), Some(reason));
        assert_eq!(
            error.usage().copied(),
            Some(TokenUsage::with_cached(42, Some(11), 19))
        );
        assert!(!error.is_retryable());
    }
    for (headers, _) in worker.join().unwrap() {
        assert!(
            headers
                .to_ascii_lowercase()
                .starts_with("post /custom/v1/openai/v1/responses ")
        );
    }
}
