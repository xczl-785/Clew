use std::time::Duration;

use genai::adapter::AdapterKind;
use genai::chat::ChatOptions;
use genai::{Client, WebConfig};
use serde_json::json;

use super::chat::{estimate_request_tokens, sample_chat};
use super::{Model, ModelError, ModelRequest, ModelResponse, ModelSample};

pub struct DeepSeekModel {
    client: Client,
    model_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepSeekModelConfig {
    model_name: String,
    connect_timeout: Duration,
    read_timeout: Duration,
}

impl DeepSeekModelConfig {
    pub fn new(
        model_name: impl Into<String>,
        connect_timeout: Duration,
        read_timeout: Duration,
    ) -> Result<Self, DeepSeekModelConfigError> {
        let model_name = model_name.into();
        if model_name.trim().is_empty() {
            return Err(DeepSeekModelConfigError::EmptyModelName);
        }
        if connect_timeout.is_zero() {
            return Err(DeepSeekModelConfigError::ZeroConnectTimeout);
        }
        if read_timeout.is_zero() {
            return Err(DeepSeekModelConfigError::ZeroReadTimeout);
        }
        Ok(Self {
            model_name,
            connect_timeout,
            read_timeout,
        })
    }

    pub fn model_name(&self) -> &str {
        &self.model_name
    }

    pub fn connect_timeout(&self) -> Duration {
        self.connect_timeout
    }

