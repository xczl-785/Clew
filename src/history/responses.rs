//! Ordered, vendor-owned reply facts. This is independent of plaintext Chat reasoning.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponsesReplayScope {
    /// Non-secret identity of the authenticated connection/account. A principal switch
    /// must supply a different identity; token values never belong in this state.
    pub connection: String,
    pub endpoint: String,
    pub model: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "SavedReply")]
pub struct ResponsesReplyState {
    scope: ResponsesReplayScope,
    response_id: String,
    output: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SavedReply {
    scope: ResponsesReplayScope,
    response_id: String,
    output: Vec<Value>,
}

impl TryFrom<SavedReply> for ResponsesReplyState {
    type Error = &'static str;
    fn try_from(saved: SavedReply) -> Result<Self, Self::Error> {
        Self::new(saved.scope, saved.response_id, saved.output)
    }
}

impl std::fmt::Debug for ResponsesReplyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ResponsesReplyState")
            .field("scope", &self.scope)
            .field("response_id", &self.response_id)
            .field("output_items", &self.output.len())
            .field("output", &"REDACTED")
            .finish()
    }
}

pub(crate) enum ReplyAdmissionError {
    Invalid(&'static str),
    IncompleteToolIdentity,
    MalformedToolArguments(&'static str),
    DuplicateToolCallId(&'static str),
}

impl From<&'static str> for ReplyAdmissionError {
    fn from(message: &'static str) -> Self {
        Self::Invalid(message)
    }
}

impl ReplyAdmissionError {
    pub(crate) fn diagnostic(&self) -> &'static str {
        match self {
            Self::Invalid(message)
            | Self::MalformedToolArguments(message)
            | Self::DuplicateToolCallId(message) => message,
            Self::IncompleteToolIdentity => "Responses identity is missing",
        }
    }
}

impl ResponsesReplyState {
    pub fn new(
        scope: ResponsesReplayScope,
        response_id: String,
        output: Vec<Value>,
    ) -> Result<Self, &'static str> {
        Self::admit(scope, response_id, output).map_err(|error| error.diagnostic())
    }

