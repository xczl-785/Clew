//! Stateless Responses protocol. Complete terminal output is authoritative;
//! streamed prefixes are checked rather than substituting an incomplete SDK view.
use std::collections::BTreeMap;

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
    if response["status"].as_str() != Some("completed")
        || response["id"].as_str().is_none_or(str::is_empty)
        || response.get("error").is_some_and(|error| !error.is_null())
        || response
            .get("incomplete_details")
            .is_some_and(|details| !details.is_null())
    {
        return Err(invalid(
            "SDK Responses lacks a successful complete terminal response",
        ));
    }
    ResponseTurn::default().complete(response)
}

pub(super) async fn sample(
    client: &reqwest::Client,
    endpoint: &str,
    auth: &ModelAuth,
    body: Value,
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
    let mut turn = ResponseTurn::default();
    while let Some(chunk) = response.chunk().await.map_err(transport_error)? {
        for data in decoder.push(&chunk)? {
            if let Some(sample) = turn.push(&data)? {
                return Ok(sample);
            }
        }
    }
    Err(ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::MissingTerminalEvent,
        "Responses stream ended without response.completed",
    ))
}

fn invalid(diagnostic: impl Into<String>) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        diagnostic,
    )
}

#[derive(Default)]
struct PartialItem {
    item: Option<Value>,
    done: Option<Value>,
    arguments: String,
    done_arguments: Option<String>,
    text: BTreeMap<u64, String>,
    done_text: BTreeMap<u64, String>,
    item_id: Option<String>,
    summary: BTreeMap<u64, String>,
    done_summary: BTreeMap<u64, String>,
    reasoning: BTreeMap<u64, String>,
    done_reasoning: BTreeMap<u64, String>,
}

#[derive(Default)]
pub(super) struct ResponseTurn {
    items: BTreeMap<u64, PartialItem>,
    response_id: Option<String>,
    native_scope: Option<crate::ResponsesReplayScope>,
}

