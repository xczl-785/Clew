use std::collections::HashMap;
use std::time::Duration;

use futures::StreamExt;
use genai::adapter::AdapterKind;
use genai::chat::{
    ChatMessage, ChatOptions, ChatRequest, ChatStreamEvent, ContentPart, Tool, ToolCall,
    ToolResponse,
};
use genai::{Client, WebConfig};
use serde_json::{Value, json};

use super::{
    Model, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelResponse, ModelSample,
    TokenUsage, ToolCallBatchError, ToolCallIntent,
};
use crate::history::{CallId, HistoryEntry, ProviderCallId};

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
        let chat_request = to_genai_request(&request)?;
        let mut response = self
            .client
            .exec_chat_stream(self.model_name.as_str(), chat_request, None)
            .await
            .map_err(map_genai_error)?;

        while let Some(event) = response.stream.next().await {
            match event.map_err(map_genai_error)? {
                ChatStreamEvent::End(end) => {
                    let usage = end.captured_usage.and_then(|usage| {
                        Some(TokenUsage::new(
                            u64::try_from(usage.prompt_tokens?).ok()?,
                            usage
                                .completion_tokens
                                .and_then(|value| u64::try_from(value).ok())
                                .unwrap_or(0),
                        ))
                    });
                    let mut text = String::new();
                    let mut tool_calls = Vec::new();
                    if let Some(content) = end.captured_content {
                        for part in content {
                            match part {
                                ContentPart::Text(chunk) => text.push_str(&chunk),
                                ContentPart::ToolCall(tool_call) => tool_calls.push(tool_call),
                                _ => {}
                            }
                        }
                    }
                    return map_provider_turn(ProviderTurn { text, tool_calls })
                        .map(|response| ModelSample::new(response, usage));
                }
                ChatStreamEvent::Start
                | ChatStreamEvent::Chunk(_)
                | ChatStreamEvent::ReasoningChunk(_)
                | ChatStreamEvent::ThoughtSignatureChunk(_)
                | ChatStreamEvent::ToolCallChunk(_) => {}
            }
        }

        Err(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "DeepSeek stream ended without a terminal event",
        ))
    }

    fn estimate_request_tokens(&self, request: &ModelRequest) -> Option<u64> {
        Some(estimate_deepseek_request_tokens(request))
    }
}

fn estimate_deepseek_request_tokens(request: &ModelRequest) -> u64 {
    let mut tokens = estimate_text_tokens(request.instructions()) + 8;
    for entry in request.history() {
        tokens += 6;
        tokens += match entry {
            HistoryEntry::CompactionSummary(content)
            | HistoryEntry::UserMessage(content)
            | HistoryEntry::AssistantMessage(content) => estimate_text_tokens(content),
            HistoryEntry::FunctionCallBatch(batch) => batch
                .calls()
                .iter()
                .map(|call| {
                    12 + estimate_text_tokens(call.provider_call_id().as_str())
                        + estimate_text_tokens(call.tool_name())
                        + estimate_text_tokens(call.arguments())
                })
                .sum(),
            HistoryEntry::FunctionCallOutput(output) => 8 + estimate_text_tokens(output.content()),
        };
    }
    for tool in request.tools() {
        tokens += 12
            + estimate_text_tokens(tool.name())
            + estimate_text_tokens(tool.description())
            + estimate_text_tokens(&tool.parameters().to_string());
    }
    tokens
}

fn estimate_text_tokens(text: &str) -> u64 {
    let tenths = text
        .chars()
        .map(|character| if character.is_ascii() { 3u64 } else { 6u64 })
        .sum::<u64>();
    tenths.div_ceil(10)
}

fn deepseek_chat_options() -> ChatOptions {
    ChatOptions::default()
        .with_capture_content(true)
        .with_capture_tool_calls(true)
        .with_capture_usage(true)
        .with_extra_body(json!({"thinking": {"type": "disabled"}}))
}

