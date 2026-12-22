//! Narrow Chat Completions wire adapter. The SDK streamer drops later calls in
//! non-terminal tool_calls arrays, so aggregate the complete protocol here.
use std::collections::BTreeMap;

use genai::chat::{ChatRole, ContentPart, ToolCall};
use serde_json::{Value, json};

use super::chat::{ProviderTurn, map_provider_turn, to_genai_request_with_images};
use super::{
    ModelAuth, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelSample, TokenUsage,
};

pub(super) fn request_body(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
    reasoning: &super::ReasoningOptions,
) -> Result<Value, ModelError> {
    request_body_with_images(request, model, max_output, extra, reasoning, true)
}

pub(super) fn request_body_with_images(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
    reasoning: &super::ReasoningOptions,
    include_user_images: bool,
) -> Result<Value, ModelError> {
    let converted = to_genai_request_with_images(request, reasoning, include_user_images)?;
    let mut messages =
        vec![json!({"role":"system","content":converted.system.unwrap_or_default()})];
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
    client: &reqwest::Client,
    endpoint: &str,
    auth: &ModelAuth,
    body: Value,
    reasoning: &super::ReasoningOptions,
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
    if let ModelAuth::Bearer(token) = auth {
        request = request.bearer_auth(token);
    }
    let response = request.send().await.map_err(transport_error)?;
    if !response.status().is_success() {
        let status = response.status();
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
        .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
    }
    read_stream(
        response,
        reasoning,
        requested_tools,
        StreamContract::Custom,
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

pub(super) async fn read_stream(
    mut response: reqwest::Response,
    reasoning: &super::ReasoningOptions,
    requested_tools: bool,
    contract: StreamContract,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    let mut decoder = SseDecoder::default();
    let mut turn = StreamTurn {
        contract,
        ..StreamTurn::default()
    };
    let mut publisher = super::ContentPublisher::new(observer);
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        for data in decoder.push(&chunk)? {
            if data.trim() == "[DONE]" {
                return turn.finish_with_reasoning(reasoning, requested_tools);
            }
            turn.push(&data)?;
            publisher.publish(if turn.calls.is_empty() {
                super::ModelContentUpdate::Snapshot(turn.text.clone())
            } else {
                super::ModelContentUpdate::Withdrawn
            });
        }
    }
    Err(ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::MissingTerminalEvent,
        "model stream ended without [DONE]",
    ))
}

