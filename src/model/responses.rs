//! Stateless Responses protocol. Complete terminal output is authoritative;
//! streamed prefixes are checked rather than substituting an incomplete SDK view.
use genai::chat::ToolCall;
use serde_json::{Value, json};

use super::chat::{ProviderTurn, map_provider_turn};
use super::chat_wire::{SseDecoder, transport_error};
use super::responses_diagnostics as diagnostics;
use super::{
    ModelAuth, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelSample, TokenUsage,
};

#[cfg(test)]
pub(super) fn request_body(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
) -> Result<Value, ModelError> {
    let input = super::history_projection::responses_request_input(request, None)?;
    request_body_from_input(request, model, max_output, extra, input)
}

fn request_body_from_input(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
    input: Vec<Value>,
) -> Result<Value, ModelError> {
    let mut body = json!({"model":model,"instructions":request.instructions(),"input":input,"stream":true,"store":false,"max_output_tokens":max_output,"reasoning":{"effort":"none"}});
    let tools: Vec<_> = request.top_level_tools().collect();
    if !tools.is_empty() {
        body["tools"] = json!(tools.into_iter().map(|tool|json!({"type":"function","name":tool.name(),"description":tool.description(),"parameters":tool.parameters()})).collect::<Vec<_>>());
    }
    let mut extra = extra.as_object().expect("validated extra").clone();
    if extra
        .remove("reasoning_effort")
        .is_some_and(|effort| effort.as_str() != Some("none"))
        || extra
            .remove("thinking")
            .is_some_and(|thinking| thinking["type"].as_str() != Some("disabled"))
    {
        return Err(unsupported_reasoning(
            "Responses currently requires thinking disabled",
        ));
    }
    if let Some(reasoning) = extra.remove("reasoning")
        && (reasoning["effort"].as_str() != Some("none")
            || reasoning.as_object().is_none_or(|object| object.len() != 1))
    {
        return Err(unsupported_reasoning(
            "Responses currently supports only reasoning.effort=none",
        ));
    }
    body.as_object_mut().expect("object").extend(extra);
    if let Some(thread_id) = request.cache_root_thread_id() {
        body["prompt_cache_key"] = json!(thread_id);
    }
    super::history_projection::check_wire_size(request, &body)?;
    Ok(body)
}

pub(super) fn configured_request_body(
    request: &ModelRequest,
    config: &super::ConfiguredModelConfig,
    model: &str,
) -> Result<Value, ModelError> {
    let capabilities = config.custom_capabilities();
    configured_request_body_for_service(
        request,
        config,
        model,
        None,
        capabilities.tool_images,
        capabilities.user_images,
    )
}

pub(super) fn fixed_request_body(
    request: &ModelRequest,
    config: &super::ConfiguredModelConfig,
    model: &str,
    provider: super::SdkProvider,
    include_mcp_images: bool,
    include_user_images: bool,
) -> Result<Value, ModelError> {
    configured_request_body_for_service(
        request,
        config,
        model,
        Some(provider),
        include_mcp_images,
        include_user_images,
    )
}

