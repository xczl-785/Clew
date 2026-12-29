//! Fixed dialect rules, separate from stream state and application admission.
use crate::Error;
use serde_json::Value;

/// Closed protocol profiles; these are not independently configurable flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Thinking disabled; complete terminal output and legacy field comparison.
    ResponsesOff,
    /// Strict identity, lossless native facts and done-item terminal recovery.
    Native,
}
impl Mode {
    pub(crate) fn check_item(self, item: &Value) -> Result<(), String> {
        let kind = item["type"].as_str();
        if kind == Some("function_call")
            && !item["namespace"].is_null()
            && item["namespace"] != "functions"
        {
            return Err("unsupported Responses tool namespace".into());
        }
        if kind == Some("message")
            && !item["phase"].is_null()
            && !matches!(
                item["phase"].as_str(),
                Some("commentary" | "partial_answer" | "final_answer")
            )
        {
            return Err("invalid Responses message phase".into());
        }
        if item
            .get("status")
            .is_some_and(|status| !matches!(status.as_str(), Some("completed" | "in_progress")))
        {
            return Err("unsupported output item status".into());
        }
        match self {
            Self::Native if matches!(kind, Some("reasoning" | "message" | "function_call")) => {
                Ok(())
            }
            Self::Native => Err("unsupported native Responses output item".into()),
            Self::ResponsesOff => {
                if [
                    "encrypted_content",
                    "thought_signature",
                    "thought_signatures",
                    "signature",
                ]
                .iter()
                .any(|key| item.get(*key).is_some_and(|value| !value.is_null()))
                {
                    return Err("reasoning signatures cannot be preserved in Responses-Off".into());
                }
                if !matches!(kind, Some("function_call" | "message")) {
                    return Err("unsupported Responses-Off output item".into());
                }
                Ok(())
            }
        }
    }
    pub(crate) fn check_output(self, output: &[Value]) -> Result<(), String> {
        for item in output {
            self.check_item(item)?;
            if item
                .get("status")
                .is_some_and(|status| status.as_str() != Some("completed"))
            {
                return Err("completed response contains an unfinished output item".into());
            }
        }
        Ok(())
    }
    pub(crate) fn check_added(self, added: &Value, final_item: &Value) -> Result<(), String> {
        check_fields(
            added,
            final_item,
            &["type", "id", "call_id", "name", "role"],
        )
    }
    pub(crate) fn reconcile_done(self, done: &Value, final_item: &mut Value) -> Result<(), String> {
        if self == Self::Native && done["type"] == "reasoning" && final_item["type"] == "reasoning"
        {
            // Streaming reasoning state is replayed from output_item.done, as
            // required by Responses. Terminal ciphertext is another opaque
            // snapshot, not a byte-level consistency check on that state.
            for item in [done, &*final_item] {
                if item
                    .get("encrypted_content")
                    .is_some_and(|value| !value.is_null() && !value.is_string())
                {
                    return Err(
                        "completed output changed finalized native item: encrypted_content".into(),
                    );
                }
            }
            let mut canonical = final_item.clone();
            let fields = canonical.as_object_mut().expect("validated reasoning item");
            match done.get("encrypted_content") {
                Some(value) => {
                    fields.insert("encrypted_content".into(), value.clone());
                }
                None => {
                    fields.remove("encrypted_content");
                }
            }
            if done != &canonical {
                return Err(format!(
                    "completed output changed finalized native item: {}",
                    finalized_item_difference(done, &canonical)
                ));
            }
            *final_item = canonical;
            return Ok(());
        }
        if done["type"] == "message" && final_item["type"] == "message" && done != final_item {
            // Phase was reconciled independently. Preserve the terminal metadata
            // verbatim, treating only empty display arrays as absent for comparison.
            let before = comparable_message(done);
            let after = comparable_message(final_item);
            return match self {
                Self::Native if before != after => Err(format!(
                    "completed output changed finalized native item: {}",
                    finalized_item_difference(&before, &after)
                )),
                Self::Native => Ok(()),
                Self::ResponsesOff => check_fields(
                    &before,
                    &after,
                    &[
                        "type",
                        "id",
                        "call_id",
                        "name",
                        "arguments",
                        "role",
                        "content",
                    ],
                ),
            };
        }
        if self == Self::Native
            && done["type"] == "function_call"
            && final_item["type"] == "function_call"
            && done != final_item
        {
            // Both snapshots already passed the local functions namespace check.
            let mut canonical = done.clone();
            if let Some(namespace) = final_item.get("namespace") {
                canonical["namespace"] = namespace.clone();
            } else {
                canonical.as_object_mut().unwrap().remove("namespace");
            }
            if canonical == *final_item {
                return Ok(());
            }
        }
        match self {
            Self::Native if done != final_item => Err(format!(
                "completed output changed finalized native item: {}",
                finalized_item_difference(done, final_item)
            )),
            Self::Native => Ok(()),
            Self::ResponsesOff => check_fields(
                done,
                final_item,
                &[
                    "type",
                    "id",
                    "call_id",
                    "name",
                    "arguments",
                    "role",
                    "content",
                ],
            ),
        }
    }
}