pub(super) fn transport_error(error: reqwest::Error) -> ModelError {
    let kind = if error.is_timeout() {
        ModelErrorKind::DeadlineExceeded
    } else {
        ModelErrorKind::Unavailable
    };
    let fact = super::ModelTransportKind::from_reqwest(&error);
    ModelError::transient(kind, fact.diagnostic())
        .with_facts(super::ModelFailureFacts::Transport(fact))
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
        // Keep Chat's existing stop-on-stream-error behavior. Unlike an
        // HTTP 429 this may follow already-observed content.
        Some(ServiceFailure::RateLimited) => invalid_response(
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
}

impl SseDecoder {
    pub(super) fn is_complete(&self) -> bool {
        self.pending.is_empty() && self.data.is_empty()
    }

    pub(super) fn push(&mut self, bytes: &[u8]) -> Result<Vec<String>, ModelError> {
        self.pending.extend_from_slice(bytes);
        let mut events = Vec::new();
        let mut consumed = 0;
        while let Some(offset) = self.pending[consumed..]
            .iter()
            .position(|b| matches!(b, b'\r' | b'\n'))
        {
            let end = consumed + offset;
            if self.pending[end] == b'\r' && end + 1 == self.pending.len() {
                break;
            }
            let line = std::str::from_utf8(&self.pending[consumed..end])
                .map_err(|_| invalid("invalid UTF-8 in SSE event"))?;
            if line.is_empty() {
                if !self.data.is_empty() {
                    events.push(self.data.join("\n"));
                    self.data.clear();
                }
            } else if let Some(data) = line.strip_prefix("data:") {
                self.data
                    .push(data.strip_prefix(' ').unwrap_or(data).to_owned());
            }
            consumed = end + 1;
            if self.pending[end] == b'\r' && self.pending.get(consumed) == Some(&b'\n') {
                consumed += 1;
            }
        }
        self.pending.drain(..consumed);
        Ok(events)
    }
}

#[derive(Default)]
struct StreamTurn {
    contract: StreamContract,
    role: Option<String>,
    finish_reason: Option<String>,
    typed_calls: std::collections::BTreeSet<u64>,
    text: String,
    reasoning_content: Option<String>,
    calls: BTreeMap<u64, ToolCall>,
    usage: Option<TokenUsage>,
    finished: bool,
}

impl StreamTurn {
    fn push(&mut self, data: &str) -> Result<(), ModelError> {
        let value: Value = serde_json::from_str(data).map_err(|error| {
            if self.contract == StreamContract::SdkStrict {
                invalid("invalid SDK SSE JSON")
            } else {
                invalid(format!("invalid SSE JSON: {error}"))
            }
        })?;
        if let Some(error) = value.get("error") {
            return Err(stream_error(error));
        }
        if self.contract == StreamContract::SdkStrict {
            if let Some(raw) = value.get("usage").filter(|v| !v.is_null()) {
                let usage =
                    serde_json::from_value::<genai::chat::Usage>(raw.clone()).unwrap_or_default();
                // Primary source: the OpenAI-compatible prompt details. genai 0.6.5
                // normalizes zero details to `None`; an explicit zero cache miss is
                // therefore indistinguishable from an absent report for this field.
                let details_cached = raw
                    .get("prompt_tokens_details")
                    .and_then(|details| details.get("cached_tokens"));
                let cached_input_tokens = if details_cached.is_some() {
                    usage
                        .prompt_tokens_details
                        .as_ref()
                        .and_then(|details| details.cached_tokens)
                        .and_then(|n| u64::try_from(n).ok())
                } else {
                    // DeepSeek reports cache hits on the usage object itself.
                    raw.get("prompt_cache_hit_tokens").and_then(Value::as_u64)
                };
                // genai maps `cache_creation_tokens` from provider prompts that
                // report a cache-write breakdown. DeepSeek/MiMo omit it, so the
                // fixed SDK path leaves cache writes unreported. genai's
                // zero-as-none normalization also hides an explicit zero.
                let cache_write_input_tokens = usage
                    .prompt_tokens_details
                    .as_ref()
                    .and_then(|details| details.cache_creation_tokens)
                    .and_then(|n| u64::try_from(n).ok());
                self.usage = usage
                    .prompt_tokens
                    .and_then(|n| u64::try_from(n).ok())
                    .map(|input| {
                        TokenUsage::with_cached_and_write(
                            input,
                            cached_input_tokens,
                            cache_write_input_tokens,
                            usage
                                .completion_tokens
                                .and_then(|n| u64::try_from(n).ok())
                                .unwrap_or(0),
                        )
                    });
            }
        } else if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null())
            && let Some(input) = usage["prompt_tokens"].as_u64()
        {
            let cached_input_tokens = usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cached_tokens"))
                .and_then(Value::as_u64);
            let cache_write_input_tokens = usage
                .get("prompt_tokens_details")
                .and_then(|details| details.get("cache_write_tokens"))
                .and_then(Value::as_u64);
            self.usage = Some(TokenUsage::with_cached_and_write(
                input,
                cached_input_tokens,
                cache_write_input_tokens,
                usage["completion_tokens"].as_u64().unwrap_or(0),
            ));
        }
        let choices = value["choices"]
            .as_array()
            .ok_or_else(|| invalid("SSE event lacks choices array"))?;
        if choices.len() > 1 {
            return Err(invalid("multiple response choices are unsupported"));
        }
        let Some(choice) = choices.first() else {
            return Ok(());
        };
        if self.finished {
            return Err(invalid("response choice arrived after finish_reason"));
        }
        if choice
            .get("index")
            .is_some_and(|index| index.as_u64() != Some(0))
        {
            return Err(invalid("SSE response choice index must be zero"));
        }
        if self.contract == StreamContract::SdkStrict
            && choice
                .get("finish_reason")
                .is_some_and(|reason| !reason.is_null() && !reason.is_string())
        {
            return Err(invalid("SDK finish_reason is not text"));
        }
        if let Some(reason) = choice["finish_reason"].as_str() {
            if !matches!(reason, "stop" | "tool_calls" | "function_call") {
                return Err(if self.contract == StreamContract::SdkStrict {
                    invalid("SDK response has unsupported terminal reason")
                } else {
                    invalid("model response has unsupported terminal reason")
                });
            }
            self.finished = true;
            self.finish_reason = Some(reason.to_owned());
        }
        let delta = choice["delta"]
            .as_object()
            .ok_or_else(|| invalid("SSE choice lacks delta object"))?;
        if self.contract == StreamContract::SdkStrict {
            // A null role is an absent delta, not a replacement of the observed role.
            if let Some(role) = delta.get("role").filter(|role| !role.is_null()) {
                if role.as_str() != Some("assistant") {
                    return Err(invalid(match (role, self.role.is_some()) {
                        (Value::String(text), false) if text.is_empty() => {
                            "sdk_delta_role_empty_before_assistant"
                        }
                        (Value::String(text), true) if text.is_empty() => {
                            "sdk_delta_role_empty_after_assistant"
                        }
                        (Value::String(_), false) => "sdk_delta_role_unexpected_before_assistant",
                        (Value::String(_), true) => "sdk_delta_role_unexpected_after_assistant",
                        (_, false) => "sdk_delta_role_non_string_before_assistant",
                        (_, true) => "sdk_delta_role_non_string_after_assistant",
                    }));
                }
                self.role = Some("assistant".into());
            }
            for field in ["refusal", "function_call"] {
                if delta.get(field).is_some_and(|v| {
                    !v.is_null() && (field == "function_call" || (v != "" && v != &json!([])))
                }) {
                    return Err(invalid(
                        "SDK refusal or legacy function_call is unsupported",
                    ));
                }
            }
        }
        if let Some(text) = delta.get("content").filter(|v| !v.is_null()) {
            self.text.push_str(
                text.as_str()
                    .ok_or_else(|| invalid("SSE content is not text"))?,
            );
        }
        if let Some(reasoning) = delta
            .get("reasoning_content")
            .filter(|value| !value.is_null())
        {
            let text = reasoning
                .as_str()
                .ok_or_else(|| invalid("SSE reasoning_content is not plaintext"))?;
            self.reasoning_content
                .get_or_insert_with(String::new)
                .push_str(text);
        }
        for field in ["reasoning", "thought_signature", "thought_signatures"] {
            if delta.get(field).is_some_and(|value| {
                !value.is_null()
                    && value != ""
                    && (self.contract != StreamContract::SdkStrict || value != &json!([]))
            }) {
                return Err(invalid("unsupported opaque reasoning state"));
            }
        }
        if let Some(calls) = delta.get("tool_calls").filter(|v| !v.is_null()) {
            for call in calls
                .as_array()
                .ok_or_else(|| invalid("tool_calls is not an array"))?
            {
                let index = call["index"]
                    .as_u64()
                    .ok_or_else(|| invalid("tool call lacks stream index"))?;
                // Optional null fields carry no update. Only an observed concrete type
                // satisfies strict admission; final identity/JSON checks still apply.
                if let Some(kind) = call.get("type").filter(|value| !value.is_null()) {
                    if kind.as_str() != Some("function") {
                        return Err(invalid("unsupported streamed tool call type"));
                    }
                    self.typed_calls.insert(index);
                }
                let target = self.calls.entry(index).or_insert_with(|| ToolCall {
                    call_id: String::new(),
                    fn_name: String::new(),
                    fn_arguments: Value::String(String::new()),
                    thought_signatures: None,
                });
                if let Some(id) = call.get("id").filter(|value| !value.is_null()) {
                    let id = id.as_str().ok_or_else(|| {
                        invalid_response(
                            ModelErrorReason::IncompleteToolIdentity,
                            "tool call id is not text",
                        )
                    })?;
                    if !target.call_id.is_empty() && target.call_id != id {
                        return Err(invalid("tool call stream index changed identity"));
                    }
                    target.call_id = id.to_owned();
                }
                if let Some(function) = call.get("function").filter(|value| !value.is_null()) {
                    if !function.is_object() {
                        return Err(invalid("tool function delta is not an object"));
                    }
                    if let Some(name) = function.get("name").filter(|value| !value.is_null()) {
                        let name = name.as_str().ok_or_else(|| {
                            invalid_response(
                                ModelErrorReason::IncompleteToolIdentity,
                                "tool name is not text",
                            )
                        })?;
                        if !target.fn_name.is_empty() && target.fn_name != name {
                            return Err(invalid("tool stream index changed function"));
                        }
                        target.fn_name = name.to_owned();
                    }
                    if let Some(arguments) =
                        function.get("arguments").filter(|value| !value.is_null())
                    {
                        let arguments = arguments.as_str().ok_or_else(|| {
                            invalid_response(
                                ModelErrorReason::MalformedToolArguments,
                                "tool arguments delta is not text",
                            )
                        })?;
                        let Value::String(accumulated) = &mut target.fn_arguments else {
                            unreachable!()
                        };
                        accumulated.push_str(arguments);
                    }
                }
            }
        }
        Ok(())
    }

    fn finish_with_reasoning(
        self,
        options: &super::ReasoningOptions,
        requested_tools: bool,
    ) -> Result<ModelSample, ModelError> {
        if !self.finished {
            return Err(ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::MissingTerminalEvent,
                "model stream returned [DONE] without finish_reason",
            ));
        }
        if self.contract == StreamContract::SdkStrict {
            if self.calls.keys().enumerate().any(|(expected, index)| {
                *index != expected as u64 || !self.typed_calls.contains(index)
            }) {
                return Err(invalid("SDK stream has incomplete tool indexes or types"));
            }
            // This is the assembled protocol message, not a second HTTP response.
            // Reuse the complete-message admission rules before any tool is exposed.
            let mut message = json!({"role":self.role,"content":self.text});
            if let Some(reasoning) = self.reasoning_content {
                message["reasoning_content"] = json!(reasoning);
            }
            if !self.calls.is_empty() {
                message["tool_calls"]=json!(self.calls.values().map(|call|json!({"id":call.call_id,"type":"function","function":{"name":call.fn_name,"arguments":call.fn_arguments.as_str().unwrap_or_default()}})).collect::<Vec<_>>());
            }
            let turn = complete_turn(
                &json!({"choices":[{"message":message,"finish_reason":self.finish_reason}]}),
                options.dialect.expect("SDK Chat dialect"),
            )?;
            options.validate_received(
                &turn.assistant_state,
                requested_tools,
                !turn.tool_calls.is_empty(),
            )?;
            return map_provider_turn(turn).map(|response| ModelSample::new(response, self.usage));
        }
        let reasoning = match self.reasoning_content {
            Some(content) => Some(crate::ReasoningState {
                dialect: options.dialect.ok_or_else(|| {
                    invalid("custom reasoning_content requires a declared dialect")
                })?,
                content,
            }),
            None => None,
        };
        let assistant_state = crate::AssistantState {
            reasoning,
            text: (!self.calls.is_empty() && !self.text.is_empty()).then(|| self.text.clone()),
            responses: None,
            gemini: None,
            anthropic: None,
            process_messages: Vec::new(),
        };
        options.validate_received(&assistant_state, requested_tools, !self.calls.is_empty())?;
        map_provider_turn(ProviderTurn {
            text: self.text,
            tool_calls: self.calls.into_values().collect(),
            assistant_state,
        })
        .map(|response| ModelSample::new(response, self.usage))
    }
}