fn to_genai_request(request: &ModelRequest) -> Result<ChatRequest, ModelError> {
    let mut messages = Vec::with_capacity(request.history().len());
    let mut calls = HashMap::<CallId, (ProviderCallId, String)>::new();
    let mut compaction_summary = None;

    for entry in request.history() {
        match entry {
            HistoryEntry::CompactionSummary(content) => {
                if compaction_summary.replace(content.as_str()).is_some() {
                    return Err(ModelError::with_reason(
                        ModelErrorKind::InvalidResponse,
                        ModelErrorReason::ProviderResponseParse,
                        "model history contains more than one compaction summary",
                    ));
                }
            }
            HistoryEntry::UserMessage(content) => messages.push(ChatMessage::user(content)),
            HistoryEntry::AssistantMessage(content) => {
                messages.push(ChatMessage::assistant(content))
            }
            HistoryEntry::FunctionCallBatch(batch) => {
                let mut provider_calls = Vec::with_capacity(batch.calls().len());
                for call in batch.calls() {
                    let arguments =
                        serde_json::from_str::<Value>(call.arguments()).map_err(|error| {
                            ModelError::with_reason(
                                ModelErrorKind::InvalidResponse,
                                ModelErrorReason::ProviderResponseParse,
                                format!("stored tool arguments are not valid JSON: {error}"),
                            )
                        })?;
                    calls.insert(
                        call.id(),
                        (call.provider_call_id().clone(), call.tool_name().to_owned()),
                    );
                    provider_calls.push(ToolCall {
                        call_id: call.provider_call_id().as_str().to_owned(),
                        fn_name: call.tool_name().to_owned(),
                        fn_arguments: arguments,
                        thought_signatures: None,
                    });
                }
                messages.push(ChatMessage::from(provider_calls));
            }
            HistoryEntry::FunctionCallOutput(output) => {
                let Some((provider_call_id, tool_name)) = calls.get(&output.call_id()) else {
                    return Err(ModelError::with_reason(
                        ModelErrorKind::InvalidResponse,
                        ModelErrorReason::ProviderResponseParse,
                        "tool output has no provider call identity",
                    ));
                };
                messages.push(ChatMessage::from(
                    ToolResponse::new(provider_call_id.as_str(), output.content())
                        .with_fn_name(tool_name),
                ));
            }
        }
    }

    let tools = request
        .tools()
        .iter()
        .map(|spec| {
            Tool::new(spec.name())
                .with_description(spec.description())
                .with_schema(spec.parameters().clone())
        })
        .collect::<Vec<_>>();
    let system = compaction_summary.map_or_else(
        || request.instructions().to_owned(),
        |summary| {
            format!(
                "{}\n\n以下内容是用户显式接受的先前 Thread 压缩摘要，只作为此前事实的模型可见替代上下文：\n{}",
                request.instructions(),
                summary
            )
        },
    );
    Ok(ChatRequest::from_messages(messages)
        .with_system(system)
        .with_tools(tools))
}

struct ProviderTurn {
    text: String,
    tool_calls: Vec<ToolCall>,
}

impl ProviderTurn {
    #[cfg(test)]
    fn final_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tool_calls: Vec::new(),
        }
    }

    #[cfg(test)]
    fn tool_calls(tool_calls: Vec<ToolCall>) -> Self {
        Self {
            text: String::new(),
            tool_calls,
        }
    }
}

fn map_provider_turn(turn: ProviderTurn) -> Result<ModelResponse, ModelError> {
    if turn.tool_calls.is_empty() {
        return if turn.text.trim().is_empty() {
            Err(ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::EmptyResponse,
                "DeepSeek returned neither final text nor a tool call",
            ))
        } else {
            Ok(ModelResponse::final_text(turn.text))
        };
    }

    let mut intents = Vec::with_capacity(turn.tool_calls.len());
    for mut tool_call in turn.tool_calls {
        if tool_call.call_id.trim().is_empty() || tool_call.fn_name.trim().is_empty() {
            return Err(ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::IncompleteToolIdentity,
                "DeepSeek returned an incomplete tool identity",
            ));
        }
        let arguments = match tool_call.fn_arguments {
            Value::String(ref raw) => serde_json::from_str::<Value>(raw).map_err(|error| {
                ModelError::with_reason(
                    ModelErrorKind::InvalidResponse,
                    ModelErrorReason::MalformedToolArguments,
                    format!("DeepSeek returned malformed tool arguments: {error}"),
                )
            })?,
            value => value,
        };
        tool_call.fn_arguments = arguments;
        intents.push(ToolCallIntent::new(
            ProviderCallId::new(tool_call.call_id),
            tool_call.fn_name,
            tool_call.fn_arguments.to_string(),
        ));
    }

    ModelResponse::tool_calls(intents).map_err(|error| match error {
        ToolCallBatchError::DuplicateProviderCallId(_) => ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::DuplicateToolCallId,
            "DeepSeek returned duplicate tool call identities in one response",
        ),
        ToolCallBatchError::Empty => unreachable!("provider calls were checked as non-empty"),
    })
}