fn comparable_message(item: &Value) -> Value {
    let mut value = item.clone();
    value.as_object_mut().unwrap().remove("phase");
    if let Some(parts) = value["content"].as_array_mut() {
        for part in parts {
            if part["type"] == "output_text" {
                for field in ["annotations", "logprobs"] {
                    if part[field].as_array().is_some_and(Vec::is_empty) {
                        part.as_object_mut().unwrap().remove(field);
                    }
                }
            }
        }
    }
    value
}

// Diagnostics only: rejection stays strict and no provider value or unknown key
// can become part of the returned error.
fn finalized_item_difference(done: &Value, final_item: &Value) -> &'static str {
    for (field, label) in [
        ("type", "type"),
        ("id", "id"),
        ("status", "status"),
        ("role", "role"),
        ("call_id", "call_id"),
        ("name", "name"),
        ("arguments", "arguments"),
        ("namespace", "namespace"),
        ("encrypted_content", "encrypted_content"),
        ("summary", "summary"),
    ] {
        if done.get(field) != final_item.get(field) {
            return label;
        }
    }
    if done.get("phase") != final_item.get("phase") {
        return if done.get("phase").is_none() || final_item.get("phase").is_none() {
            "phase_presence"
        } else {
            "phase_value"
        };
    }
    if done.get("content") != final_item.get("content") {
        if let (Some(before), Some(after)) =
            (done["content"].as_array(), final_item["content"].as_array())
        {
            if before.len() == after.len() {
                for (before, after) in before.iter().zip(after) {
                    for (field, label) in [
                        ("type", "content.type"),
                        ("text", "content.text"),
                        ("annotations", "content.annotations"),
                        ("logprobs", "content.logprobs"),
                    ] {
                        if before.get(field) != after.get(field) {
                            return label;
                        }
                    }
                }
            }
        }
        return "content";
    }
    "other_fields"
}
fn check_fields(source: &Value, target: &Value, keys: &[&str]) -> Result<(), String> {
    for key in keys {
        if source
            .get(*key)
            .is_some_and(|value| !value.is_null() && target.get(*key) != Some(value))
        {
            // Do not include provider-controlled keys or values in diagnostics.
            return Err("completed output changed a streamed or finalized field".into());
        }
    }
    Ok(())
}
pub(crate) fn check_header(response: &Value) -> Result<&str, String> {
    if response["status"].as_str() != Some("completed") {
        return Err("response has non-completed status".into());
    }
    if response.get("error").is_some_and(|v| !v.is_null())
        || response
            .get("incomplete_details")
            .is_some_and(|v| !v.is_null())
    {
        return Err("completed response contains failure details".into());
    }
    response["id"]
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| "completed response lacks id".into())
}
/// Validate a complete non-streaming provider body, without inventing SSE events.
/// Native schema/History admission remains the caller's responsibility.
pub fn validate_complete_response(mode: Mode, response: &Value) -> Result<(), Error> {
    check_header(response).map_err(Error::Invalid)?;
    let output = response["output"]
        .as_array()
        .ok_or_else(|| Error::Invalid("completed response lacks output array".into()))?;
    mode.check_output(output).map_err(Error::Invalid)?;
    check_sample(mode, output)
}

/// Called for new samples only. Old history is admitted separately by the host.
pub(crate) fn check_sample(mode: Mode, output: &[Value]) -> Result<(), Error> {
    let mut ids = std::collections::HashSet::new();
    let mut calls = std::collections::HashSet::new();
    for item in output {
        let tool = item["type"] == "function_call";
        if tool {
            if let Some(id) = item["call_id"].as_str()
                && !calls.insert(id)
            {
                return Err(Error::DuplicateToolCallId);
            }
            let raw = item["arguments"]
                .as_str()
                .ok_or(Error::MalformedToolArguments("missing Responses arguments"))?;
            crate::parse_wire_json(raw)
                .map_err(|_| Error::MalformedToolArguments("malformed Responses arguments"))?;
        }
        if mode == Mode::ResponsesOff && !item["id"].is_null() {
            let id = item["id"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| Error::Invalid("invalid Responses output identity".into()))?;
            if !ids.insert(id) {
                return Err(Error::Invalid("duplicate Responses output identity".into()));
            }
        }
        if item["type"] == "message"
            && item["content"]
                .as_array()
                .is_some_and(|parts| parts.iter().any(|part| part["type"] == "refusal"))
        {
            return Err(Error::Refusal);
        }
    }
    Ok(())
}
