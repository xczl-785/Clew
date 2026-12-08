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

impl GeminiReplyState {
    pub fn new(scope: String, parts: Vec<Value>) -> Result<Self, &'static str> {
        if scope.len() != 64 || !scope.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err("invalid Gemini replay scope");
        }
        if parts.is_empty() {
            return Err("empty Gemini reply");
        }
        let mut provider_ids = HashSet::new();
        for part in &parts {
            let object = part.as_object().ok_or("Gemini Part must be an object")?;
            if object.keys().any(|key| {
                !matches!(
                    key.as_str(),
                    "text" | "thought" | "thoughtSignature" | "functionCall"
                )
            }) {
                return Err("unsupported Gemini Part field");
            }
            if part.get("thought").is_some_and(|value| !value.is_boolean())
                || part
                    .get("thoughtSignature")
                    .is_some_and(|value| value.as_str().is_none_or(str::is_empty))
            {
                return Err("invalid Gemini thought marker or signature");
            }
            match (part.get("text"), part.get("functionCall")) {
                (Some(text), None) if text.is_string() => {}
                (None, Some(call)) if part["thought"] != true => {
                    let fields = call.as_object().ok_or("invalid Gemini function call")?;
                    if fields
                        .keys()
                        .any(|key| !matches!(key.as_str(), "id" | "name" | "args"))
                        || call["name"].as_str().is_none_or(|name| {
                            name.trim().is_empty() || name.chars().any(char::is_control)
                        })
                        || call.get("args").is_some_and(|args| !args.is_object())
                    {
                        return Err("incomplete Gemini function call");
                    }
                    if let Some(id) = call.get("id") {
                        let id = id
                            .as_str()
                            .filter(|id| !id.trim().is_empty() && !id.chars().any(char::is_control))
                            .ok_or("invalid Gemini function call identity")?;
                        if !provider_ids.insert(id) {
                            return Err("duplicate Gemini function call identity");
                        }
                    }
                }
                _ => return Err("unsupported Gemini Part content"),
            }
        }
        Ok(Self { scope, parts })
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
