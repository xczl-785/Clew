//! Narrow Chat Completions wire adapter. The SDK streamer drops later calls in
//! non-terminal tool_calls arrays, so aggregate the complete protocol here.
mod calls;
#[cfg(test)]
mod reliability_tests;
mod usage;
use calls::{Calls, identity, merge_signature};
use usage::ChatUsage;

use crate::ResponsesReplayScope;
use genai::chat::{ChatRole, ContentPart};
use serde_json::{Value, json};

use super::chat::{ProviderTurn, map_provider_turn, to_genai_request_with_images};
use super::{
    ModelAuth, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelSample, TokenUsage,
};

#[cfg(test)]
pub(super) fn request_body(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
    reasoning: &super::ReasoningOptions,
) -> Result<Value, ModelError> {
    request_body_with_images(request, model, max_output, extra, reasoning, true, None)
}

pub(super) fn custom_body(
    request: &ModelRequest,
    config: &super::ConfiguredModelConfig,
) -> Result<Value, ModelError> {
    let mut body = request_body_with_images(
        request,
        &config.model_name,
        config.max_output_tokens,
        &config.extra_body,
        &config.reasoning,
        true,
        Some(&config.chat_scope(None)),
    )?;
    if config.base_url.trim_end_matches('/') == "https://api.openai.com/v1"
        && ["gpt-5", "o1", "o3", "o4"].iter().any(|&family| {
            config
                .model_name
                .strip_prefix(family)
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with(['.', '-']))
        })
    {
        body["max_completion_tokens"] = body.as_object_mut().unwrap().remove("max_tokens").unwrap();
    }
    config.reasoning.apply_body(&mut body);
    Ok(body)
}

pub(super) fn request_body_with_images(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
    reasoning: &super::ReasoningOptions,
    include_user_images: bool,
    scope: Option<&ResponsesReplayScope>,
) -> Result<Value, ModelError> {
    let converted = to_genai_request_with_images(request, reasoning, include_user_images)?;
    let mut messages =
        vec![json!({"role":"system","content":converted.system.unwrap_or_default()})];
    // The portable projection emits one assistant message per historical
    // answer or batch. It can remap duplicate call IDs between turns.
    let mut assistants = request.history().iter().filter(|entry| {
        matches!(
            entry,
            crate::HistoryEntry::AssistantMessage(_)
                | crate::HistoryEntry::AssistantMessageWithState { .. }
                | crate::HistoryEntry::FunctionCallBatch(_)
        )
    });
    for message in converted.messages {
        let role = match message.role {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
            ChatRole::Tool => "tool",
        };
        let mut text = String::new();
        let mut calls = Vec::new();
        let mut output = None;
        let mut reasoning_content = None;
        let mut images = Vec::new();
        for part in message.content {
            match part {
                ContentPart::Text(content) => {
                    if !text.is_empty() && !content.is_empty() { text.push_str("\n\n"); }
                    text.push_str(&content);
                },
                ContentPart::ToolCall(call) => calls.push(json!({"id":call.call_id,"type":"function","function":{"name":call.fn_name,"arguments":call.fn_arguments.to_string()}})),
                ContentPart::ToolResponse(result) => output = Some(result),
                ContentPart::ReasoningContent(content) => reasoning_content = Some(content),
                ContentPart::Binary(binary) if role == "user" => {
                    let genai::chat::BinarySource::Url(url) = binary.source else { return Err(history_projection_invalid("unsupported image source")); };
                    images.push(json!({"type":"image_url","image_url":{"url":url}}));
                },
                _ => return Err(history_projection_invalid("unsupported history content")),
            }
        }
        let mut output_message = json!({"role":role,"content":text});
        if !images.is_empty() {
            let mut parts = Vec::new();
            if !text.is_empty() {
                parts.push(json!({"type":"text","text":text}));
            }
            parts.extend(images);
            output_message["content"] = json!(parts);
        }
        if let Some(reasoning) = reasoning_content {
            output_message["reasoning_content"] = json!(reasoning);
        }
        let mut message = output_message;
        if role == "assistant"
            && let Some(saved) = assistants
                .next()
                .and_then(|entry| entry.assistant_state())
                .and_then(|state| state.chat.as_ref())
                .filter(|state| Some(&state.scope) == scope)
        {
            if let Some(signature) = &saved.message {
                message["extra_content"] = json!({"google":{"thought_signature": signature}});
            }
            for (call, (_, signature)) in calls.iter_mut().zip(&saved.calls) {
                if let Some(signature) = signature {
                    call["extra_content"] = json!({"google":{"thought_signature": signature}});
                }
            }
        }
        if !calls.is_empty() {
            if message["content"].as_str().is_none_or(str::is_empty) {
                message["content"] = Value::Null;
            }
            message["tool_calls"] = json!(calls);
        }
        if let Some(output) = output {
            message["content"] = json!(output.content);
            message["tool_call_id"] = json!(output.call_id);
        }
        messages.push(message);
    }
    let mut body = json!({"model":model,"messages":messages,"stream":true,"stream_options":{"include_usage":true},"max_tokens":max_output});
    let tools = request.top_level_tools().map(|tool| json!({
        "type":"function","function":{"name":tool.name(),"description":tool.description(),"parameters":tool.parameters()}
    })).collect::<Vec<_>>();
    if !tools.is_empty() {
        body["tools"] = json!(tools);
    }
    body.as_object_mut()
        .expect("object")
        .extend(extra.as_object().expect("validated extra body").clone());
    super::history_projection::check_wire_size(request, &body)?;
    Ok(body)
}

