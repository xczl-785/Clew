use super::*;
use crate::model::configured::wire_tests::{mock, sse};
use crate::{HistoryEntry, ReasoningOptions, ReasoningPolicy};
use serde_json::json;
use std::time::Duration;

fn config(provider: SdkProvider, url: &str, policy: ReasoningPolicy) -> SdkModelConfig {
    SdkModelConfig::new(
        provider,
        ConfiguredModelConfig::new(
            "mimo-v2.6-flash",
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

#[test]
fn mimo_responses_config_and_wire_express_a_toggle_and_isolate_products() {
    for provider in [SdkProvider::MimoApi, SdkProvider::MimoTokenPlan] {
        for policy in [
            ReasoningPolicy::Off,
            ReasoningPolicy::ServiceDefault,
            ReasoningPolicy::Enabled { effort: None },
            ReasoningPolicy::Enabled {
                effort: Some("high".into()),
            },
        ] {
            let config = config(provider, "http://127.0.0.1/custom/v1", policy.clone());
            assert_eq!(config.transport.reasoning.policy, policy);
            let req = ModelRequest::new(
                "instructions".into(),
                vec![HistoryEntry::UserMessage("hello".into())],
                vec![],
            )
            .with_cache_root_thread_id(Some("root".into()));
            let body =
                crate::model::sdk_stream::request_body(&req, &config.transport, provider).unwrap();
            assert!(body.get("include").is_none() && body.get("prompt_cache_key").is_none());
            assert_eq!(body["store"], false);
            match policy {
                ReasoningPolicy::Off => assert_eq!(body["reasoning"]["effort"], "none"),
                ReasoningPolicy::ServiceDefault => assert!(body.get("reasoning").is_none()),
                ReasoningPolicy::Enabled { .. } => assert_eq!(body["reasoning"]["effort"], "high"),
            }
        }
        let mut invalid =
            config(provider, "http://127.0.0.1/custom/v1", ReasoningPolicy::Off).transport;
        invalid.reasoning.policy = ReasoningPolicy::Enabled {
            effort: Some("invalid token".into()),
        };
        assert!(SdkModelConfig::new(provider, invalid).is_err());
    }
}

#[tokio::test]
async fn mimo_responses_preserve_plaintext_and_reject_cross_product_native_replay() {
    let reasoning = json!({"type":"reasoning","id":"reason-mimo","content":[{"type":"reasoning_text","text":"saved plaintext"}]});
    for provider in [SdkProvider::MimoApi, SdkProvider::MimoTokenPlan] {
        let body = sse(
            json!({"type":"response.completed","response":{"id":"reply-mimo","status":"completed","output":[reasoning.clone(),{"type":"message","id":"answer","role":"assistant","content":[{"type":"output_text","text":"done"}]}]}}),
        );
        let (url, worker) = mock(body, 200);
        let frozen = config(provider, &url, ReasoningPolicy::Enabled { effort: None });
        let mut model = ProductionModel::new(ProductionModelConfig::Sdk(frozen.clone()));
        let reply = model
            .sample(ModelRequest::new(
                "instructions".into(),
                vec![HistoryEntry::UserMessage("hello".into())],
                vec![],
            ))
            .await
            .unwrap();
        let (_, state) = reply.into_assistant_parts();
        let native = state.responses.as_ref().unwrap();
        assert!(native.output().contains(&reasoning));
        let req = ModelRequest::new(
            "instructions".into(),
            vec![HistoryEntry::AssistantMessageWithState {
                content: "done".into(),
                state,
            }],
            vec![],
        );
        let same =
            crate::model::sdk_stream::request_body(&req, &frozen.transport, provider).unwrap();
        assert!(same["input"].as_array().unwrap().contains(&reasoning));
        let other = if provider == SdkProvider::MimoApi {
            SdkProvider::MimoTokenPlan
        } else {
            SdkProvider::MimoApi
        };
        let foreign =
            crate::model::sdk_stream::request_body(&req, &frozen.transport, other).unwrap();
        assert!(!foreign["input"].as_array().unwrap().contains(&reasoning));
        let (headers, body) = worker.join().unwrap();
        assert!(headers.starts_with("POST /custom/v1/responses "));
        assert_eq!(body["reasoning"]["effort"], "high");
    }
}