pub(super) fn complete_turn(
    body: &Value,
    dialect: crate::ReasoningDialect,
) -> Result<ProviderTurn, ModelError> {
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
    for field in [
        "reasoning",
        "refusal",
        "thought_signature",
        "thought_signatures",
    ] {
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
            tool_calls.push(ToolCall {
                call_id: id.to_owned(),
                fn_name: name.to_owned(),
                fn_arguments: Value::String(arguments.to_owned()),
                thought_signatures: None,
            });
        }
    }
    if (choice["finish_reason"] == "tool_calls") == tool_calls.is_empty() {
        return Err(invalid("SDK terminal reason disagrees with tool batch"));
    }
    if message
        .get("function_call")
        .is_some_and(|value| !value.is_null())
    {
        return Err(invalid("SDK legacy function_call is unsupported"));
    }
    let reasoning = match message.get("reasoning_content") {
        None | Some(Value::Null) => None,
        Some(Value::String(content)) => Some(crate::ReasoningState {
            dialect,
            content: content.clone(),
        }),
        _ => return Err(invalid("SDK reasoning_content is not plaintext")),
    };
    let assistant_text = (!tool_calls.is_empty() && !text.is_empty()).then(|| text.clone());
    Ok(ProviderTurn {
        text,
        tool_calls,
        assistant_state: crate::AssistantState {
            reasoning,
            text: assistant_text,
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
                Kind::InvalidResponse,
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
                terminal(json!({"role":"assistant","content":SECRET}), "stop"),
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
                assert!(!error.is_retryable(), "{frame}");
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
        // Raw JSON preserves an explicit zero; genai normalizes zero details to None.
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
            None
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
        // The raw top-level fallback is scoped to the SDK branch.
        assert_eq!(
            usage_for(
                StreamContract::Custom,
                json!({"prompt_tokens":100,"completion_tokens":5,"prompt_cache_hit_tokens":40})
            )
            .and_then(|usage| usage.cached_input_tokens()),
            None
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

        // SDK Chat uses genai's mapped cache-creation field (Anthropic semantics),
        // not the raw OpenAI-compatible cache-write key.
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
            None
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
            None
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
            (json!(""), "empty"),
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
