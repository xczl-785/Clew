use serde_json::Value;
use std::collections::HashSet;

use super::super::{
    ContentPublisher, ModelContentObserver, ModelContentUpdate, ModelError, ModelErrorKind,
    ModelErrorReason, ModelFailureFacts, TokenUsage,
    chat_wire::{SseDecoder, transport_error},
};
use crate::history::AnthropicBlock;

const MAX_STREAM_BYTES: usize = 16 * 1024 * 1024;

pub(super) async fn read_stream(
    mut response: reqwest::Response,
    observer: &mut dyn ModelContentObserver,
) -> Result<(Vec<AnthropicBlock>, Option<TokenUsage>, Option<u64>), ModelError> {
    if !response.status().is_success() {
        return Err(read_http_failure(&mut response).await);
    }
    let mut publisher = ContentPublisher::new(observer);
    let result = receive(&mut response, &mut publisher).await;
    if result.is_err() {
        publisher.publish(ModelContentUpdate::Withdrawn);
    }
    result
}

async fn receive(
    response: &mut reqwest::Response,
    publisher: &mut ContentPublisher<'_>,
) -> Result<(Vec<AnthropicBlock>, Option<TokenUsage>, Option<u64>), ModelError> {
    let mut decoder = SseDecoder::default();
    let mut turn = Turn::default();
    let mut received = 0usize;
    let result = async {
        while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
            received = received.saturating_add(chunk.len());
            if received > MAX_STREAM_BYTES {
                return Err(invalid("Anthropic stream exceeds the response limit"));
            }
            turn.push_chunk(&mut decoder, &chunk, publisher)?;
            if turn.phase == Phase::Done {
                return Ok(());
            }
        }
        Err(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "Anthropic stream ended before message_stop",
        ))
    }
    .await;
    result.map_err(|error| error.with_usage(turn.usage.finish()))?;
    Ok((turn.blocks, turn.usage.finish(), turn.usage.context_input()))
}

#[derive(Default, PartialEq, Eq)]
enum Phase {
    #[default]
    Start,
    Blocks,
    Delta,
    Done,
}

#[derive(Default)]
struct Usage {
    input: Option<u64>,
    output: Option<u64>,
    cache_read: Option<u64>,
    cache_write: Option<u64>,
}

impl Usage {
    // message_delta reports cumulative counters; replace only reported fields.
    fn update(&mut self, usage: &Value) -> Result<(), ModelError> {
        if usage.is_null() {
            return Ok(());
        }
        let object = usage
            .as_object()
            .ok_or_else(|| invalid("Invalid Anthropic usage"))?;
        for (field, target) in [
            ("input_tokens", &mut self.input),
            ("output_tokens", &mut self.output),
            ("cache_read_input_tokens", &mut self.cache_read),
            ("cache_creation_input_tokens", &mut self.cache_write),
        ] {
            if let Some(value) = object.get(field).filter(|value| !value.is_null()) {
                *target = Some(
                    value
                        .as_u64()
                        .ok_or_else(|| invalid("Invalid Anthropic token counter"))?,
                );
            }
        }
        Ok(())
    }

    fn context_input(&self) -> Option<u64> {
        self.input?
            .checked_add(self.cache_read.unwrap_or_default())?
            .checked_add(self.cache_write.unwrap_or_default())
    }

    fn finish(&self) -> Option<TokenUsage> {
        let input = self.context_input()?;
        Some(TokenUsage::with_cached_and_write(
            input,
            self.cache_read,
            self.cache_write,
            self.output?,
        ))
    }
}

struct OpenBlock {
    block: Option<AnthropicBlock>,
    tool_json: String,
}