    pub(crate) fn admit(
        scope: ResponsesReplayScope,
        response_id: String,
        mut output: Vec<Value>,
    ) -> Result<Self, ReplyAdmissionError> {
        if [
            &scope.connection,
            &scope.endpoint,
            &scope.model,
            &response_id,
        ]
        .iter()
        .any(|s| s.trim().is_empty())
            || output.is_empty()
        {
            return Err("Responses reply identity is missing".into());
        }
        for item in &output {
            if item["type"].as_str().is_some_and(|kind| {
                !matches!(kind, "message" | "reasoning" | "function_call")
                    && (kind.ends_with("_call")
                        || (!item["call_id"].is_null()
                            && (!item["arguments"].is_null() || !item["name"].is_null())))
            }) {
                return Err("unsupported Responses tool type".into());
            }
            if item["type"] == "message"
                && item["content"].as_array().is_some_and(|parts| {
                    parts
                        .iter()
                        .any(|part| part["type"] == "refusal" || !part["refusal"].is_null())
                })
            {
                return Err("Responses reply contains refusal".into());
            }
        }
        output.retain(|item| {
            let supported = matches!(
                item["type"].as_str(),
                Some("reasoning" | "message" | "function_call")
            );
            if !supported {
                tracing::debug!("ignored unsupported Responses history item");
            }
            supported
        });
        if output.is_empty() {
            return Err("Responses reply has no supported output".into());
        }
        let mut ids = HashSet::new();
        let mut calls = HashSet::new();
        for item in &mut output {
            let id = required_string(item, "id").map_err(|message| {
                if item["type"] == "function_call" {
                    ReplyAdmissionError::IncompleteToolIdentity
                } else {
                    ReplyAdmissionError::Invalid(message)
                }
            })?;
            if !ids.insert(id.to_owned()) {
                let message = "duplicate Responses item identity";
                if item["type"] == "function_call"
                    && item["call_id"]
                        .as_str()
                        .is_some_and(|id| calls.contains(id))
                {
                    return Err(ReplyAdmissionError::DuplicateToolCallId(message));
                }
                return Err(message.into());
            }
            let kind = required_string(item, "type")?.to_owned();
            let allowed: &[&str] = match kind.as_str() {
                "reasoning" => &[
                    "type",
                    "id",
                    "status",
                    "summary",
                    "content",
                    "encrypted_content",
                ],
                "message" => &["type", "id", "status", "role", "phase", "content"],
                "function_call" => &[
                    "type",
                    "id",
                    "status",
                    "call_id",
                    "name",
                    "arguments",
                    "namespace",
                ],
                _ => return Err("unsupported Responses output item".into()),
            };
            item.as_object_mut()
                .expect("supported item")
                .retain(|key, _| {
                    let keep = allowed.contains(&key.as_str());
                    if !keep {
                        tracing::debug!("ignored unsupported Responses history field");
                    }
                    keep
                });
            if let Some(status) = item.get("status")
                && status != "completed"
            {
                return Err("Responses item is not completed".into());
            }
            match kind.as_str() {
                "reasoning" => {
                    if let Some(summary) = item.get_mut("summary") {
                        text_parts(summary, "summary_text", false)?;
                    } else if item.get("content").is_none() {
                        return Err("missing reasoning summary or content".into());
                    }
                    if let Some(content) = item.get_mut("content") {
                        text_parts(content, "reasoning_text", false)?;
                    }
                    if item
                        .get("encrypted_content")
                        .is_some_and(|v| !v.is_string() && !v.is_null())
                    {
                        return Err("invalid encrypted reasoning state".into());
                    }
                }
                "message" => {
                    if item["role"] != "assistant" {
                        return Err("invalid Responses message role".into());
                    }
                    if !item["phase"].is_null() {
                        match item["phase"].as_str() {
                            Some("commentary" | "partial_answer" | "final_answer") => {}
                            Some(phase) if !phase.is_empty() => {
                                tracing::debug!("ignored unknown Responses history message phase");
                                item.as_object_mut()
                                    .expect("message object")
                                    .remove("phase");
                            }
                            _ => return Err("invalid Responses message phase".into()),
                        }
                    }
                    text_parts(&mut item["content"], "output_text", true)?;
                }
                "function_call" => {
                    let call_id = required_string(item, "call_id")
                        .map_err(|_| ReplyAdmissionError::IncompleteToolIdentity)?;
                    if !calls.insert(call_id.to_owned()) {
                        return Err(ReplyAdmissionError::DuplicateToolCallId(
                            "duplicate Responses call identity",
                        ));
                    }
                    required_string(item, "name")
                        .map_err(|_| ReplyAdmissionError::IncompleteToolIdentity)?;
                    // S0a has only the existing local function-tool identity. No foreign namespace aliasing.
                    if let Some(namespace) = item.get("namespace")
                        && !namespace.is_null()
                        && namespace != "functions"
                    {
                        return Err("unsupported Responses tool namespace".into());
                    }
                    let arguments = item["arguments"].as_str().ok_or(
                        ReplyAdmissionError::MalformedToolArguments(
                            "missing Responses call arguments",
                        ),
                    )?;
                    let parsed: Value =
                        responses_protocol::parse_wire_json(arguments).map_err(|_| {
                            ReplyAdmissionError::MalformedToolArguments(
                                "malformed Responses call arguments",
                            )
                        })?;
                    if !parsed.is_object() {
                        return Err(ReplyAdmissionError::MalformedToolArguments(
                            "Responses call arguments must be an object",
                        ));
                    }
                }
                _ => unreachable!(),
            }
        }
        Ok(Self {
            scope,
            response_id,
            output,
        })
    }
    pub fn scope(&self) -> &ResponsesReplayScope {
        &self.scope
    }
    pub fn output(&self) -> &[Value] {
        &self.output
    }
    pub fn response_id(&self) -> &str {
        &self.response_id
    }
    pub(crate) fn calls(&self) -> impl Iterator<Item = &Value> {
        self.output
            .iter()
            .filter(|item| item["type"] == "function_call")
    }
    pub(crate) fn text(&self) -> String {
        let explicit_final = self
            .output
            .iter()
            .any(|item| item["type"] == "message" && item["phase"] == "final_answer");
        self.output
            .iter()
            .filter(|item| {
                item["type"] == "message"
                    && !matches!(
                        item["phase"].as_str(),
                        Some("commentary" | "partial_answer")
                    )
                    && (!explicit_final || item["phase"] == "final_answer")
            })
            .flat_map(|item| item["content"].as_array().into_iter().flatten())
            .filter_map(|part| part["text"].as_str())
            .collect()
    }
    pub(crate) fn validate_calls<'a>(
        &self,
        calls: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<(), &'static str> {
        let actual: Vec<_> = calls.collect();
        let saved: Vec<_> = self.calls().collect();
        if saved.len() != actual.len() {
            return Err("Responses state and Call batch differ");
        }
        for (item, (id, name, arguments)) in saved.into_iter().zip(actual) {
            // The raw arguments are replayed exactly; no second normalization or alternate tool truth.
            if item["call_id"] != id || item["name"] != name || item["arguments"] != arguments {
                return Err("Responses state and Call identity or arguments differ");
            }
        }
        Ok(())
    }
    pub(crate) fn validate_final(&self, content: &str) -> Result<(), &'static str> {
        if content.trim().is_empty() || self.calls().next().is_some() || self.text() != content {
            return Err("Responses state and final text differ");
        }
        Ok(())
    }
}

fn required_string<'a>(item: &'a Value, key: &str) -> Result<&'a str, &'static str> {
    item.get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .ok_or("Responses identity is missing")
}

fn text_parts(value: &mut Value, kind: &str, annotations: bool) -> Result<(), &'static str> {
    let parts = value.as_array_mut().ok_or("invalid Responses content")?;
    parts.retain(|part| {
        let keep = part["type"] == kind;
        if !keep {
            tracing::debug!("ignored unsupported Responses history content");
        }
        keep
    });
    for part in parts {
        if !part["text"].is_string() {
            return Err("invalid Responses content text");
        }
        part.as_object_mut()
            .ok_or("invalid Responses content part")?
            .retain(|key, value| {
                // Preserve existing empty arrays for backwards-compatible native replay,
                // but never forward unsupported citation/probability data.
                let keep = matches!(key.as_str(), "type" | "text")
                    || (annotations
                        && matches!(key.as_str(), "annotations" | "logprobs")
                        && value.as_array().is_some_and(Vec::is_empty));
                if !keep {
                    tracing::debug!("ignored unsupported Responses content metadata");
                }
                keep
            });
    }
    Ok(())
}