impl ResponseTurn {
    pub(super) fn native(scope: crate::ResponsesReplayScope) -> Self {
        Self {
            native_scope: Some(scope),
            ..Self::default()
        }
    }
    fn check_type(&self, item: &Value) -> Result<(), ModelError> {
        if self.native_scope.is_some() {
            if !matches!(
                item["type"].as_str(),
                Some("reasoning" | "message" | "function_call")
            ) {
                return Err(invalid("unsupported SIWC output item"));
            }
            Ok(())
        } else {
            validate_item_type(item).map(|_| ())
        }
    }
    pub(super) fn push(&mut self, data: &str) -> Result<Option<ModelSample>, ModelError> {
        let event: Value = serde_json::from_str(data).map_err(|error| {
            if self.native_scope.is_some() {
                invalid("invalid SIWC Responses event JSON")
            } else {
                invalid(format!("invalid Responses event JSON: {error}"))
            }
        })?;
        let kind = event["type"]
            .as_str()
            .ok_or_else(|| invalid("Responses event lacks type"))?;
        if kind.starts_with("response.reasoning") && self.native_scope.is_none() {
            return Err(invalid(
                "reasoning state is unsupported; use a non-thinking model",
            ));
        }
        if self.native_scope.is_some() && event.get("output_index").is_some() {
            let target = self
                .items
                .entry(index(&event, "output_index")?)
                .or_default();
            let id = event
                .get("item_id")
                .or_else(|| event.get("item").and_then(|v| v.get("id")))
                .and_then(Value::as_str)
                .filter(|v| !v.is_empty())
                .ok_or_else(|| invalid("SIWC event lacks output item identity"))?;
            if target
                .item_id
                .as_deref()
                .is_some_and(|previous| previous != id)
            {
                return Err(invalid("SIWC stream changed output item identity"));
            }
            target.item_id = Some(id.to_owned());
        }
        match kind {
            "response.created" | "response.in_progress" => {
                if let Some(id) = event["response"]["id"].as_str() {
                    self.check_response_id(id)?;
                }
            }
            "response.output_item.added" => {
                let index = index(&event, "output_index")?;
                let item = &event["item"];
                self.check_type(item)?;
                let target = self.items.entry(index).or_default();
                if target.item.is_some() {
                    return Err(invalid("duplicate output_item.added index"));
                }
                target.item = Some(item.clone());
            }
            "response.output_item.done" => {
                self.check_type(&event["item"])?;
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                if target.done.is_some() {
                    return Err(invalid("duplicate output_item.done index"));
                }
                target.done = Some(event["item"].clone());
            }
            "response.function_call_arguments.delta" => {
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                target.arguments.push_str(
                    event["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("function arguments delta is not text"))?,
                );
            }
            "response.output_text.delta" => {
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                let text = target
                    .text
                    .entry(index(&event, "content_index")?)
                    .or_default();
                text.push_str(
                    event["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("output text delta is not text"))?,
                );
            }
            "response.function_call_arguments.done" => {
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                if target.done_arguments.is_some() {
                    return Err(invalid("duplicate function arguments done"));
                }
                target.done_arguments = Some(
                    event["arguments"]
                        .as_str()
                        .ok_or_else(|| invalid("completed arguments are not text"))?
                        .to_owned(),
                );
            }
            "response.output_text.done" => {
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                if target
                    .done_text
                    .insert(
                        index(&event, "content_index")?,
                        event["text"]
                            .as_str()
                            .ok_or_else(|| invalid("completed text is not text"))?
                            .to_owned(),
                    )
                    .is_some()
                {
                    return Err(invalid("duplicate output text done"));
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta"
                if self.native_scope.is_some() =>
            {
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                let (map, key) = if kind == "response.reasoning_summary_text.delta" {
                    (&mut target.summary, "summary_index")
                } else {
                    (&mut target.reasoning, "content_index")
                };
                map.entry(index(&event, key)?).or_default().push_str(
                    event["delta"]
                        .as_str()
                        .ok_or_else(|| invalid("invalid SIWC reasoning delta"))?,
                );
            }
            "response.reasoning_summary_text.done" | "response.reasoning_text.done"
                if self.native_scope.is_some() =>
            {
                let target = self
                    .items
                    .entry(index(&event, "output_index")?)
                    .or_default();
                let (map, key) = if kind == "response.reasoning_summary_text.done" {
                    (&mut target.done_summary, "summary_index")
                } else {
                    (&mut target.done_reasoning, "content_index")
                };
                if map
                    .insert(
                        index(&event, key)?,
                        event["text"]
                            .as_str()
                            .ok_or_else(|| invalid("invalid SIWC finalized reasoning"))?
                            .to_owned(),
                    )
                    .is_some()
                {
                    return Err(invalid("duplicate SIWC reasoning finalization"));
                }
            }
            "response.reasoning_summary_part.added" | "response.reasoning_summary_part.done"
                if self.native_scope.is_some() =>
            {
                let part = &event["part"];
                if part["type"] != "summary_text" || !part["text"].is_string() {
                    return Err(invalid("unsupported SIWC summary part"));
                }
                if kind.ends_with(".done") {
                    let target = self
                        .items
                        .entry(index(&event, "output_index")?)
                        .or_default();
                    let key = index(&event, "summary_index")?;
                    let text = part["text"].as_str().unwrap();
                    if target
                        .done_summary
                        .get(&key)
                        .is_some_and(|previous| previous != text)
                    {
                        return Err(invalid("contradictory SIWC summary finalization"));
                    }
                    target.done_summary.insert(key, text.to_owned());
                }
            }
            "response.completed" => {
                let response = &event["response"];
                if response["status"].as_str() != Some("completed") {
                    return Err(invalid("completed event has non-completed status"));
                }
                let id = response["id"]
                    .as_str()
                    .filter(|id| !id.is_empty())
                    .ok_or_else(|| invalid("completed response lacks id"))?;
                self.check_response_id(id)?;
                return self.complete(response).map(Some);
            }
            "response.failed" | "response.incomplete" | "error" => {
                if self.native_scope.is_some()
                    && let Some(error) = super::siwc::structured_failure(&event)
                {
                    return Err(error);
                }
                return Err(invalid(format!("model service returned {kind}")));
            }
            // These carry duplicate presentation/status metadata, not model history.
            "response.content_part.added" | "response.content_part.done" => {
                if self.native_scope.is_some() {
                    let part = &event["part"];
                    if part["type"] != "output_text" || !part["text"].is_string() {
                        return Err(invalid("unsupported SIWC content part"));
                    }
                    if kind.ends_with(".done") {
                        let target = self
                            .items
                            .entry(index(&event, "output_index")?)
                            .or_default();
                        let key = index(&event, "content_index")?;
                        let text = part["text"].as_str().unwrap();
                        if target
                            .done_text
                            .get(&key)
                            .is_some_and(|previous| previous != text)
                        {
                            return Err(invalid("contradictory SIWC text finalization"));
                        }
                        target.done_text.insert(key, text.to_owned());
                    }
                }
            }
            _ => {
                return Err(if self.native_scope.is_some() {
                    invalid("unsupported SIWC Responses event")
                } else {
                    invalid(format!("unsupported Responses event: {kind}"))
                });
            }
        }
        Ok(None)
    }

    fn check_response_id(&mut self, id: &str) -> Result<(), ModelError> {
        if self
            .response_id
            .as_deref()
            .is_some_and(|previous| previous != id)
        {
            return Err(invalid("Responses stream changed response id"));
        }
        self.response_id = Some(id.to_owned());
        Ok(())
    }

    pub(super) fn complete(&self, response: &Value) -> Result<ModelSample, ModelError> {
        let output = response["output"]
            .as_array()
            .ok_or_else(|| invalid("completed response lacks complete output array"))?;
        for (index, partial) in &self.items {
            let item = usize::try_from(*index)
                .ok()
                .and_then(|index| output.get(index))
                .ok_or_else(|| invalid("streamed output item is missing from completed output"))?;
            if self.native_scope.is_some()
                && partial
                    .item_id
                    .as_deref()
                    .is_some_and(|id| item["id"] != id)
            {
                return Err(invalid("completed SIWC item changed identity"));
            }
            if let Some(added) = &partial.item {
                for key in [
                    "type",
                    "id",
                    "call_id",
                    "name",
                    "namespace",
                    "role",
                    "phase",
                ] {
                    if added
                        .get(key)
                        .is_some_and(|value| !value.is_null() && item.get(key) != Some(value))
                    {
                        return Err(invalid(format!("completed output changed streamed {key}")));
                    }
                }
            }
            if let Some(done) = &partial.done {
                if self.native_scope.is_some() && done != item {
                    return Err(invalid(
                        "completed SIWC output changed finalized native item",
                    ));
                }
                for key in [
                    "type",
                    "id",
                    "call_id",
                    "name",
                    "arguments",
                    "role",
                    "content",
                ] {
                    if done
                        .get(key)
                        .is_some_and(|value| !value.is_null() && item.get(key) != Some(value))
                    {
                        return Err(invalid(format!("completed output changed finalized {key}")));
                    }
                }
            }
            if partial
                .done_arguments
                .as_deref()
                .is_some_and(|arguments| item["arguments"].as_str() != Some(arguments))
            {
                return Err(invalid(
                    "completed tool arguments contradict arguments.done",
                ));
            }
            if !partial.arguments.is_empty()
                && (item["type"].as_str() != Some("function_call")
                    || !item["arguments"]
                        .as_str()
                        .is_some_and(|arguments| arguments.starts_with(&partial.arguments)))
            {
                return Err(invalid(
                    "completed tool arguments contradict streamed prefix",
                ));
            }
            for (index, text) in &partial.text {
                let content = usize::try_from(*index)
                    .ok()
                    .and_then(|index| item["content"].get(index));
                if !content.is_some_and(|content| {
                    content["type"].as_str() == Some("output_text")
                        && content["text"]
                            .as_str()
                            .is_some_and(|final_text| final_text.starts_with(text))
                }) {
                    return Err(invalid("completed text contradicts streamed prefix"));
                }
            }
            for (index, text) in &partial.done_text {
                let content = usize::try_from(*index)
                    .ok()
                    .and_then(|index| item["content"].get(index));
                if !content.is_some_and(|content| {
                    content["type"].as_str() == Some("output_text")
                        && content["text"].as_str() == Some(text)
                }) {
                    return Err(invalid("completed text contradicts output_text.done"));
                }
            }
            if self.native_scope.is_some() {
                for (field, kind, prefix, done) in [
                    (
                        "summary",
                        "summary_text",
                        &partial.summary,
                        &partial.done_summary,
                    ),
                    (
                        "content",
                        "reasoning_text",
                        &partial.reasoning,
                        &partial.done_reasoning,
                    ),
                ] {
                    for (index, text) in prefix {
                        let part = usize::try_from(*index)
                            .ok()
                            .and_then(|i| item[field].get(i));
                        if !part.is_some_and(|part| {
                            part["type"] == kind
                                && part["text"]
                                    .as_str()
                                    .is_some_and(|full| full.starts_with(text))
                        }) {
                            return Err(invalid(
                                "completed SIWC reasoning contradicts streamed prefix",
                            ));
                        }
                    }
                    for (index, text) in done {
                        let part = usize::try_from(*index)
                            .ok()
                            .and_then(|i| item[field].get(i));
                        if !part.is_some_and(|part| {
                            part["type"] == kind && part["text"].as_str() == Some(text)
                        }) {
                            return Err(invalid(
                                "completed SIWC reasoning contradicts finalized text",
                            ));
                        }
                    }
                }
            }
        }
        if let Some(scope) = &self.native_scope {
            let reply = super::accept_responses_reply(scope.clone(), response.clone())?;
            let usage = response.get("usage").and_then(|usage| {
                Some(TokenUsage::new(
                    usage["input_tokens"].as_u64()?,
                    usage["output_tokens"].as_u64().unwrap_or(0),
                ))
            });
            return Ok(ModelSample::new(reply, usage));
        }
        let mut text = String::new();
        let mut calls = Vec::new();
        for item in output {
            if item
                .get("status")
                .is_some_and(|status| status.as_str() != Some("completed"))
            {
                return Err(invalid(
                    "completed response contains an unfinished output item",
                ));
            }
            match validate_item_type(item)? {
                "function_call" => calls.push(ToolCall {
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
                "message" => {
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
                _ => unreachable!(),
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
}

fn index(event: &Value, key: &str) -> Result<u64, ModelError> {
    event[key]
        .as_u64()
        .ok_or_else(|| invalid(format!("Responses event lacks {key}")))
}

fn validate_item_type(item: &Value) -> Result<&str, ModelError> {
    if [
        "encrypted_content",
        "thought_signature",
        "thought_signatures",
        "signature",
    ]
    .iter()
    .any(|key| item.get(*key).is_some_and(|value| !value.is_null()))
    {
        return Err(invalid(
            "reasoning signatures cannot be preserved by current history",
        ));
    }
    if item.get("status").is_some_and(|status| {
        status.as_str() != Some("completed") && status.as_str() != Some("in_progress")
    }) {
        return Err(invalid("unsupported output item status"));
    }
    match item["type"].as_str() {
        Some(kind @ ("function_call" | "message")) => Ok(kind),
        _ => Err(invalid(
            "unsupported Responses output item; use a non-thinking function-calling model",
        )),
    }
}