impl OpenBlock {
    fn parse(value: &Value) -> Result<Self, ModelError> {
        let block = match value["type"].as_str() {
            Some("text") => {
                if !value["citations"].is_null() {
                    tracing::debug!("ignored Anthropic citation metadata");
                }
                AnthropicBlock::Text {
                    text: string(&value["text"])?.to_owned(),
                }
            }
            Some("thinking") => AnthropicBlock::Thinking {
                thinking: string(&value["thinking"])?.to_owned(),
                signature: value["signature"].as_str().unwrap_or_default().to_owned(),
            },
            Some("redacted_thinking") => AnthropicBlock::RedactedThinking {
                data: nonempty(&value["data"])?.to_owned(),
            },
            Some("tool_use") => {
                let (id, name) = (value["id"].as_str(), value["name"].as_str());
                let (Some(id), Some(name)) = (id, name) else {
                    return Err(tool_identity());
                };
                let valid =
                    |value: &str| !value.trim().is_empty() && !value.chars().any(char::is_control);
                if !valid(id) || !valid(name) {
                    return Err(tool_identity());
                }
                AnthropicBlock::ToolUse {
                    id: id.to_owned(),
                    name: name.to_owned(),
                    input: value["input"]
                        .as_object()
                        .cloned()
                        .ok_or_else(tool_arguments)?,
                }
            }
            Some("refusal") => {
                // Refusal is an explicit non-executable signal. Keep reading
                // the terminal envelope so its cumulative usage is not lost.
                return Ok(Self {
                    block: None,
                    tool_json: String::new(),
                });
            }
            Some(_) => {
                tracing::debug!("ignored unsupported Anthropic server content block");
                return Ok(Self {
                    block: None,
                    tool_json: String::new(),
                });
            }
            None => return Err(invalid("Missing Anthropic content block type")),
        };
        Ok(Self {
            block: Some(block),
            tool_json: String::new(),
        })
    }

    fn delta(&mut self, delta: &Value) -> Result<bool, ModelError> {
        let Some(block) = &mut self.block else {
            tracing::debug!("ignored unsupported Anthropic server content delta");
            return Ok(false);
        };
        if delta["type"] == "citations_delta" {
            tracing::debug!("ignored Anthropic citation delta");
            return Ok(false);
        }
        match (block, delta["type"].as_str()) {
            (AnthropicBlock::Text { text }, Some("text_delta")) => {
                text.push_str(string(&delta["text"])?);
                Ok(true)
            }
            (
                AnthropicBlock::Thinking {
                    thinking,
                    signature,
                },
                Some("thinking_delta"),
            ) if signature.is_empty() => {
                thinking.push_str(string(&delta["thinking"])?);
                Ok(false)
            }
            (AnthropicBlock::Thinking { signature, .. }, Some("signature_delta"))
                if signature.is_empty() =>
            {
                *signature = nonempty(&delta["signature"])?.to_owned();
                Ok(false)
            }
            (AnthropicBlock::ToolUse { input, .. }, Some("input_json_delta"))
                if input.is_empty() =>
            {
                self.tool_json
                    .push_str(delta["partial_json"].as_str().ok_or_else(tool_arguments)?);
                Ok(false)
            }
            _ => Err(invalid("Unexpected Anthropic content delta")),
        }
    }

    fn close(mut self) -> Result<Option<AnthropicBlock>, ModelError> {
        let Some(block) = &mut self.block else {
            return Ok(None);
        };
        match block {
            AnthropicBlock::Thinking { signature, .. } if signature.is_empty() => {
                return Err(invalid("Anthropic thinking block is missing its signature"));
            }
            AnthropicBlock::ToolUse { input, .. } if !self.tool_json.is_empty() => {
                let Value::Object(arguments) =
                    crate::model::parse_wire_json(&self.tool_json).map_err(|_| tool_arguments())?
                else {
                    return Err(tool_arguments());
                };
                *input = arguments;
            }
            _ => {}
        }
        Ok(self.block)
    }
}