fn configured_request_body_for_service(
    request: &ModelRequest,
    config: &super::ConfiguredModelConfig,
    model: &str,
    provider: Option<super::SdkProvider>,
    include_mcp_images: bool,
    include_user_images: bool,
) -> Result<Value, ModelError> {
    let deepseek = provider == Some(super::SdkProvider::DeepSeek);
    let mimo = matches!(
        provider,
        Some(super::SdkProvider::MimoApi | super::SdkProvider::MimoTokenPlan)
    );
    let go = provider == Some(super::SdkProvider::OpenCodeGo);
    let kimi = provider == Some(super::SdkProvider::Kimi);
    let scope =
        config.reasoning.policy.may_reason().then(|| {
            provider.map_or_else(|| config.responses_scope(), |p| p.responses_scope(config))
        });
    let mut input = super::history_projection::responses_request_input_with_images(
        request,
        scope.as_ref(),
        include_mcp_images,
        include_user_images,
    )?;
    if provider == Some(super::SdkProvider::OpenAI) {
        map_openai_progress(&mut input);
    }
    let mut body = request_body_from_input(
        request,
        model,
        config.max_output_tokens,
        &config.extra_body,
        input,
    )?;
    if scope.is_none() {
        if deepseek {
            deepseek_request_fields(&mut body);
        }
        if mimo || go {
            body.as_object_mut().unwrap().remove("prompt_cache_key");
        }
        return Ok(body);
    }
    body.as_object_mut()
        .expect("request object")
        .remove("reasoning");
    if let Some(effort) = config.reasoning.policy.effort() {
        body["reasoning"] = json!({"effort":effort});
    }
    if mimo
        && matches!(
            config.reasoning.policy,
            super::ReasoningPolicy::Enabled { .. }
        )
    {
        // The API accepts non-none values as the same enabled switch, not tiers.
        body["reasoning"] = json!({"effort":"high"});
    }
    if deepseek {
        deepseek_request_fields(&mut body);
    } else if mimo || kimi {
        body.as_object_mut().unwrap().remove("prompt_cache_key");
    } else {
        body["include"] = json!(["reasoning.encrypted_content"]);
    }
    if go {
        body.as_object_mut().unwrap().remove("prompt_cache_key");
    }
    if kimi {
        body.as_object_mut().unwrap().remove("store");
        for item in body["input"].as_array_mut().expect("request input") {
            if item["type"] == "reasoning"
                && item.get("encrypted_content").is_some_and(Value::is_null)
            {
                item.as_object_mut().unwrap().remove("encrypted_content");
            }
        }
    }
    super::history_projection::check_wire_size(request, &body)?;
    Ok(body)
}

pub(super) fn map_openai_progress(input: &mut [Value]) {
    for item in input {
        if item["role"] == "assistant" && item["phase"] == "partial_answer" {
            item["phase"] = json!("commentary");
        }
    }
}

fn deepseek_request_fields(body: &mut Value) {
    let object = body.as_object_mut().expect("request object");
    object.remove("prompt_cache_key");
    object.remove("store");
    // Host updates and accepted summaries stay at their original history position.
    // DeepSeek treats developer as user; system retains their host instruction role.
    for item in object
        .get_mut("input")
        .expect("input")
        .as_array_mut()
        .expect("request input")
    {
        if item["role"] == "developer" {
            item["role"] = json!("system");
        }
    }
}