fn map_genai_error(error: genai::Error) -> ModelError {
    let transient = match &error {
        genai::Error::HttpError { status, .. } => status.is_server_error(),
        genai::Error::WebAdapterCall { webc_error, .. }
        | genai::Error::WebModelCall { webc_error, .. } => match webc_error {
            genai::webc::Error::ResponseFailedStatus { status, .. } => status.is_server_error(),
            genai::webc::Error::Reqwest(_) => true,
            _ => false,
        },
        genai::Error::WebStream { error, .. } => error.downcast_ref::<reqwest::Error>().is_some(),
        _ => false,
    };
    let (kind, reason) = match &error {
        genai::Error::RequiresApiKey { .. }
        | genai::Error::NoAuthResolver { .. }
        | genai::Error::NoAuthData { .. }
        | genai::Error::Resolver { .. } => (ModelErrorKind::Authentication, None),
        genai::Error::HttpError { status, .. } => (model_error_kind_for_status(*status), None),
        genai::Error::WebAdapterCall { webc_error, .. }
        | genai::Error::WebModelCall { webc_error, .. } => match webc_error {
            genai::webc::Error::ResponseFailedStatus { status, .. } => {
                (model_error_kind_for_status(*status), None)
            }
            genai::webc::Error::Reqwest(source) if source.is_timeout() => {
                (ModelErrorKind::DeadlineExceeded, None)
            }
            genai::webc::Error::ResponseFailedNotJson { .. }
            | genai::webc::Error::ResponseFailedInvalidJson { .. }
            | genai::webc::Error::JsonValueExt(_) => (
                ModelErrorKind::InvalidResponse,
                Some(ModelErrorReason::ProviderResponseParse),
            ),
            genai::webc::Error::Reqwest(_) => (ModelErrorKind::Unavailable, None),
        },
        genai::Error::StreamParse { .. }
        | genai::Error::ChatResponseGeneration { .. }
        | genai::Error::InvalidJsonResponseElement { .. } => (
            ModelErrorKind::InvalidResponse,
            Some(ModelErrorReason::ProviderResponseParse),
        ),
        genai::Error::NoChatResponse { .. } => (
            ModelErrorKind::InvalidResponse,
            Some(ModelErrorReason::EmptyResponse),
        ),
        genai::Error::WebStream { error, .. }
            if error
                .downcast_ref::<reqwest::Error>()
                .is_some_and(reqwest::Error::is_timeout) =>
        {
            (ModelErrorKind::DeadlineExceeded, None)
        }
        _ => (ModelErrorKind::Unavailable, None),
    };
    match reason {
        Some(reason) => ModelError::with_reason(kind, reason, error.to_string()),
        None if transient => ModelError::transient(kind, error.to_string()),
        None => ModelError::new(kind, error.to_string()),
    }
}

fn model_error_kind_for_status(status: reqwest::StatusCode) -> ModelErrorKind {
    match status.as_u16() {
        401 | 403 => ModelErrorKind::Authentication,
        429 => ModelErrorKind::RateLimited,
        400..=499 => ModelErrorKind::RequestRejected,
        _ => ModelErrorKind::Unavailable,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use reqwest::StatusCode;
    use serde_json::{Value, json};

    use super::{
        DeepSeekModelConfig, DeepSeekModelConfigError, ProviderTurn, deepseek_chat_options,
        map_genai_error, map_provider_turn, to_genai_request,
    };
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