#[derive(Default)]
struct Turn {
    phase: Phase,
    open: Option<OpenBlock>,
    next_index: u64,
    block_error: Option<ModelError>,
    refused: bool,
    blocks: Vec<AnthropicBlock>,
    calls: HashSet<String>,
    text: String,
    stop_reason: Option<StopReason>,
    usage: Usage,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StopReason {
    EndTurn,
    StopSequence,
    Tools,
    Refusal,
    MaxTokens,
    ContextWindow,
    Paused,
    Unsupported,
}

impl Turn {
    fn push_chunk(
        &mut self,
        decoder: &mut SseDecoder,
        chunk: &[u8],
        publisher: &mut ContentPublisher<'_>,
    ) -> Result<(), ModelError> {
        let mut events = Vec::new();
        let decoded = decoder.push_into(chunk, &mut events);
        // Consume only complete events already decoded before a bad byte, so
        // reported usage is preserved. A detected decode error must still win
        // over a successful message_stop earlier in the same transport chunk.
        let applied = events.into_iter().try_for_each(|event| {
            if let Some(update) = self.push(&event)? {
                publisher.publish(update);
            }
            Ok(())
        });
        decoded
            .and(applied)
            .map_err(|error| error.with_usage(self.usage.finish()))
    }

    fn push(&mut self, data: &str) -> Result<Option<ModelContentUpdate>, ModelError> {
        self.push_event(data)
            .map_err(|error| error.with_usage(self.usage.finish()))
    }

    fn push_event(&mut self, data: &str) -> Result<Option<ModelContentUpdate>, ModelError> {
        let event: Value = crate::model::parse_wire_json(data)
            .map_err(|_| invalid("Invalid Anthropic SSE JSON"))?;
        let kind = string(&event["type"])?;
        let mut update = None;
        match kind {
            "ping" => {}
            "error" => {
                let failure = &event["error"];
                if spend_cap(failure) {
                    return Err(usage_cap());
                }
                return Err(service_failure(failure["type"].as_str()));
            }
            "message_start"
                if self.phase == Phase::Start
                    && event["message"]["type"] == "message"
                    && event["message"]["role"] == "assistant"
                    && event["message"]["content"]
                        .as_array()
                        .is_some_and(Vec::is_empty)
                    && event["message"]["stop_reason"].is_null() =>
            {
                nonempty(&event["message"]["id"])?;
                self.usage.update(&event["message"]["usage"])?;
                self.phase = Phase::Blocks;
            }
            "content_block_start"
                if self.phase == Phase::Blocks
                    && self.open.is_none()
                    && event["index"].as_u64() == Some(self.next_index) =>
            {
                let open = OpenBlock::parse(&event["content_block"])?;
                if event["content_block"]["type"] == "refusal" {
                    self.refused = true;
                    update = Some(ModelContentUpdate::Withdrawn);
                }
                match open.block.as_ref() {
                    Some(AnthropicBlock::ToolUse { id, .. }) => {
                        if !self.calls.insert(id.clone()) {
                            return Err(ModelError::with_reason(
                                ModelErrorKind::InvalidResponse,
                                ModelErrorReason::DuplicateToolCallId,
                                "Duplicate Anthropic tool use ID",
                            ));
                        }
                        update = Some(ModelContentUpdate::Withdrawn);
                    }
                    Some(AnthropicBlock::Text { text })
                        if !self.refused && self.calls.is_empty() && !text.is_empty() =>
                    {
                        self.text.push_str(text);
                        update = Some(ModelContentUpdate::Snapshot(self.text.clone()));
                    }
                    _ => {}
                }
                self.open = Some(open);
            }
            "content_block_delta"
                if self.phase == Phase::Blocks
                    && event["index"].as_u64() == Some(self.next_index) =>
            {
                let open = self.open.as_mut().ok_or_else(order)?;
                if open.delta(&event["delta"])? && !self.refused && self.calls.is_empty() {
                    self.text.push_str(string(&event["delta"]["text"])?);
                    update = Some(ModelContentUpdate::Snapshot(self.text.clone()));
                }
            }
            "content_block_stop"
                if self.phase == Phase::Blocks
                    && event["index"].as_u64() == Some(self.next_index) =>
            {
                match self.open.take().ok_or_else(order)?.close() {
                    Ok(Some(block)) => self.blocks.push(block),
                    Ok(None) => {}
                    Err(error) => {
                        self.block_error.get_or_insert(error);
                    }
                }
                self.next_index += 1;
            }
            "message_delta" if matches!(self.phase, Phase::Blocks | Phase::Delta) => {
                let delta = event["delta"].as_object().ok_or_else(order)?;
                if let Some(reason) = delta.get("stop_reason").filter(|value| !value.is_null()) {
                    let reason = match string(reason)? {
                        "end_turn" => StopReason::EndTurn,
                        "stop_sequence" => StopReason::StopSequence,
                        "tool_use" => StopReason::Tools,
                        "refusal" => StopReason::Refusal,
                        "max_tokens" => StopReason::MaxTokens,
                        "model_context_window_exceeded" => StopReason::ContextWindow,
                        "pause_turn" => StopReason::Paused,
                        _ => StopReason::Unsupported,
                    };
                    if self.stop_reason.is_some_and(|previous| previous != reason) {
                        return Err(order());
                    }
                    self.stop_reason = Some(reason);
                }
                self.usage.update(&event["usage"])?;
                self.phase = Phase::Delta;
            }
            "message_stop" if self.phase == Phase::Delta => {
                self.validate_terminal()?;
                self.phase = Phase::Done;
            }
            "message_start"
            | "message_delta"
            | "message_stop"
            | "content_block_start"
            | "content_block_delta"
            | "content_block_stop" => return Err(order()),
            // The protocol reserves new event types. Unknown event types cannot
            // open, modify, or complete a block or authorize a tool.
            _ => {
                tracing::debug!("ignored unknown Anthropic SSE event");
            }
        }
        Ok(update)
    }