    pub fn read_timeout(&self) -> Duration {
        self.read_timeout
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeepSeekModelConfigError {
    EmptyModelName,
    ZeroConnectTimeout,
    ZeroReadTimeout,
}

impl DeepSeekModel {
    pub fn new(config: DeepSeekModelConfig) -> Self {
        let web_config = WebConfig {
            read_timeout: Some(config.read_timeout()),
            ..WebConfig::default().with_connect_timeout(config.connect_timeout())
        };
        let client = Client::builder()
            .with_adapter_kind(AdapterKind::DeepSeek)
            .with_web_config(web_config)
            .with_chat_options(deepseek_chat_options())
            .build();
        Self {
            client,
            model_name: config.model_name,
        }
    }
}

impl Model for DeepSeekModel {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        self.sample_with_usage(request)
            .await
            .map(|sample| sample.into_parts().0)
    }

    async fn sample_with_usage(
        &mut self,
        request: ModelRequest,
    ) -> Result<ModelSample, ModelError> {
        sample_chat(&self.client, self.model_name.as_str(), request).await
    }

    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        Some(estimate_request_tokens(request))
    }
}

fn deepseek_chat_options() -> ChatOptions {
    ChatOptions::default()
        .with_capture_content(true)
        .with_capture_tool_calls(true)
        .with_capture_usage(true)
        .with_extra_body(json!({"thinking": {"type": "disabled"}}))
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use reqwest::StatusCode;
    use serde_json::{Value, json};

    use super::super::chat::{ProviderTurn, map_genai_error, map_provider_turn, to_genai_request};
    use super::{DeepSeekModelConfig, DeepSeekModelConfigError, deepseek_chat_options};
    use crate::history::{
        CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryEntry, ProviderCallId,
    };
    use crate::model::{ModelErrorKind, ModelErrorReason, ModelRequest, ModelResponse};
    use crate::tools::ToolSpec;

    fn request_with_tool_history() -> ModelRequest {
        let first_call_id = CallId::new(7);
        let second_call_id = CallId::new(8);
        ModelRequest::new(
            "system instructions".to_owned(),
            vec![
                HistoryEntry::UserMessage("inspect it".to_owned()),
                HistoryEntry::FunctionCallBatch(FunctionCallBatch::new(vec![
                    FunctionCall::new(
                        first_call_id,
                        ProviderCallId::new("provider-call-7"),
                        "read_file",
                        r#"{"path":"src/main.rs","start_line":1,"end_line":3}"#,
                    ),
                    FunctionCall::new(
                        second_call_id,
                        ProviderCallId::new("provider-call-8"),
                        "list_files",
                        r#"{"path":"src"}"#,
                    ),
                ])),
                HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                    first_call_id,
                    "1: fn main() {}",
                )),
                HistoryEntry::FunctionCallOutput(FunctionCallOutput::success(
                    second_call_id,
                    "src/main.rs",
                )),
            ],
            vec![ToolSpec::new(
                "read_file",
                "Read a bounded line range.",
                json!({
                    "type": "object",
                    "properties": { "path": { "type": "string" } },
                    "required": ["path"]
                }),
            )],
        )
    }

    #[test]
    fn maps_history_provider_call_ids_and_tool_specs_without_internal_call_ids() {
        let request = to_genai_request(&request_with_tool_history()).unwrap();
        let value = serde_json::to_value(request).unwrap();

        assert_eq!(value["system"], "system instructions");
        assert_eq!(value["messages"][0]["role"], "User");
        assert_eq!(value["messages"][1]["role"], "Assistant");
        assert_eq!(
            value["messages"][1]["content"][0]["ToolCall"]["call_id"],
            "provider-call-7"
        );
        assert_eq!(
            value["messages"][1]["content"][1]["ToolCall"]["call_id"],
            "provider-call-8"
        );
        assert_eq!(value["messages"][2]["role"], "Tool");
        assert_eq!(
            value["messages"][2]["content"][0]["ToolResponse"]["call_id"],
            "provider-call-7"
        );
        assert_eq!(value["messages"][3]["role"], "Tool");
        assert_eq!(
            value["messages"][3]["content"][0]["ToolResponse"]["call_id"],
            "provider-call-8"
        );
        assert_eq!(value["tools"][0]["name"], "read_file");
        assert!(!value.to_string().contains("\"7\""));
    }

    #[test]
    fn maps_compaction_summary_into_system_context_instead_of_a_conversation_role() {
        let request = ModelRequest::new(
            "system instructions".to_owned(),
            vec![
                HistoryEntry::CompactionSummary("accepted summary".to_owned()),
                HistoryEntry::UserMessage("new question".to_owned()),
            ],
            Vec::new(),
        );

        let value = serde_json::to_value(to_genai_request(&request).unwrap()).unwrap();

        assert!(
            value["system"]
                .as_str()
                .unwrap()
                .contains("accepted summary")
        );
        assert_eq!(value["messages"].as_array().unwrap().len(), 1);
        assert_eq!(value["messages"][0]["role"], "User");
        assert!(value["messages"][0].to_string().contains("new question"));
    }

    #[test]
    fn explicitly_disables_thinking_and_captures_streamed_results() {
        let value = serde_json::to_value(deepseek_chat_options()).unwrap();

        assert_eq!(value["extra_body"]["thinking"]["type"], "disabled");
        assert_eq!(value["capture_content"], true);
        assert_eq!(value["capture_tool_calls"], true);
    }

    #[test]
    fn maps_final_text_or_one_provider_tool_call() {
        assert_eq!(
            map_provider_turn(ProviderTurn::final_text("answer")).unwrap(),
            ModelResponse::final_text("answer")
        );

        let response = map_provider_turn(ProviderTurn::tool_calls(vec![genai::chat::ToolCall {
            call_id: "provider-call-9".to_owned(),
            fn_name: "search_text".to_owned(),
            fn_arguments: json!({"query": "Agent"}),
            thought_signatures: None,
        }]))
        .unwrap();
        let ModelResponse::ToolCalls(batch) = response else {
            panic!("one provider tool call should become one internal intent");
        };
        let intent = &batch.intents()[0];
        assert_eq!(intent.provider_call_id().as_str(), "provider-call-9");
        assert_eq!(intent.tool_name(), "search_text");
        assert_eq!(
            serde_json::from_str::<Value>(intent.arguments()).unwrap(),
            json!({"query": "Agent"})
        );
    }

    #[test]
    fn maps_multiple_tool_calls_and_rejects_duplicate_ids_or_malformed_arguments() {
        let tool_call = genai::chat::ToolCall {
            call_id: "provider-call".to_owned(),
            fn_name: "read_file".to_owned(),
            fn_arguments: json!({"path": "src/main.rs"}),
            thought_signatures: None,
        };
        let second_tool_call = genai::chat::ToolCall {
            call_id: "provider-call-2".to_owned(),
            ..tool_call.clone()
        };
        let response = map_provider_turn(ProviderTurn::tool_calls(vec![
            tool_call.clone(),
            second_tool_call,
        ]))
        .unwrap();
        let ModelResponse::ToolCalls(batch) = response else {
            panic!("provider calls must remain one batch");
        };
        assert_eq!(batch.len(), 2);

        let error = map_provider_turn(ProviderTurn::tool_calls(vec![tool_call.clone(), tool_call]))
            .unwrap_err();
        let (kind, reason, _) = error.into_parts();
        assert_eq!(kind, ModelErrorKind::InvalidResponse);
        assert_eq!(reason, Some(ModelErrorReason::DuplicateToolCallId));

        let error = map_provider_turn(ProviderTurn::tool_calls(vec![genai::chat::ToolCall {
            call_id: "provider-call".to_owned(),
            fn_name: "read_file".to_owned(),
            fn_arguments: Value::String("{not-json".to_owned()),
            thought_signatures: None,
        }]))
        .unwrap_err();
        let (kind, reason, _) = error.into_parts();
        assert_eq!(kind, ModelErrorKind::InvalidResponse);
        assert_eq!(reason, Some(ModelErrorReason::MalformedToolArguments));
    }

    #[test]
    fn classifies_provider_status_without_exposing_it_as_a_normal_response() {
        let cases = [
            (
                StatusCode::UNAUTHORIZED,
                ModelErrorKind::Authentication,
                false,
            ),
            (
                StatusCode::TOO_MANY_REQUESTS,
                ModelErrorKind::RateLimited,
                true,
            ),
            (
                StatusCode::UNPROCESSABLE_ENTITY,
                ModelErrorKind::RequestRejected,
                false,
            ),
            (
                StatusCode::SERVICE_UNAVAILABLE,
                ModelErrorKind::Unavailable,
                true,
            ),
        ];

        for (status, expected, retryable) in cases {
            let error = genai::Error::HttpError {
                status,
                canonical_reason: status.canonical_reason().unwrap_or_default().to_owned(),
                body: "provider diagnostic".to_owned(),
            };
            let mapped = map_genai_error(error);
            assert_eq!(mapped.is_retryable(), retryable);
            assert_eq!(mapped.into_parts().0, expected);
        }
    }

    #[test]
    fn rejects_ambiguous_transport_configuration() {
        assert_eq!(
            DeepSeekModelConfig::new("", Duration::from_secs(15), Duration::from_secs(300)),
            Err(DeepSeekModelConfigError::EmptyModelName)
        );
        assert_eq!(
            DeepSeekModelConfig::new(
                "deepseek-v4-flash",
                Duration::ZERO,
                Duration::from_secs(300)
            ),
            Err(DeepSeekModelConfigError::ZeroConnectTimeout)
        );
        assert_eq!(
            DeepSeekModelConfig::new("deepseek-v4-flash", Duration::from_secs(15), Duration::ZERO),
            Err(DeepSeekModelConfigError::ZeroReadTimeout)
        );
    }
}
