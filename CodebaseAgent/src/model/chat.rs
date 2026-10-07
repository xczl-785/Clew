use super::{
    ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelResponse, ModelSample,
    TokenUsage, ToolCallBatchError, ToolCallIntent,
};
use crate::history::{CallId, HistoryEntry, ProviderCallId};
use futures::StreamExt;
use genai::Client;
use genai::chat::{
    ChatMessage, ChatRequest, ChatStreamEvent, ContentPart, Tool, ToolCall, ToolResponse,
};
use serde_json::Value;
use std::collections::HashMap;
pub(super) async fn sample_chat(
    client: &Client,
    target: impl Into<genai::ModelSpec>,
    request: ModelRequest,
) -> Result<ModelSample, ModelError> {
    let chat_request = to_genai_request(&request)?;
    let mut response = client
        .exec_chat_stream(target, chat_request, None)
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
        "model stream ended without a terminal event",
    ))
}

pub(super) fn estimate_request_tokens(request: &ModelRequest) -> u64 {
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

pub(super) fn to_genai_request(request: &ModelRequest) -> Result<ChatRequest, ModelError> {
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

pub(super) struct ProviderTurn {
    pub(super) text: String,
    pub(super) tool_calls: Vec<ToolCall>,
}

impl ProviderTurn {
    #[cfg(test)]
    pub(super) fn final_text(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            tool_calls: Vec::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn tool_calls(tool_calls: Vec<ToolCall>) -> Self {
        Self {
            text: String::new(),
            tool_calls,
        }
    }
}

pub(super) fn map_provider_turn(turn: ProviderTurn) -> Result<ModelResponse, ModelError> {
    if turn.tool_calls.is_empty() {
        return if turn.text.trim().is_empty() {
            Err(ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::EmptyResponse,
                "model returned neither final text nor a tool call",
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
                "model returned an incomplete tool identity",
            ));
        }
        let arguments = match tool_call.fn_arguments {
            Value::String(ref raw) => serde_json::from_str::<Value>(raw).map_err(|error| {
                ModelError::with_reason(
                    ModelErrorKind::InvalidResponse,
                    ModelErrorReason::MalformedToolArguments,
                    format!("model returned malformed tool arguments: {error}"),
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
            "model returned duplicate tool call identities in one response",
        ),
        ToolCallBatchError::Empty => unreachable!("provider calls were checked as non-empty"),
    })
}

pub(super) fn map_genai_error(error: genai::Error) -> ModelError {
    // SSE transport errors wrap the HTTP failure in a boxed genai error.
    if let genai::Error::WebStream { error: source, .. } = &error
        && let Some(genai::Error::HttpError { status, .. }) = source.downcast_ref::<genai::Error>()
    {
        let kind = model_error_kind_for_status(*status);
        return if status.is_server_error() {
            ModelError::transient(kind, error.to_string())
        } else {
            ModelError::new(kind, error.to_string())
        };
    }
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
