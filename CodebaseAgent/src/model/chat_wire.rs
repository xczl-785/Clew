//! Narrow Chat Completions wire adapter. The SDK streamer drops later calls in
//! non-terminal tool_calls arrays, so aggregate the complete protocol here.
use std::collections::BTreeMap;

use genai::chat::{ChatRole, ContentPart, ToolCall};
use serde_json::{Value, json};

use super::chat::{ProviderTurn, map_provider_turn, to_genai_request};
use super::{
    ModelAuth, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelSample, TokenUsage,
};

pub(super) fn request_body(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
) -> Result<Value, ModelError> {
    let converted = to_genai_request(request)?;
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
        for part in message.content {
            match part {
                ContentPart::Text(content) => text.push_str(&content),
                ContentPart::ToolCall(call) => calls.push(json!({"id":call.call_id,"type":"function","function":{"name":call.fn_name,"arguments":call.fn_arguments.to_string()}})),
                ContentPart::ToolResponse(result) => output = Some(result),
                ContentPart::ReasoningContent(content) => reasoning_content = Some(content),
                _ => return Err(invalid("unsupported history content")),
            }
        }
        let mut output_message = json!({"role":role,"content":text});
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
    if !request.tools().is_empty() {
        body["tools"] = json!(request.tools().iter().map(|tool| json!({"type":"function","function":{"name":tool.name(),"description":tool.description(),"parameters":tool.parameters()}})).collect::<Vec<_>>());
    }
    body.as_object_mut()
        .expect("object")
        .extend(extra.as_object().expect("validated extra body").clone());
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
    let mut response = request.send().await.map_err(transport_error)?;
    if !response.status().is_success() {
        let status = response.status();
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
    let mut decoder = SseDecoder::default();
    let mut turn = StreamTurn::default();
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
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        diagnostic,
    )
}

#[derive(Default)]
pub(super) struct SseDecoder {
    pending: Vec<u8>,
    data: Vec<String>,
}

impl SseDecoder {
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
    text: String,
    reasoning_content: Option<String>,
    calls: BTreeMap<u64, ToolCall>,
    usage: Option<TokenUsage>,
    finished: bool,
}

impl StreamTurn {
    fn push(&mut self, data: &str) -> Result<(), ModelError> {
        let value: Value = serde_json::from_str(data)
            .map_err(|error| invalid(format!("invalid SSE JSON: {error}")))?;
        if value.get("error").is_some() {
            return Err(invalid("model service returned an in-stream error"));
        }
        if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null())
            && let Some(input) = usage["prompt_tokens"].as_u64()
        {
            self.usage = Some(TokenUsage::new(
                input,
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
        if let Some(reason) = choice["finish_reason"].as_str() {
            if !matches!(reason, "stop" | "tool_calls" | "function_call") {
                return Err(invalid(format!("model response ended with {reason}")));
            }
            self.finished = true;
        }
        let delta = choice["delta"]
            .as_object()
            .ok_or_else(|| invalid("SSE choice lacks delta object"))?;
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
            if delta
                .get(field)
                .is_some_and(|value| !value.is_null() && value != "")
            {
                return Err(invalid("unsupported opaque reasoning state"));
            }
        }
        if let Some(calls) = delta.get("tool_calls").filter(|v| !v.is_null()) {
            for call in calls
                .as_array()
                .ok_or_else(|| invalid("tool_calls is not an array"))?
            {
                if call
                    .get("type")
                    .is_some_and(|kind| kind.as_str() != Some("function"))
                {
                    return Err(invalid("unsupported streamed tool call type"));
                }
                let index = call["index"]
                    .as_u64()
                    .ok_or_else(|| invalid("tool call lacks stream index"))?;
                let target = self.calls.entry(index).or_insert_with(|| ToolCall {
                    call_id: String::new(),
                    fn_name: String::new(),
                    fn_arguments: Value::String(String::new()),
                    thought_signatures: None,
                });
                if let Some(id) = call.get("id") {
                    let id = id
                        .as_str()
                        .ok_or_else(|| invalid("tool call id is not text"))?;
                    if !target.call_id.is_empty() && target.call_id != id {
                        return Err(invalid("tool call stream index changed identity"));
                    }
                    target.call_id = id.to_owned();
                }
                if let Some(function) = call.get("function") {
                    if !function.is_object() {
                        return Err(invalid("tool function delta is not an object"));
                    }
                    if let Some(name) = function.get("name") {
                        let name = name
                            .as_str()
                            .ok_or_else(|| invalid("tool name is not text"))?;
                        if !target.fn_name.is_empty() && target.fn_name != name {
                            return Err(invalid("tool stream index changed function"));
                        }
                        target.fn_name = name.to_owned();
                    }
                    if let Some(arguments) = function.get("arguments") {
                        let arguments = arguments
                            .as_str()
                            .ok_or_else(|| invalid("tool arguments delta is not text"))?;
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

#[cfg(test)]
mod tests {
    use super::SseDecoder;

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