pub(super) async fn sample(
    client: &crate::HttpClient,
    endpoint: &str,
    auth: &ModelAuth,
    body: Value,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    diagnostics::request(&body);
    let mut request = client
        .post(endpoint)
        .json(&body)
        .header("Accept", "text/event-stream");
    if let ModelAuth::Bearer(token) = auth {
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
        if status.is_redirection() && super::sdk_stream::has_images(&body) {
            return Err(ModelError::new(
                ModelErrorKind::RequestRejected,
                "model service redirected a request containing images",
            )
            .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
        }
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS
            && let Some(error) = http_429_permanent_failure(&mut response).await
        {
            return Err(error);
        }
        let kind = match status.as_u16() {
            401 | 403 => ModelErrorKind::Authentication,
            429 => ModelErrorKind::RateLimited,
            400..=499 => ModelErrorKind::RequestRejected,
            _ => ModelErrorKind::Unavailable,
        };
        let diagnostic = format!("model service returned HTTP {status}");
        return Err(if status.is_server_error() {
            ModelError::transient(kind, diagnostic)
        } else {
            ModelError::new(kind, diagnostic)
        }
        .with_retry_headers(response.headers())
        .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
    }
    read_stream(response, observer).await
}

pub(super) async fn read_stream(
    response: reqwest::Response,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
    read_stream_with_scope(response, observer, None).await
}

pub(super) async fn read_stream_with_scope(
    mut response: reqwest::Response,
    observer: &mut dyn super::ModelContentObserver,
    scope: Option<crate::ResponsesReplayScope>,
) -> Result<ModelSample, ModelError> {
    let mut decoder = SseDecoder::default();
    let mut turn = responses_protocol::Session::new(if scope.is_some() {
        responses_protocol::Mode::Native
    } else {
        responses_protocol::Mode::ResponsesOff
    });
    let mut publisher = super::ContentPublisher::new(observer);
    let mut sequence = 0;
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        let mut events = Vec::new();
        if let Err(error) = decoder.push_into(&chunk, &mut events) {
            // A bad later byte cannot authorize an earlier terminal, but an
            // already decoded terminal receipt still supplies reported usage.
            for data in events {
                sequence += 1;
                if !matches!(turn.push(&data), Ok(None)) {
                    break;
                }
            }
            diagnostics::failure("sse_decode", &error.diagnostic, None, sequence);
            return Err(error.with_usage(turn.terminal_usage().and_then(usage_value)));
        }
        for data in events {
            sequence += 1;
            let response = turn
                .push(&data)
                .map_err(|error| {
                    protocol_error(error).with_usage(turn.terminal_usage().and_then(usage_value))
                })
                .inspect_err(|error| {
                    diagnostics::sample_failure("stream_event", error, Some(&data), sequence)
                })?;
            publisher.responses(turn.content_preview());
            publisher.process(turn.process_preview());
            if let Some(response) = response {
                let usage = response_usage(&response);
                let sample = if let Some(scope) = &scope {
                    ModelSample::new(
                        super::responses_state::admit_completed_response(
                            scope.clone(),
                            response.clone(),
                        )
                        .map_err(|error| error.with_usage(usage))
                        .inspect_err(|error| {
                            diagnostics::sample_failure(
                                "final_admission",
                                error,
                                Some(&data),
                                sequence,
                            )
                        })?,
                        usage,
                    )
                } else {
                    project_response(&response)
                        .map_err(|error| error.with_usage(usage))
                        .inspect_err(|error| {
                            diagnostics::sample_failure(
                                "final_admission",
                                error,
                                Some(&data),
                                sequence,
                            )
                        })?
                };
                publisher.process_completed(
                    response["output"].as_array().expect("validated output"),
                    scope.is_some(),
                );
                return Ok(sample.with_context_input(response["usage"]["input_tokens"].as_u64()));
            }
        }
    }
    turn.finish().map_err(protocol_error).inspect_err(|error| {
        diagnostics::failure("stream_finish", &error.diagnostic, None, sequence)
    })?;
    Err(ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::EmptyResponse,
        "Responses stream returned no accepted reply",
    ))
}

fn unsupported_reasoning(diagnostic: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::UnsupportedReasoningEffort,
        diagnostic,
    )
}

fn invalid(diagnostic: impl Into<String>) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        diagnostic,
    )
}

pub(super) fn protocol_error(error: responses_protocol::Error) -> ModelError {
    match error {
        responses_protocol::Error::InputOverflow => ModelError::input_overflow(),
        responses_protocol::Error::Refusal => ModelError::refusal(),
        responses_protocol::Error::OutputLimitReached => ModelError::output_limit(),
        responses_protocol::Error::ContextExhausted => ModelError::context_exhausted(),
        responses_protocol::Error::IncompleteUnknown => ModelError::new(
            ModelErrorKind::RequestRejected,
            "Responses stream ended incompletely without a recognized reason",
        ),
        responses_protocol::Error::DuplicateToolCallId => ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::DuplicateToolCallId,
            "duplicate Responses call identity",
        ),
        responses_protocol::Error::MissingTerminal => ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "Responses stream ended without response.completed",
        ),
        responses_protocol::Error::Invalid(message) => invalid(message),
        responses_protocol::Error::IncompleteToolIdentity(message) => ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::IncompleteToolIdentity,
            message,
        ),
        responses_protocol::Error::MalformedToolArguments(message) => ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MalformedToolArguments,
            message,
        ),
        responses_protocol::Error::ServiceFailure(failure) => {
            use responses_protocol::ServiceFailure;
            match failure {
                ServiceFailure::RateLimited => ModelError::with_reason(
                    ModelErrorKind::RateLimited,
                    ModelErrorReason::ResponsesStreamRateLimit,
                    "Responses service rate limited this stream",
                ),
                ServiceFailure::QuotaExhausted => quota_exhausted(),
                ServiceFailure::Authentication => ModelError::with_reason(
                    ModelErrorKind::Authentication,
                    ModelErrorReason::ResponsesServiceFailure,
                    "Responses service rejected authentication",
                ),
                ServiceFailure::Unknown => ModelError::with_reason(
                    ModelErrorKind::Unavailable,
                    ModelErrorReason::ResponsesServiceFailure,
                    "Responses service ended this stream with an unclassified failure",
                ),
            }
        }
    }
}

