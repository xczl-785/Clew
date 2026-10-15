//! Stateless Responses protocol. Complete terminal output is authoritative;
//! streamed prefixes are checked rather than substituting an incomplete SDK view.
use genai::chat::{ChatRole, ContentPart, ToolCall};
use serde_json::{Value, json};

use super::chat::{ProviderTurn, map_provider_turn, to_genai_request};
use super::chat_wire::{SseDecoder, transport_error};
use super::{
    ModelAuth, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest, ModelSample, TokenUsage,
};

pub(super) fn request_body(
    request: &ModelRequest,
    model: &str,
    max_output: u32,
    extra: &Value,
) -> Result<Value, ModelError> {
    if request.history().iter().any(|entry| {
        entry
            .assistant_state()
            .is_some_and(|state| state.reasoning.is_some())
    }) {
        return Err(invalid("Responses cannot replay saved Chat reasoning"));
    }
    let request = to_genai_request(request)?;
    let mut input = Vec::new();
    for message in request.messages {
        let role = match message.role {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
            ChatRole::Tool => "tool",
        };
        for part in message.content {
            input.push(match part {
                ContentPart::Text(text) => json!({"role":role,"content":text}),
                ContentPart::ToolCall(call) => json!({"type":"function_call","call_id":call.call_id,"name":call.fn_name,"arguments":call.fn_arguments.to_string()}),
                ContentPart::ToolResponse(output) => json!({"type":"function_call_output","call_id":output.call_id,"output":output.content}),
                _ => return Err(invalid("unsupported Responses history content")),
            });
        }
    }
    let mut body = json!({"model":model,"instructions":request.system.unwrap_or_default(),"input":input,"stream":true,"store":false,"max_output_tokens":max_output,"reasoning":{"effort":"none"}});
    if let Some(tools) = request.tools.filter(|tools| !tools.is_empty()) {
        body["tools"] = json!(tools.into_iter().map(|tool|json!({"type":"function","name":tool.name.as_str(),"description":tool.description,"parameters":tool.schema})).collect::<Vec<_>>());
    }
    let mut extra = extra.as_object().expect("validated extra").clone();
    if extra
        .remove("reasoning_effort")
        .is_some_and(|effort| effort.as_str() != Some("none"))
        || extra
            .remove("thinking")
            .is_some_and(|thinking| thinking["type"].as_str() != Some("disabled"))
    {
        return Err(invalid("Responses currently requires thinking disabled"));
    }
    if let Some(reasoning) = extra.remove("reasoning")
        && (reasoning["effort"].as_str() != Some("none")
            || reasoning.as_object().is_none_or(|object| object.len() != 1))
    {
        return Err(invalid(
            "Responses currently supports only reasoning.effort=none",
        ));
    }
    body.as_object_mut().expect("object").extend(extra);
    Ok(body)
}

/// SDK Responses output is validated from the complete wire body, not the
/// SDK's normalized view, which omits unsupported reasoning/output items.
pub(super) fn complete_response(response: &Value) -> Result<ModelSample, ModelError> {
    responses_protocol::validate_complete_response(
        responses_protocol::Mode::ResponsesOff,
        response,
    )
    .map_err(protocol_error)?;
    project_response(response)
}

pub(super) async fn sample(
    client: &reqwest::Client,
    endpoint: &str,
    auth: &ModelAuth,
    body: Value,
    observer: &mut dyn super::ModelContentObserver,
) -> Result<ModelSample, ModelError> {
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
        .with_facts(super::ModelFailureFacts::HttpStatus(status.as_u16())));
    }
    let mut decoder = SseDecoder::default();
    let mut turn = responses_protocol::Session::new(responses_protocol::Mode::ResponsesOff);
    let mut publisher = super::ContentPublisher::new(observer);
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        for data in decoder.push(&chunk)? {
            let response = turn.push(&data).map_err(protocol_error)?;
            publisher.responses(turn.content_preview());
            if let Some(response) = response {
                return project_response(&response);
            }
        }
    }
    turn.finish().map_err(protocol_error)?;
    Err(invalid("Responses stream returned no accepted reply"))
}

fn invalid(diagnostic: impl Into<String>) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        diagnostic,
    )
}

fn protocol_error(error: responses_protocol::Error) -> ModelError {
    match error {
        responses_protocol::Error::MissingTerminal => ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::MissingTerminalEvent,
            "Responses stream ended without response.completed",
        ),
        responses_protocol::Error::Invalid(message) => invalid(message),
    }
}

// Application-only projection: preserve Off text/tool semantics, including
// argument normalization. Native History admission is a separate owner.
fn project_response(response: &Value) -> Result<ModelSample, ModelError> {
    let output = response["output"]
        .as_array()
        .ok_or_else(|| invalid("completed response lacks output array"))?;
    let mut text = String::new();
    let mut calls = Vec::new();
    for item in output {
        match item["type"].as_str() {
            Some("function_call") => calls.push(ToolCall {
                call_id: item["call_id"].as_str().unwrap_or_default().to_owned(),
                fn_name: item["name"].as_str().unwrap_or_default().to_owned(),
                fn_arguments: Value::String(
                    item["arguments"]
                        .as_str()
                        .ok_or_else(|| invalid("complete tool arguments are not text"))?
                        .to_owned(),
                ),
                thought_signatures: None,
            }),
            Some("message") => {
                if item["role"].as_str() != Some("assistant") {
                    return Err(invalid("output message role is not assistant"));
                }
                for content in item["content"]
                    .as_array()
                    .ok_or_else(|| invalid("output message content is not array"))?
                {
                    if content["type"].as_str() != Some("output_text") {
                        return Err(invalid("unsupported Responses output content"));
                    }
                    text.push_str(
                        content["text"]
                            .as_str()
                            .ok_or_else(|| invalid("output message text is not text"))?,
                    );
                }
            }
            _ => return Err(invalid("unsupported Responses output item")),
        }
    }
    let usage = response.get("usage").and_then(|usage| {
        Some(TokenUsage::new(
            usage["input_tokens"].as_u64()?,
            usage["output_tokens"].as_u64().unwrap_or(0),
        ))
    });
    let assistant_text = (!calls.is_empty() && !text.is_empty()).then(|| text.clone());
    map_provider_turn(ProviderTurn {
        assistant_state: crate::AssistantState {
            reasoning: None,
            text: assistant_text,
            responses: None,
        },
        text,
        tool_calls: calls,
    })
    .map(|response| ModelSample::new(response, usage))
}