pub(super) async fn sample_with_reasoning(
    client: &crate::HttpClient,
    endpoint: &str,
    config: &super::ConfiguredModelConfig,
    body: Value,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    let requested_tools = body
        .get("tools")
        .and_then(Value::as_array)
        .is_some_and(|tools| !tools.is_empty());
    let mut request = client
        .post(endpoint)
        .json(&body)
        .header("Accept", "text/event-stream");
    if let ModelAuth::Bearer(token) = &config.auth {
        request = request.bearer_auth(token);
    }
    let mut response = client.send(request).await.map_err(transport_error)?;
    if !response.status().is_success() {
        let status = response.status();
        if super::http_failure::openai_overflow(&mut response).await {
            return Err(ModelError::input_overflow()
                .with_retry_headers(response.headers())
                .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
        }
        if status.as_u16() == 429
            && let Some(error) = super::responses::http_429_permanent_failure(&mut response).await
        {
            return Err(error);
        }
        if status.is_redirection() && super::sdk_stream::has_images(&body) {
            return Err(ModelError::new(
                ModelErrorKind::RequestRejected,
                "model service redirected a request containing images",
            )
            .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
        }
        let diagnostic = format!("model service returned HTTP {status}");
        let kind = match status.as_u16() {
            401 | 403 => ModelErrorKind::Authentication,
            429 => ModelErrorKind::RateLimited,
            400..=499 => ModelErrorKind::RequestRejected,
            _ => ModelErrorKind::Unavailable,
        };
        return Err(if status.is_server_error() {
            ModelError::transient(kind, diagnostic)
        } else {
            ModelError::new(kind, diagnostic)
        }
        .with_retry_headers(response.headers())
        .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
    }
    read_scoped_stream(
        response,
        &config.reasoning,
        requested_tools,
        StreamContract::Custom,
        Some(config.chat_scope(None)),
        observer,
    )
    .await
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum StreamContract {
    #[default]
    Custom,
    SdkStrict,
}

#[cfg(test)]
pub(super) async fn read_stream(
    response: reqwest::Response,
    reasoning: &super::ReasoningOptions,
    requested_tools: bool,
    contract: StreamContract,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    read_scoped_stream(
        response,
        reasoning,
        requested_tools,
        contract,
        None,
        observer,
    )
    .await
}

pub(super) async fn read_scoped_stream(
    mut response: reqwest::Response,
    reasoning: &super::ReasoningOptions,
    requested_tools: bool,
    contract: StreamContract,
    scope: Option<ResponsesReplayScope>,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    let mut decoder = SseDecoder {
        chat: true,
        ..Default::default()
    };
    let mut turn = StreamTurn {
        contract,
        scope,
        dialect: reasoning.dialect,
        google: contract == StreamContract::Custom
            && reasoning.dialect.is_none()
            && response.url().as_str()
                == "https://generativelanguage.googleapis.com/v1beta/openai/chat/completions",
        ..StreamTurn::default()
    };
    let mut publisher = super::ContentPublisher::new(observer);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| transport_error(error).with_usage(turn.usage.result()))?
    {
        let mut events = Vec::new();
        let decoded = decoder.push_into(&chunk, &mut events);
        for data in events {
            if data.trim() == "[DONE]" {
                return turn.finish_with_reasoning(reasoning, requested_tools);
            }
            turn.push(&data)
                .map_err(|error| error.with_usage(turn.usage.result()))?;
            publisher.publish(if turn.calls.is_empty() {
                super::ModelContentUpdate::Snapshot(turn.text.clone())
            } else {
                super::ModelContentUpdate::Withdrawn
            });
        }
        decoded.map_err(|error| error.with_usage(turn.usage.result()))?;
    }
    if !decoder.is_complete() {
        return Err(invalid("incomplete Chat SSE event").with_usage(turn.usage.result()));
    }
    turn.finish(reasoning, requested_tools)
}

pub(super) fn transport_error(error: impl Into<crate::HttpError>) -> ModelError {
    transport_failure(super::ModelTransportKind::from_http(&error.into()))
}

pub(super) fn transport_failure(fact: super::ModelTransportKind) -> ModelError {
    let kind = if fact == super::ModelTransportKind::Timeout {
        ModelErrorKind::DeadlineExceeded
    } else {
        ModelErrorKind::Unavailable
    };
    let error = match fact {
        super::ModelTransportKind::ProxyConfiguration
        | super::ModelTransportKind::ProxyAutomaticUnsupported => {
            ModelError::new(kind, fact.diagnostic())
        }
        _ => ModelError::transient(kind, fact.diagnostic()),
    };
    error.with_facts(super::ModelFailureFacts::Transport(fact))
}

fn invalid(diagnostic: impl Into<String>) -> ModelError {
    invalid_response(ModelErrorReason::ProviderResponseParse, diagnostic)
}

fn invalid_response(reason: ModelErrorReason, diagnostic: impl Into<String>) -> ModelError {
    ModelError::with_reason(ModelErrorKind::InvalidResponse, reason, diagnostic)
}

fn history_projection_invalid(diagnostic: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::RequestRejected,
        ModelErrorReason::HistoryProjectionInvalid,
        diagnostic,
    )
}

fn stream_error(error: &Value) -> ModelError {
    use responses_protocol::ServiceFailure;
    // Chat-compatible and Responses endpoints use the same structured error
    // envelope. Never infer a class from a provider message or interpolate it.
    match ServiceFailure::from_error_object(error) {
        Some(ServiceFailure::QuotaExhausted) => ModelError::with_reason(
            ModelErrorKind::RequestRejected,
            ModelErrorReason::ProviderQuotaExhausted,
            "Chat service rejected the request because quota is exhausted",
        ),
        Some(ServiceFailure::RateLimited) => ModelError::with_reason(
            ModelErrorKind::RateLimited,
            ModelErrorReason::ResponsesStreamRateLimit,
            "Chat service rate limited this stream",
        ),
        Some(ServiceFailure::Authentication) => ModelError::new(
            ModelErrorKind::Authentication,
            "Chat service rejected authentication",
        ),
        Some(ServiceFailure::Unknown) => ModelError::with_reason(
            ModelErrorKind::Unavailable,
            ModelErrorReason::ResponsesServiceFailure,
            "Chat service ended this stream with an unclassified failure",
        ),
        None => invalid("Chat service returned a malformed in-stream error frame"),
    }
}

#[derive(Default)]
pub(super) struct SseDecoder {
    pending: Vec<u8>,
    data: Vec<String>,
    after_cr: bool,
    chat: bool,
    event_name: String,
    frame_bytes: usize,
}

impl SseDecoder {
    pub(super) fn is_complete(&self) -> bool {
        self.pending.is_empty() && self.data.is_empty() && self.event_name.is_empty()
    }

    #[cfg(test)]
    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<Vec<String>, ModelError> {
        let mut events = Vec::new();
        self.push_into(bytes, &mut events)?;
        Ok(events)
    }

    pub(super) fn push_into(
        &mut self,
        bytes: &[u8],
        events: &mut Vec<String>,
    ) -> Result<(), ModelError> {
        if bytes.is_empty() {
            return Ok(());
        }
        let bytes = if std::mem::take(&mut self.after_cr) {
            bytes.strip_prefix(b"\n").unwrap_or(bytes)
        } else {
            bytes
        };
        self.pending.extend_from_slice(bytes);
        let mut consumed = 0;
        while let Some(offset) = self.pending[consumed..]
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n'))
        {
            let end = consumed + offset;
            self.after_cr = self.pending[end] == b'\r' && end + 1 == self.pending.len();
            let line = std::str::from_utf8(&self.pending[consumed..end])
                .map_err(|_| invalid("invalid UTF-8 in SSE event"))?;
            if line.is_empty() {
                if self.event_name == "error" {
                    // Keep ordered frames before the named error in this
                    // transport chunk (especially an already-reported usage
                    // receipt). Even malformed named errors remain failures,
                    // never an ordinary choice or [DONE].
                    let frame =
                        super::parse_wire_json(&self.data.join("\n")).unwrap_or(Value::Null);
                    let error = frame
                        .get("error")
                        .filter(|e| !e.is_null())
                        .unwrap_or(&frame);
                    // A named error is not a provider choice, even if it
                    // carries a field called choices.
                    events.push(
                        json!({
                            "error": if error.is_null() { json!({}) } else { error.clone() },
                            "usage": frame["usage"]
                        })
                        .to_string(),
                    );
                    self.data.clear();
                }
                self.event_name.clear();
                self.frame_bytes = 0;
                if !self.data.is_empty() {
                    let event = self.data.join("\n");
                    let done = self.chat && event.trim() == "[DONE]";
                    events.push(event);
                    self.data.clear();
                    if done {
                        self.pending.clear();
                        return Ok(());
                    }
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                let data = data.strip_prefix(' ').unwrap_or(data);
                self.frame_bytes += data.len() + 1;
                if self.chat && self.frame_bytes > 4 * 1024 * 1024 {
                    return Err(invalid("oversized Chat SSE frame"));
                }
                self.data.push(data.to_owned());
            } else if self.chat
                && let Some(name) = line.strip_prefix("event:")
            {
                self.event_name = name.strip_prefix(' ').unwrap_or(name).to_owned();
            }
            consumed = end + 1;
            if self.pending[end] == b'\r' && self.pending.get(consumed) == Some(&b'\n') {
                consumed += 1;
            }
        }
        self.pending.drain(..consumed);
        if self.chat && self.pending.len() > 4 * 1024 * 1024 {
            return Err(invalid("oversized Chat SSE line"));
        }
        Ok(())
    }
}

#[derive(Default)]
struct StreamTurn {
    contract: StreamContract,
    dialect: Option<crate::ReasoningDialect>,
    google: bool,
    scope: Option<crate::ResponsesReplayScope>,
    signature: Option<String>,
    response_id: Option<String>,
    role: Option<String>,
    finish_reason: Option<String>,
    text: String,
    reasoning_content: Option<String>,
    calls: Calls,
    usage: ChatUsage,
    refused: bool,
}

fn opaque(value: &Value) -> bool {
    !value.is_null() && value != "" && !value.as_array().is_some_and(Vec::is_empty)
}

const CHOICE_OUTPUT: &[&str] = &[
    "text",
    "message",
    "tool_calls",
    "function_call",
    "content",
    "refusal",
    "reasoning_content",
    "reasoning",
    "extra_content",
];

fn statistics_only(choice: &Value, terminal: &str, reported: bool) -> bool {
    let delta = &choice["delta"];
    reported
        && choice["finish_reason"] == terminal
        && (delta.is_null() || delta.is_object())
        && (delta["role"].is_null() || delta["role"] == "" || delta["role"] == "assistant")
        && !CHOICE_OUTPUT.iter().any(|key| opaque(&choice[*key]))
        && ![
            "content",
            "reasoning_content",
            "reasoning",
            "tool_calls",
            "function_call",
            "refusal",
            "extra_content",
            "thought_signature",
            "thought_signatures",
        ]
        .iter()
        .any(|key| opaque(&delta[*key]))
}

impl StreamTurn {
    fn push(&mut self, data: &str) -> Result<(), ModelError> {
        let frame = super::parse_wire_json(data).map_err(|_| invalid("invalid Chat SSE JSON"))?;
        if !frame["object"].is_null() && frame["object"] != "chat.completion.chunk" {
            return Err(invalid("unexpected Chat response object"));
        }
        if [
            "delta",
            "message",
            "tool_calls",
            "function_call",
            "content",
            "finish_reason",
            "refusal",
            "reasoning_content",
            "reasoning",
            "extra_content",
            "thought_signature",
        ]
        .iter()
        .any(|key| opaque(&frame[*key]))
        {
            return Err(invalid("business output outside response choice"));
        }
        if !frame["id"].is_null() {
            let id = identity(&frame["id"])?;
            if self.response_id.as_ref().is_some_and(|saved| saved != id) {
                return Err(invalid("Chat response identity changed"));
            }
            self.response_id = Some(id.to_owned());
        }
        let receipt =
            self.dialect == Some(crate::ReasoningDialect::Minimax) && !frame["base_resp"].is_null();
        if receipt && frame["base_resp"]["status_code"] != 0 {
            return Err(invalid("MiniMax provider returned an error"));
        }
        let overflow = if let Some(error) = frame.get("error") {
            if !matches!(
                error["code"].as_str(),
                Some("context_length_exceeded" | "context_window_exceeded")
            ) || matches!(
                responses_protocol::ServiceFailure::from_error_object(error),
                Some(
                    responses_protocol::ServiceFailure::Authentication
                        | responses_protocol::ServiceFailure::QuotaExhausted
                )
            ) {
                let choice = frame["choices"].as_array().and_then(|choices| {
                    if let [choice] = choices.as_slice() {
                        Some(choice)
                    } else {
                        None
                    }
                });
                self.usage.observe(
                    &frame,
                    choice,
                    self.contract == StreamContract::SdkStrict || self.dialect.is_some(),
                )?;
                return Err(stream_error(error));
            }
            true
        } else {
            false
        };
        let choice = match frame["choices"].as_array().map(Vec::as_slice) {
            Some([]) => None,
            Some([choice]) if choice.is_object() => Some(choice),
            None if overflow && frame["choices"].is_null() => None,
            _ => return Err(invalid("expected zero or one Chat response choice")),
        };
        let reported = self.usage.observe(
            &frame,
            choice,
            self.contract == StreamContract::SdkStrict || self.dialect.is_some(),
        )?;
        if let Some(choice) = choice {
            if choice.get("index").is_some_and(|v| v.as_u64() != Some(0)) {
                return Err(invalid("SSE response choice index must be zero"));
            }
            if overflow {
                let delta = &choice["delta"];
                let role = &delta["role"];
                if CHOICE_OUTPUT.iter().any(|key| opaque(&choice[*key]))
                    || CHOICE_OUTPUT.iter().any(|key| opaque(&delta[*key]))
                    || opaque(&delta["thought_signature"])
                    || opaque(&delta["thought_signatures"])
                    || (!delta.is_null() && !delta.is_object())
                    || (!role.is_null() && role != "" && role != "assistant")
                    || (!choice["finish_reason"].is_null()
                        && !matches!(
                            choice["finish_reason"].as_str(),
                            Some("context_length_exceeded" | "context_window_exceeded")
                        ))
                {
                    return Err(invalid("Chat context error contains conflicting output"));
                }
                return Err(ModelError::input_overflow());
            }
            if let Some(reason) = self.finish_reason.as_deref() {
                if !statistics_only(choice, reason, reported) {
                    return Err(invalid("response choice arrived after finish_reason"));
                }
            } else {
                if !choice["finish_reason"].is_null() {
                    self.finish_reason = Some(
                        choice["finish_reason"]
                            .as_str()
                            .ok_or_else(|| invalid("Chat finish_reason is not text"))?
                            .to_owned(),
                    );
                }
                self.push_delta(&choice["delta"])?;
            }
        }
        if overflow {
            return Err(ModelError::input_overflow());
        }
        Ok(())
    }

    fn push_delta(&mut self, raw: &Value) -> Result<(), ModelError> {
        let delta = raw
            .as_object()
            .ok_or_else(|| invalid("SSE choice lacks delta object"))?;
        // An omitted, null or empty role does not replace the observed role.
        if let Some(role) = delta
            .get("role")
            .filter(|role| !role.is_null() && *role != "")
        {
            if role.as_str() != Some("assistant") {
                return Err(invalid(match (role, self.role.is_some()) {
                    (Value::String(_), false) => "sdk_delta_role_unexpected_before_assistant",
                    (Value::String(_), true) => "sdk_delta_role_unexpected_after_assistant",
                    (_, false) => "sdk_delta_role_non_string_before_assistant",
                    (_, true) => "sdk_delta_role_non_string_after_assistant",
                }));
            }
            self.role = Some("assistant".into());
        }

        if opaque(&raw["refusal"]) {
            if !raw["refusal"].is_string() {
                return Err(invalid("invalid Chat refusal"));
            }
            self.refused = true;
        }
        merge_signature(&mut self.signature, &raw["extra_content"], self.google)?;
        if ["thought_signature", "thought_signatures"]
            .iter()
            .any(|key| opaque(&raw[*key]))
            || !raw["function_call"].is_null()
        {
            return Err(invalid("unsupported Chat state"));
        }
        if !raw["content"].is_null() {
            self.text.push_str(
                raw["content"]
                    .as_str()
                    .ok_or_else(|| invalid("SSE content is not text"))?,
            );
        }
        // Both names carry plaintext reasoning. Prefer the explicit
        // reasoning_content field when aliases are both present in one delta.
        let primary = raw["reasoning_content"].as_str();
        let alias = raw["reasoning"].as_str();
        for field in ["reasoning_content", "reasoning"] {
            if !raw[field].is_null() && !raw[field].is_string() {
                return Err(invalid("SSE reasoning is not plaintext"));
            }
        }
        if let Some(content) = primary
            .filter(|text| !text.is_empty())
            .or(alias)
            .or(primary)
        {
            self.reasoning_content
                .get_or_insert_with(String::new)
                .push_str(content);
        }
        if !raw["tool_calls"].is_null() {
            for call in raw["tool_calls"]
                .as_array()
                .ok_or_else(|| invalid("tool_calls is not an array"))?
            {
                self.calls.push(
                    call,
                    self.contract == StreamContract::SdkStrict,
                    self.google,
                )?;
            }
        }
        Ok(())
    }

    fn finish_with_reasoning(
        self,
        options: &super::ReasoningOptions,
        requested_tools: bool,
    ) -> Result<ModelSample, ModelError> {
        self.finish(options, requested_tools)
    }

    fn finish(
        self,
        options: &super::ReasoningOptions,
        requested_tools: bool,
    ) -> Result<ModelSample, ModelError> {
        let usage = self.usage.result();
        self.finish_reply(options, requested_tools)
            .map_err(|error| error.with_usage(usage))
    }

    fn finish_reply(
        self,
        options: &super::ReasoningOptions,
        requested_tools: bool,
    ) -> Result<ModelSample, ModelError> {
        let Some(reason) = self.finish_reason.as_deref() else {
            return Err(invalid_response(
                ModelErrorReason::MissingTerminalEvent,
                "model stream ended without finish_reason",
            ));
        };
        if self.refused || matches!(reason, "content_filter" | "refusal") {
            return Err(ModelError::refusal());
        }
        match reason {
            "stop" | "tool_calls" => {}
            "length" => return Err(ModelError::output_limit()),
            "context_length_exceeded" | "context_window_exceeded" => {
                return Err(ModelError::input_overflow());
            }
            "network_error" => {
                return Err(ModelError::new(
                    ModelErrorKind::Unavailable,
                    "Chat service reported a network error",
                ));
            }
            _ => return Err(invalid("unsupported Chat terminal reason")),
        }
        let strict = self.contract == StreamContract::SdkStrict;
        let signed = self.calls.signed();
        if reason == "tool_calls" && self.calls.is_empty() {
            return Err(invalid("Chat terminal reason disagrees with tool batch"));
        }
        let tool_calls = self.calls.finish(strict, signed)?;
        if !tool_calls.is_empty() && !requested_tools {
            return Err(invalid("unexpected Chat tool call"));
        }
        // Without a declared replay dialect, reasoning is accepted as
        // auxiliary provider metadata, never relabelled as another dialect.
        let reasoning = self
            .reasoning_content
            .zip(options.dialect)
            .map(|(content, dialect)| crate::ReasoningState { dialect, content });
        let assistant_state = crate::AssistantState {
            reasoning,
            text: (!tool_calls.is_empty() && !self.text.is_empty()).then(|| self.text.clone()),
            chat: self
                .scope
                .filter(|_| signed || self.signature.is_some())
                .map(|scope| crate::history::ChatReplyState {
                    scope,
                    message: self.signature,
                    calls: tool_calls
                        .iter()
                        .map(|call| {
                            (
                                call.call_id.clone(),
                                call.thought_signatures
                                    .as_ref()
                                    .and_then(|s| s.first())
                                    .cloned(),
                            )
                        })
                        .collect(),
                }),
            ..Default::default()
        };
        options.validate_received(&assistant_state, requested_tools, !tool_calls.is_empty())?;
        let response = map_provider_turn(ProviderTurn {
            text: self.text,
            tool_calls,
            assistant_state,
        })?;
        Ok(ModelSample::new(response, self.usage.result()).with_context_input(self.usage.input()))
    }
}

#[cfg(test)]
pub(super) fn complete_turn(
    body: &Value,
    dialect: crate::ReasoningDialect,
) -> Result<ProviderTurn, ModelError> {
    use genai::chat::ToolCall;
    let choices = body["choices"]
        .as_array()
        .ok_or_else(|| invalid("SDK requires a complete choices array"))?;
    let choice = match choices.as_slice() {
        [choice] => choice,
        [] => {
            return Err(invalid_response(
                ModelErrorReason::EmptyResponse,
                "SDK response contained no choices",
            ));
        }
        _ => return Err(invalid("SDK requires exactly one complete choice")),
    };
    if !matches!(
        choice["finish_reason"].as_str(),
        Some("stop" | "tool_calls")
    ) {
        return Err(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "SDK response has no supported successful terminal reason",
        ));
    }
    let message = choice["message"]
        .as_object()
        .ok_or_else(|| invalid("SDK lacks assistant message"))?;
    if message.get("role").and_then(Value::as_str) != Some("assistant") {
        return Err(invalid(if message.get("role").is_none_or(Value::is_null) {
            "sdk_complete_role_missing"
        } else {
            "sdk_complete_role_invalid"
        }));
    }
    for field in ["refusal", "thought_signature", "thought_signatures"] {
        if message
            .get(field)
            .is_some_and(|value| !value.is_null() && value != "" && value != &json!([]))
        {
            return Err(invalid("SDK reasoning/refusal state is unsupported"));
        }
    }
    let text = match message.get("content") {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid("SDK content is not text")),
    };
    let mut tool_calls = Vec::new();
    if let Some(calls) = message.get("tool_calls").filter(|value| !value.is_null()) {
        for call in calls
            .as_array()
            .ok_or_else(|| invalid("SDK tool_calls is not an array"))?
        {
            if call["type"] != "function" {
                return Err(invalid("SDK unknown tool type"));
            }
            let id = call["id"].as_str().ok_or_else(|| {
                invalid_response(
                    ModelErrorReason::IncompleteToolIdentity,
                    "SDK tool lacks identity",
                )
            })?;
            let name = call["function"]["name"].as_str().ok_or_else(|| {
                invalid_response(
                    ModelErrorReason::IncompleteToolIdentity,
                    "SDK tool lacks function name",
                )
            })?;
            let arguments = call["function"]["arguments"].as_str().ok_or_else(|| {
                invalid_response(
                    ModelErrorReason::MalformedToolArguments,
                    "SDK tool arguments are not encoded JSON",
                )
            })?;
            let arguments = super::parse_wire_json(arguments)
                .ok()
                .filter(Value::is_object)
                .ok_or_else(|| {
                    invalid_response(
                        ModelErrorReason::MalformedToolArguments,
                        "model tool arguments must be a JSON object",
                    )
                })?;
            tool_calls.push(ToolCall {
                call_id: id.to_owned(),
                fn_name: name.to_owned(),
                fn_arguments: arguments,
                thought_signatures: None,
            });
        }
    }
    if choice["finish_reason"] == "tool_calls" && tool_calls.is_empty() {
        return Err(invalid("SDK terminal reason disagrees with tool batch"));
    }
    if message
        .get("function_call")
        .is_some_and(|value| !value.is_null())
    {
        return Err(invalid("SDK legacy function_call is unsupported"));
    }
    for key in ["reasoning_content", "reasoning"] {
        if message
            .get(key)
            .is_some_and(|value| !value.is_null() && !value.is_string())
        {
            return Err(invalid("SDK reasoning is not plaintext"));
        }
    }
    let reasoning = message
        .get("reasoning_content")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .or_else(|| message.get("reasoning").and_then(Value::as_str))
        .map(|content| crate::ReasoningState {
            dialect,
            content: content.to_owned(),
        });
    let assistant_text = (!tool_calls.is_empty() && !text.is_empty()).then(|| text.clone());
    Ok(ProviderTurn {
        text,
        tool_calls,
        assistant_state: crate::AssistantState {
            reasoning,
            text: assistant_text,
            chat: None,
            responses: None,
            gemini: None,
            anthropic: None,
            process_messages: Vec::new(),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::SseDecoder;

    fn tool_delta_result(
        contract: super::StreamContract,
        calls: Vec<serde_json::Value>,
    ) -> Result<super::ModelSample, super::ModelError> {
        let mut turn = super::StreamTurn {
            contract,
            ..Default::default()
        };
        for call in calls {
            turn.push(
                &serde_json::json!({"choices":[{"delta":{"role":"assistant","tool_calls":[call]}}]})
                    .to_string(),
            )?;
        }
        turn.push(
            &serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}]}).to_string(),
        )?;
        turn.finish_with_reasoning(
            &super::super::ReasoningOptions {
                dialect: Some(crate::ReasoningDialect::Mimo),
                ..Default::default()
            },
            true,
        )
    }

    #[tokio::test]
    async fn both_chat_stream_contracts_distinguish_known_failures_from_unknown_frames() {
        use super::{ModelErrorKind as Kind, ModelErrorReason as Reason, StreamContract};
        use serde_json::{Value, json};

        let terminal = |delta: Value, reason: &str| json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}]});
        let tool = |index, id: Value, name: Value, arguments: Value| {
            json!({"index":index,"type":"function","id":id,
                "function":{"name":name,"arguments":arguments}})
        };
        const SECRET: &str = "PRIVATE_DO_NOT_DISCLOSE";
        let cases = [
            (
                json!({"error":{"code":"rate_limit_exceeded","message":SECRET}}),
                false,
                Kind::RateLimited,
                Reason::ResponsesStreamRateLimit,
            ),
            (
                json!({"error":{"type":"rate_limit_error","code":"insufficient_quota","message":SECRET}}),
                false,
                Kind::RequestRejected,
                Reason::ProviderQuotaExhausted,
            ),
            (
                json!({"error":{"code":SECRET,"message":"insufficient_quota"}}),
                false,
                Kind::Unavailable,
                Reason::ResponsesServiceFailure,
            ),
            (
                json!({"error":SECRET}),
                false,
                Kind::InvalidResponse,
                Reason::ProviderResponseParse,
            ),
            (
                terminal(json!({"role":"assistant"}), "stop"),
                true,
                Kind::InvalidResponse,
                Reason::EmptyResponse,
            ),
            (
                json!({"choices":[{"index":0,"delta":{"role":"assistant","content":SECRET},"finish_reason":null}]}),
                false,
                Kind::InvalidResponse,
                Reason::MissingTerminalEvent,
            ),
            (
                terminal(
                    json!({"role":"assistant","tool_calls":[tool(0,json!(17),json!("inspect"),json!("{}"))]}),
                    "tool_calls",
                ),
                true,
                Kind::InvalidResponse,
                Reason::IncompleteToolIdentity,
            ),
            (
                terminal(
                    json!({"role":"assistant","tool_calls":[tool(0,json!(SECRET),json!(17),json!("{}"))]}),
                    "tool_calls",
                ),
                true,
                Kind::InvalidResponse,
                Reason::IncompleteToolIdentity,
            ),
            (
                terminal(
                    json!({"role":"assistant","tool_calls":[tool(0,json!("id"),json!("inspect"),json!({"path":SECRET}))]}),
                    "tool_calls",
                ),
                true,
                Kind::InvalidResponse,
                Reason::MalformedToolArguments,
            ),
            (
                terminal(
                    json!({"role":"assistant","tool_calls":[
                        tool(0,json!(SECRET),json!("inspect"),json!("{}")),
                        tool(1,json!(SECRET),json!("inspect"),json!("{}")),
                    ]}),
                    "tool_calls",
                ),
                true,
                Kind::InvalidResponse,
                Reason::DuplicateToolCallId,
            ),
        ];
        let client = reqwest::Client::builder().no_proxy().build().unwrap();
        let options = super::super::ReasoningOptions {
            dialect: Some(crate::ReasoningDialect::Mimo),
            ..Default::default()
        };
        for contract in [StreamContract::Custom, StreamContract::SdkStrict] {
            for (frame, done, kind, reason) in &cases {
                let mut stream = format!("data: {frame}\n\n");
                if *done {
                    stream.push_str("data: [DONE]\n\n");
                }
                let (url, worker) = super::super::configured::wire_tests::mock(stream, 200);
                let response = client.post(url).json(&json!({})).send().await.unwrap();
                let error = super::read_stream(
                    response,
                    &options,
                    true,
                    contract,
                    &mut super::super::IgnoreModelContent,
                )
                .await
                .unwrap_err();
                assert_eq!(error.is_retryable(), *kind == Kind::RateLimited, "{frame}");
                let (actual_kind, actual_reason, diagnostic) = error.into_parts();
                assert_eq!(
                    (actual_kind, actual_reason),
                    (*kind, Some(*reason)),
                    "{frame}"
                );
                assert!(!diagnostic.contains(SECRET), "{diagnostic}");
                worker.join().unwrap();
            }
        }
    }

    #[test]
    fn usage_cache_details_follow_stream_contract() {
        use super::StreamContract;
        use serde_json::{Value, json};

        fn usage_for(contract: StreamContract, usage: Value) -> Option<super::TokenUsage> {
            let mut turn = super::StreamTurn {
                contract,
                ..Default::default()
            };
            turn.push(&json!({"choices":[],"usage":usage}).to_string())
                .unwrap();
            turn.push(
                &json!({"choices":[{"index":0,"delta":{"role":"assistant","content":"answer"},"finish_reason":"stop"}]})
                    .to_string(),
            )
            .unwrap();
            turn.finish_with_reasoning(
                &super::super::ReasoningOptions {
                    dialect: Some(crate::ReasoningDialect::Mimo),
                    ..Default::default()
                },
                false,
            )
            .unwrap()
            .into_parts()
            .1
        }

        let reported = json!({
            "prompt_tokens": 100,
            "completion_tokens": 5,
            "prompt_tokens_details": {"cached_tokens": 40}
        });
        for contract in [StreamContract::Custom, StreamContract::SdkStrict] {
            let usage = usage_for(contract, reported.clone()).unwrap();
            assert_eq!(usage.input_tokens(), 100);
            assert_eq!(usage.output_tokens(), 5);
            assert_eq!(usage.cached_input_tokens(), Some(40));

            assert_eq!(
                usage_for(contract, json!({"prompt_tokens":100,"completion_tokens":5}))
                    .and_then(|usage| usage.cached_input_tokens()),
                None
            );
            assert_eq!(
                usage_for(
                    contract,
                    json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":null}})
                )
                .and_then(|usage| usage.cached_input_tokens()),
                None
            );
            assert_eq!(
                usage_for(
                    contract,
                    json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":"40"}})
                )
                .and_then(|usage| usage.cached_input_tokens()),
                None
            );
        }
        // Read explicit zero directly from the raw provider fields in both contracts.
        assert_eq!(
            usage_for(
                StreamContract::Custom,
                json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":0}})
            )
            .unwrap()
            .cached_input_tokens(),
            Some(0)
        );
        assert_eq!(
            usage_for(
                StreamContract::SdkStrict,
                json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":0}})
            )
            .unwrap()
            .cached_input_tokens(),
            Some(0)
        );
        // DeepSeek reports cache hits at the usage top level in the SDK stream.
        assert_eq!(
            usage_for(
                StreamContract::SdkStrict,
                json!({"prompt_tokens":100,"completion_tokens":5,"prompt_cache_hit_tokens":40})
            )
            .unwrap()
            .cached_input_tokens(),
            Some(40)
        );
        // The same fallback applies to compatible endpoints.
        assert_eq!(
            usage_for(
                StreamContract::Custom,
                json!({"prompt_tokens":100,"completion_tokens":5,"prompt_cache_hit_tokens":40})
            )
            .and_then(|usage| usage.cached_input_tokens()),
            Some(40)
        );
        // Prompt details remain primary when both fields are present.
        assert_eq!(
            usage_for(
                StreamContract::SdkStrict,
                json!({
                    "prompt_tokens":100,
                    "completion_tokens":5,
                    "prompt_tokens_details":{"cached_tokens":40},
                    "prompt_cache_hit_tokens":70
                })
            )
            .unwrap()
            .cached_input_tokens(),
            Some(40)
        );

        // Raw Chat reads the OpenAI-compatible cache-write detail.
        assert_eq!(
            usage_for(
                StreamContract::Custom,
                json!({
                    "prompt_tokens":100,
                    "completion_tokens":5,
                    "prompt_tokens_details":{"cached_tokens":40,"cache_write_tokens":10}
                })
            )
            .unwrap()
            .cache_write_input_tokens(),
            Some(10)
        );
        assert_eq!(
            usage_for(
                StreamContract::Custom,
                json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cached_tokens":40}})
            )
            .unwrap()
            .cache_write_input_tokens(),
            None
        );
        assert_eq!(
            usage_for(
                StreamContract::Custom,
                json!({
                    "prompt_tokens":100,
                    "completion_tokens":5,
                    "prompt_tokens_details":{"cached_tokens":40,"cache_write_tokens":0}
                })
            )
            .unwrap()
            .cache_write_input_tokens(),
            Some(0)
        );
        for malformed in [
            json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cache_write_tokens":null}}),
            json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cache_write_tokens":"10"}}),
            json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":null}),
        ] {
            assert_eq!(
                usage_for(StreamContract::Custom, malformed)
                    .unwrap()
                    .cache_write_input_tokens(),
                None
            );
        }

        // SDK Chat prefers cache_creation_tokens, with cache_write_tokens as a fallback.
        assert_eq!(
            usage_for(
                StreamContract::SdkStrict,
                json!({
                    "prompt_tokens":100,
                    "completion_tokens":5,
                    "prompt_tokens_details":{"cache_creation_tokens":10}
                })
            )
            .unwrap()
            .cache_write_input_tokens(),
            Some(10)
        );
        assert_eq!(
            usage_for(
                StreamContract::SdkStrict,
                json!({
                    "prompt_tokens":100,
                    "completion_tokens":5,
                    "prompt_tokens_details":{"cache_write_tokens":10}
                })
            )
            .unwrap()
            .cache_write_input_tokens(),
            Some(10)
        );
        assert_eq!(
            usage_for(
                StreamContract::SdkStrict,
                json!({
                    "prompt_tokens":100,
                    "completion_tokens":5,
                    "prompt_tokens_details":{"cache_creation_tokens":0}
                })
            )
            .unwrap()
            .cache_write_input_tokens(),
            Some(0)
        );
        for malformed in [
            json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cache_creation_tokens":null}}),
            json!({"prompt_tokens":100,"completion_tokens":5,"prompt_tokens_details":{"cache_creation_tokens":"10"}}),
        ] {
            assert_eq!(
                usage_for(StreamContract::SdkStrict, malformed)
                    .and_then(|usage| usage.cache_write_input_tokens()),
                None
            );
        }
    }

    #[test]
    fn nullable_tool_deltas_preserve_interleaved_calls_and_arguments() {
        use super::StreamContract;
        use serde_json::json;
        for contract in [StreamContract::Custom, StreamContract::SdkStrict] {
            let sample = tool_delta_result(contract, vec![
                json!({"index":0,"id":null,"function":null}),
                json!({"index":0,"id":"a","type":"function","function":{"name":"read_file","arguments":"{\"path\":"}}),
                json!({"index":1,"id":"b","type":"function","function":{"name":"list_files","arguments":null}}),
                json!({"index":1,"id":null,"type":null,"function":{"name":null,"arguments":"{}"}}),
                json!({"index":0,"id":null,"function":{"name":null,"arguments":"\"src/main.rs\"}"}}),
                json!({"index":0,"function":{"arguments":null}}),
            ]).unwrap();
            let (response, _) = sample.into_parts();
            let (crate::ModelResponse::ToolCalls(batch), _) = response.into_assistant_parts()
            else {
                panic!("complete tool batch")
            };
            assert_eq!(batch.len(), 2);
            let calls = batch.intents();
            assert_eq!(calls[0].provider_call_id().as_str(), "a");
            assert_eq!(calls[0].tool_name(), "read_file");
            assert_eq!(calls[0].arguments(), r#"{"path":"src/main.rs"}"#);
            assert_eq!(calls[1].provider_call_id().as_str(), "b");
            assert_eq!(calls[1].tool_name(), "list_files");
            assert_eq!(calls[1].arguments(), "{}");
        }
    }

    #[test]
    fn nullable_tool_deltas_do_not_relax_invalid_or_incomplete_batch_admission() {
        use super::StreamContract;
        use serde_json::{Value, json};
        let complete = json!({"index":0,"id":"a","type":"function","function":{"name":"read_file","arguments":"{}"}});
        for contract in [StreamContract::Custom, StreamContract::SdkStrict] {
            // Null means no update; actual identity replacements and invalid shapes remain errors.
            for delta in [
                json!({"index":0,"id":"changed"}),
                json!({"index":0,"id":""}),
                json!({"index":0,"id":7}),
                json!({"index":0,"type":"other"}),
                json!({"index":0,"type":7}),
                json!({"index":0,"function":7}),
                json!({"index":0,"function":{"name":"changed"}}),
                json!({"index":0,"function":{"name":""}}),
                json!({"index":0,"function":{"name":7}}),
                json!({"index":0,"function":{"arguments":{}}}),
                json!({"index":null}),
                json!({"id":null}),
            ] {
                assert!(
                    tool_delta_result(contract, vec![complete.clone(), delta.clone()]).is_err(),
                    "accepted invalid delta: {delta}"
                );
            }
            for pointer in ["/id", "/function/name", "/function/arguments", "/function"] {
                let mut incomplete = complete.clone();
                *incomplete.pointer_mut(pointer).unwrap() = Value::Null;
                assert!(
                    tool_delta_result(contract, vec![incomplete]).is_err(),
                    "accepted missing {pointer}"
                );
            }
            let mut malformed = complete.clone();
            malformed["function"]["arguments"] = json!("{");
            assert!(tool_delta_result(contract, vec![malformed]).is_err());
            let mut duplicate = complete.clone();
            duplicate["index"] = json!(1);
            assert!(tool_delta_result(contract, vec![complete.clone(), duplicate]).is_err());
        }
        let mut untyped = complete;
        untyped["type"] = Value::Null;
        assert!(tool_delta_result(StreamContract::SdkStrict, vec![untyped]).is_err());
    }

    #[test]
    fn strict_role_diagnostics_distinguish_shape_and_seen_state() {
        use super::{StreamContract, StreamTurn, complete_turn};
        use serde_json::json;
        for (role, shape) in [
            (json!(7), "non_string"),
            (json!("private-role"), "unexpected"),
        ] {
            for seen in [false, true] {
                let mut turn = StreamTurn {
                    contract: StreamContract::SdkStrict,
                    ..Default::default()
                };
                if seen {
                    turn.push(&json!({"choices":[{"delta":{"role":"assistant"}}]}).to_string())
                        .unwrap();
                }
                let error = turn
                    .push(&json!({"choices":[{"delta":{"role":role}}]}).to_string())
                    .unwrap_err();
                let diagnostic = error.into_parts().2;
                assert_eq!(
                    diagnostic,
                    format!(
                        "sdk_delta_role_{shape}_{}",
                        if seen {
                            "after_assistant"
                        } else {
                            "before_assistant"
                        }
                    )
                );
                assert!(!diagnostic.contains("private-role"));
            }
        }
        for (message, expected) in [
            (json!({"content":"answer"}), "sdk_complete_role_missing"),
            (
                json!({"role":null,"content":"answer"}),
                "sdk_complete_role_missing",
            ),
            (
                json!({"role":"private-role","content":"answer"}),
                "sdk_complete_role_invalid",
            ),
        ] {
            let error = complete_turn(
                &json!({"choices":[{"message":message,"finish_reason":"stop"}]}),
                crate::ReasoningDialect::Mimo,
            )
            .err()
            .unwrap();
            assert_eq!(error.into_parts().2, expected);
        }
    }

    #[test]
    fn sse_decodes_arbitrary_byte_chunks_utf8_crlf_comments_and_multiline_data() {
        let input = ": heartbeat\r\nevent: message\r\ndata: {\r\ndata: \"text\":\"中文\"}\r\n\r\ndata: [DONE]\r\n\r\n".as_bytes();
        for size in 1..=input.len() {
            let mut decoder = SseDecoder::default();
            let mut events = Vec::new();
            for chunk in input.chunks(size) {
                events.extend(decoder.push(chunk).unwrap());
            }
            assert_eq!(
                events,
                ["{\n\"text\":\"中文\"}", "[DONE]"],
                "chunk size {size}"
            );
        }
    }
}