fn quota_exhausted() -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::RequestRejected,
        ModelErrorReason::ProviderQuotaExhausted,
        "Responses service rejected the request because quota is exhausted",
    )
}

pub(super) async fn http_429_permanent_failure(
    response: &mut reqwest::Response,
) -> Option<ModelError> {
    use responses_protocol::ServiceFailure;
    // A 429 remains a transport status. Only a bounded, structured error can
    // refine it to a permanent rejection; never retain or expose the raw body.
    let content_type = response.headers().get(reqwest::header::CONTENT_TYPE)?;
    if !content_type
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .eq_ignore_ascii_case("application/json")
        || response
            .content_length()
            .is_some_and(|length| length > 16 * 1024)
    {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 16 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    let body: Value = serde_json::from_slice(&bytes).ok()?;
    let error = match ServiceFailure::from_error_object(body.get("error")?)? {
        ServiceFailure::QuotaExhausted => quota_exhausted(),
        ServiceFailure::Authentication => ModelError::new(
            ModelErrorKind::Authentication,
            "Responses service rejected authentication",
        ),
        ServiceFailure::RateLimited | ServiceFailure::Unknown => return None,
    };
    Some(error.with_facts(super::ModelFailureFacts::HttpStatus(429)))
}

// Application-only projection: preserve Off text/tool semantics, including
// argument normalization. Native History admission is a separate owner.
fn project_response(response: &Value) -> Result<ModelSample, ModelError> {
    let output = response["output"]
        .as_array()
        .ok_or_else(|| invalid("completed response lacks output array"))?;
    let mut text = String::new();
    let mut calls = Vec::new();
    let mut messages = Vec::new();
    for item in output {
        match item["type"].as_str() {
            Some("function_call") => calls.push(ToolCall {
                call_id: item["call_id"].as_str().unwrap_or_default().to_owned(),
                fn_name: item["name"].as_str().unwrap_or_default().to_owned(),
                fn_arguments: Value::String(
                    item["arguments"]
                        .as_str()
                        .ok_or_else(|| {
                            ModelError::with_reason(
                                ModelErrorKind::InvalidResponse,
                                ModelErrorReason::MalformedToolArguments,
                                "complete tool arguments are not text",
                            )
                        })?
                        .to_owned(),
                ),
                thought_signatures: None,
            }),
            Some("message") => {
                if item["role"].as_str() != Some("assistant") {
                    return Err(invalid("output message role is not assistant"));
                }
                let mut message_text = String::new();
                for content in item["content"]
                    .as_array()
                    .ok_or_else(|| invalid("output message content is not array"))?
                {
                    if content["type"].as_str() != Some("output_text") {
                        tracing::debug!("ignored unsupported Responses output content");
                        continue;
                    }
                    message_text.push_str(
                        content["text"]
                            .as_str()
                            .ok_or_else(|| invalid("output message text is not text"))?,
                    );
                }
                let progress = matches!(
                    item["phase"].as_str(),
                    Some("commentary" | "partial_answer")
                );
                if !progress {
                    text.push_str(&message_text);
                }
                messages.push((progress, message_text));
            }
            _ => tracing::debug!("ignored unsupported Responses output item"),
        }
    }
    let usage = response_usage(response);
    let process_messages = messages
        .into_iter()
        .filter(|(commentary, _)| *commentary || !calls.is_empty())
        .map(|(_, text)| text)
        .collect::<Vec<_>>();
    let assistant_text =
        (!calls.is_empty() && !process_messages.is_empty()).then(|| process_messages.join(""));
    map_provider_turn(ProviderTurn {
        assistant_state: crate::AssistantState {
            reasoning: None,
            text: assistant_text,
            responses: None,
            gemini: None,
            anthropic: None,
            chat: None,
            process_messages,
        },
        text,
        tool_calls: calls,
    })
    .map(|response| ModelSample::new(response, usage))
}

pub(super) fn response_usage(response: &Value) -> Option<TokenUsage> {
    response.get("usage").and_then(usage_value)
}
pub(super) fn usage_value(usage: &Value) -> Option<TokenUsage> {
    let cached_input_tokens = usage
        .get("input_tokens_details")
        .and_then(|details| details.get("cached_tokens"))
        .and_then(Value::as_u64);
    let cache_write_input_tokens = usage
        .get("input_tokens_details")
        .and_then(|details| details.get("cache_write_tokens"))
        .and_then(Value::as_u64);
    Some(TokenUsage::with_cached_and_write(
        usage["input_tokens"].as_u64()?,
        cached_input_tokens,
        cache_write_input_tokens,
        usage["output_tokens"].as_u64()?,
    ))
}

#[cfg(test)]
mod request_tests {
    use super::*;
    use crate::history::HistoryEntry;

    fn request() -> ModelRequest {
        ModelRequest::new(
            "system".into(),
            vec![HistoryEntry::UserMessage("inspect".into())],
            Vec::new(),
        )
    }

    #[test]
    fn responses_body_carries_root_cache_identity_only_when_present() {
        let with_root = request_body(
            &request().with_cache_root_thread_id(Some("root-thread".into())),
            "model",
            512,
            &json!({}),
        )
        .unwrap();
        assert_eq!(with_root["prompt_cache_key"], "root-thread");

        let without_root = request_body(&request(), "model", 512, &json!({})).unwrap();
        assert!(without_root.get("prompt_cache_key").is_none());
    }
}

#[cfg(test)]
mod usage_tests {
    use super::*;
    use serde_json::json;

    fn usage_for(usage: Value) -> Option<TokenUsage> {
        let response = json!({
            "id": "reply",
            "status": "completed",
            "output": [{"id":"msg","type":"message","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]}],
            "usage": usage
        });
        project_response(&response).unwrap().into_parts().1
    }

    #[test]
    fn parses_reported_missing_zero_and_malformed_cache_details() {
        let present = usage_for(json!({
            "input_tokens": 100,
            "output_tokens": 5,
            "input_tokens_details": {"cached_tokens": 40, "cache_write_tokens": 10}
        }))
        .unwrap();
        assert_eq!(present.input_tokens(), 100);
        assert_eq!(present.cached_input_tokens(), Some(40));
        assert_eq!(present.cache_write_input_tokens(), Some(10));
        assert_eq!(present.output_tokens(), 5);

        let missing = usage_for(json!({"input_tokens": 100, "output_tokens": 5})).unwrap();
        assert_eq!(missing.cached_input_tokens(), None);
        assert_eq!(missing.cache_write_input_tokens(), None);

        let zero = usage_for(json!({
            "input_tokens": 100,
            "output_tokens": 5,
            "input_tokens_details": {"cached_tokens": 0, "cache_write_tokens": 0}
        }))
        .unwrap();
        assert_eq!(zero.cached_input_tokens(), Some(0));
        assert_eq!(zero.cache_write_input_tokens(), Some(0));

        for malformed in [
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cached_tokens":null}}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cached_tokens":"40"}}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":null}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cache_write_tokens":null}}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cache_write_tokens":"10"}}),
        ] {
            let usage = usage_for(malformed).unwrap();
            assert_eq!(usage.cached_input_tokens(), None);
            assert_eq!(usage.cache_write_input_tokens(), None);
        }
    }
}