    fn validate_terminal(&self) -> Result<(), ModelError> {
        if self.refused
            && self
                .stop_reason
                .is_some_and(|reason| reason != StopReason::Unsupported)
        {
            return Err(ModelError::refusal());
        }
        // Non-natural terminals discard partial blocks without letting malformed
        // truncated arguments mask the provider's explicit termination and usage.
        match self.stop_reason {
            Some(StopReason::Refusal) => return Err(ModelError::refusal()),
            Some(StopReason::MaxTokens) => return Err(ModelError::output_limit()),
            Some(StopReason::ContextWindow) => return Err(ModelError::input_overflow()),
            Some(StopReason::Paused) => {
                return Err(ModelError::with_reason(
                    ModelErrorKind::RequestRejected,
                    ModelErrorReason::ProviderPaused,
                    "Anthropic paused its server-side turn",
                ));
            }
            _ => {}
        }
        if self.open.is_some() {
            return Err(order());
        }
        if let Some(error) = &self.block_error {
            return Err(error.clone());
        }
        match self.stop_reason {
            Some(StopReason::EndTurn | StopReason::StopSequence) if !self.calls.is_empty() => {
                Err(invalid("Anthropic text termination included tool calls"))
            }
            Some(StopReason::EndTurn | StopReason::StopSequence) if self.text.trim().is_empty() => {
                Err(ModelError::with_reason(
                    ModelErrorKind::InvalidResponse,
                    ModelErrorReason::EmptyResponse,
                    "Anthropic stream ended without assistant text",
                ))
            }
            Some(StopReason::EndTurn | StopReason::StopSequence) => Ok(()),
            Some(StopReason::Tools) if !self.calls.is_empty() => Ok(()),
            Some(StopReason::Tools) if self.text.trim().is_empty() => Err(ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::EmptyResponse,
                "Anthropic tool termination included no text or calls",
            )),
            Some(StopReason::Tools) => Err(invalid("Anthropic tool termination included no calls")),
            Some(
                StopReason::Refusal
                | StopReason::MaxTokens
                | StopReason::ContextWindow
                | StopReason::Paused,
            ) => unreachable!("handled above"),
            Some(StopReason::Unsupported) => {
                Err(invalid("Unsupported Anthropic termination reason"))
            }
            None => Err(order()),
        }
    }
}

fn string(value: &Value) -> Result<&str, ModelError> {
    value
        .as_str()
        .ok_or_else(|| invalid("Invalid Anthropic SSE field"))
}

fn nonempty(value: &Value) -> Result<&str, ModelError> {
    string(value).and_then(|text| {
        if text.is_empty() {
            Err(invalid("Missing Anthropic SSE field"))
        } else {
            Ok(text)
        }
    })
}

fn order() -> ModelError {
    invalid("Invalid Anthropic SSE event order")
}

fn invalid(diagnostic: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        diagnostic,
    )
}

