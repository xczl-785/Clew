//! The ordered model Parts retained for same-route stateless Gemini replay.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredReply")]
pub struct GeminiReplyState {
    scope: String,
    parts: Vec<Value>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredReply {
    scope: String,
    parts: Vec<Value>,
}

impl TryFrom<StoredReply> for GeminiReplyState {
    type Error = &'static str;

    fn try_from(saved: StoredReply) -> Result<Self, Self::Error> {
        Self::new(saved.scope, saved.parts)
    }
}

impl std::fmt::Debug for GeminiReplyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GeminiReplyState")
            .field("part_count", &self.parts.len())
            .finish_non_exhaustive()
    }
}

// Keep wire failure semantics typed until the adapter maps them to public codes.
pub(crate) enum GeminiReplyStateError {
    Structural(&'static str),
    Empty,
    ToolIdentity,
    ToolArguments,
    DuplicateToolIdentity,
}

impl GeminiReplyStateError {
    pub(crate) fn diagnostic(&self) -> &'static str {
        match self {
            Self::Structural(text) => text,
            Self::Empty => "empty Gemini reply",
            Self::ToolIdentity => "invalid Gemini function call identity",
            Self::ToolArguments => "invalid Gemini function call arguments",
            Self::DuplicateToolIdentity => "duplicate Gemini function call identity",
        }
    }
}

impl GeminiReplyState {
    pub fn new(scope: String, parts: Vec<Value>) -> Result<Self, &'static str> {
        Self::from_wire(scope, parts).map_err(|error| error.diagnostic())
    }

    pub(crate) fn from_wire(
        scope: String,
        parts: Vec<Value>,
    ) -> Result<Self, GeminiReplyStateError> {
        use GeminiReplyStateError::*;
        if scope.len() != 64 || !scope.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(Structural("invalid Gemini replay scope"));
        }
        let parts = parts
            .into_iter()
            .map(Self::normalize_part)
            .collect::<Result<Vec<_>, _>>()?
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        Self::validate_parts(&parts)?;
        Ok(Self { scope, parts })
    }

    pub(crate) fn normalize_part(mut part: Value) -> Result<Option<Value>, GeminiReplyStateError> {
        let object = part
            .as_object_mut()
            .ok_or(GeminiReplyStateError::Structural(
                "Gemini Part must be an object",
            ))?;
        if object.contains_key("functionCall")
            && [
                "functionResponse",
                "executableCode",
                "codeExecutionResult",
                "inlineData",
                "fileData",
            ]
            .iter()
            .any(|key| object.get(*key).is_some_and(|value| !value.is_null()))
        {
            return Err(GeminiReplyStateError::Structural(
                "conflicting Gemini Part content",
            ));
        }
        let before = object.len();
        object.retain(|key, _| {
            matches!(
                key.as_str(),
                "text" | "thought" | "thoughtSignature" | "functionCall"
            )
        });
        if object.len() != before {
            tracing::debug!("Ignoring unsupported Gemini non-tool Part extensions");
        }
        for key in ["thought", "thoughtSignature"] {
            if object.get(key).is_some_and(Value::is_null) {
                object.remove(key);
            }
        }
        if let Some(call) = object
            .get_mut("functionCall")
            .and_then(Value::as_object_mut)
            && call.get("id").is_some_and(Value::is_null)
        {
            call.remove("id");
        }
        Ok((object.contains_key("text") || object.contains_key("functionCall")).then_some(part))
    }

    pub(crate) fn validate_parts(parts: &[Value]) -> Result<(), GeminiReplyStateError> {
        use GeminiReplyStateError::*;
        if parts.is_empty() {
            return Err(Empty);
        }
        let mut provider_ids = HashSet::new();
        for part in parts {
            part.as_object()
                .ok_or(Structural("Gemini Part must be an object"))?;
            if part.get("thought").is_some_and(|value| !value.is_boolean())
                || part
                    .get("thoughtSignature")
                    .is_some_and(|value| value.as_str().is_none_or(str::is_empty))
            {
                return Err(Structural("invalid Gemini thought marker or signature"));
            }
            match (part.get("text"), part.get("functionCall")) {
                (Some(text), None) if text.is_string() => {}
                (None, Some(call)) if part["thought"] != true => {
                    let fields = call
                        .as_object()
                        .ok_or(Structural("invalid Gemini function call"))?;
                    if fields
                        .keys()
                        .any(|key| !matches!(key.as_str(), "id" | "name" | "args"))
                    {
                        return Err(Structural("unsupported Gemini function call field"));
                    }
                    if call["name"].as_str().is_none_or(|name| {
                        name.trim().is_empty() || name.chars().any(char::is_control)
                    }) {
                        return Err(ToolIdentity);
                    }
                    if call.get("args").is_some_and(|args| !args.is_object()) {
                        return Err(ToolArguments);
                    }
                    if let Some(id) = call.get("id") {
                        let id = id
                            .as_str()
                            .filter(|id| !id.trim().is_empty() && !id.chars().any(char::is_control))
                            .ok_or(ToolIdentity)?;
                        if !provider_ids.insert(id) {
                            return Err(DuplicateToolIdentity);
                        }
                    }
                }
                _ => return Err(Structural("unsupported Gemini Part content")),
            }
        }
        Ok(())
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    pub fn parts(&self) -> &[Value] {
        &self.parts
    }

    /// Clew's adapter-local association. Never emit this in place of Google's
    /// optional functionCall.id; that field stays in the original Part.
    pub fn call_identity(part_index: usize) -> String {
        format!("gemini_part_{part_index}")
    }

    pub fn text(&self) -> String {
        self.parts
            .iter()
            .filter(|part| part["thought"] != true)
            .filter_map(|part| part["text"].as_str())
            .collect()
    }

    pub(crate) fn validate_final(&self, text: &str) -> Result<(), &'static str> {
        if text.trim().is_empty()
            || self
                .parts
                .iter()
                .any(|part| part.get("functionCall").is_some())
            || self.text() != text
        {
            return Err("Gemini final does not match the saved model Parts");
        }
        Ok(())
    }

    pub(crate) fn validate_calls<'a>(
        &self,
        calls: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<(), &'static str> {
        let mut saved = self
            .parts
            .iter()
            .enumerate()
            .filter_map(|(index, part)| part.get("functionCall").map(|call| (index, call)));
        for (id, name, args) in calls {
            let (index, call) = saved.next().ok_or("unmatched Gemini call")?;
            if id != Self::call_identity(index)
                || call["name"] != name
                || serde_json::from_str::<Value>(args).ok().as_ref()
                    != Some(
                        &call
                            .get("args")
                            .cloned()
                            .unwrap_or_else(|| Value::Object(Default::default())),
                    )
            {
                return Err("saved Gemini call does not match the accepted Call");
            }
        }
        if saved.next().is_some() {
            return Err("Gemini calls were not all accepted");
        }
        Ok(())
    }
}