fn tool_identity() -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::IncompleteToolIdentity,
        "Incomplete Anthropic tool identity",
    )
}

fn tool_arguments() -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::MalformedToolArguments,
        "Invalid Anthropic tool input object",
    )
}

fn spend_cap(error: &Value) -> bool {
    error["type"] == "rate_limit_error"
        && error["details"]["error_code"] == "enforced_spend_limit_reached"
}

fn usage_cap() -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::RequestRejected,
        ModelErrorReason::ProviderQuotaExhausted,
        "Anthropic usage cap reached",
    )
}

async fn read_http_failure(response: &mut reqwest::Response) -> ModelError {
    let status = response.status().as_u16();
    if matches!(status, 400 | 413 | 429)
        && let Some(body) = crate::model::http_failure::error_body(response).await
    {
        let error = &body["error"];
        if status == 429 && spend_cap(error) {
            return usage_cap().with_facts(ModelFailureFacts::HttpStatus(status));
        }
        if status != 429 && is_input_limit(status, error) {
            return ModelError::input_overflow()
                .with_retry_headers(response.headers())
                .with_facts(ModelFailureFacts::HttpStatus(status));
        }
    }
    http_failure(status).with_retry_headers(response.headers())
}

fn is_input_limit(status: u16, error: &Value) -> bool {
    use crate::model::http_failure::{overflow_code, token_number};
    if error["type"] != "invalid_request_error" {
        return false;
    }
    if overflow_code(error.get("code").unwrap_or(&error["details"]["error_code"])) {
        return true;
    }
    if status != 400 {
        return false;
    }
    let message = error["message"]
        .as_str()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let message = message.strip_suffix('.').unwrap_or(&message);
    message == "prompt is too long"
        || message
            .strip_prefix("prompt is too long: ")
            .and_then(|s| s.strip_suffix(" maximum"))
            .and_then(|s| s.split_once(" tokens > "))
            .is_some_and(|(n, max)| token_number(n) && token_number(max))
}

fn http_failure(status: u16) -> ModelError {
    use ModelErrorKind::*;
    let error = match status {
        401 | 403 => ModelError::new(
            Authentication,
            "Anthropic rejected the provided credentials or permissions",
        ),
        429 => ModelError::new(RateLimited, "Anthropic rate limit exceeded"),
        408 => ModelError::transient(DeadlineExceeded, "Anthropic request timed out"),
        529 => ModelError::transient(Unavailable, "Anthropic service is overloaded"),
        500..=599 => ModelError::transient(Unavailable, "Anthropic service is unavailable"),
        _ => ModelError::new(RequestRejected, "Anthropic rejected the request"),
    };
    error.with_facts(ModelFailureFacts::HttpStatus(status))
}

fn service_failure(kind: Option<&str>) -> ModelError {
    use ModelErrorKind::*;
    match kind {
        // Same retry classes as the corresponding HTTP errors, but an SSE
        // failure after HTTP 200 must not invent a non-200 transport status.
        Some("rate_limit_error") => ModelError::with_reason(
            RateLimited,
            ModelErrorReason::ResponsesStreamRateLimit,
            "Anthropic stream rate limit exceeded",
        ),
        Some("overloaded_error") => {
            ModelError::transient(Unavailable, "Anthropic service is overloaded")
        }
        Some("authentication_error") => ModelError::new(
            Authentication,
            "Anthropic rejected the provided credentials",
        ),
        Some("permission_error") => ModelError::new(
            Authentication,
            "Anthropic rejected the provided permissions",
        ),
        Some("api_error") => ModelError::transient(Unavailable, "Anthropic service is unavailable"),
        Some("timeout_error") => {
            ModelError::transient(DeadlineExceeded, "Anthropic request timed out")
        }
        Some("invalid_request_error" | "not_found_error" | "request_too_large") => {
            ModelError::new(RequestRejected, "Anthropic rejected the streamed request")
        }
        Some(_) => ModelError::with_reason(
            Unavailable,
            ModelErrorReason::ResponsesServiceFailure,
            "Anthropic reported an unrecognized service error",
        ),
        None => invalid("Invalid Anthropic SSE error frame"),
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;
