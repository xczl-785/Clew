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
        match self {
            Self::Native if matches!(kind, Some("reasoning" | "message" | "function_call")) => {
                Ok(())
            }
            Self::Native => Err("unsupported native Responses output item".into()),
            Self::ResponsesOff => {
                if kind == Some("function_call")
                    && !item["namespace"].is_null()
                    && item["namespace"] != "functions"
                {
                    return Err("unsupported Responses tool namespace".into());
                }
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
                if item.get("status").is_some_and(|status| {
                    !matches!(status.as_str(), Some("completed" | "in_progress"))
                }) {
                    return Err("unsupported output item status".into());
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
            if self == Self::ResponsesOff
                && item
                    .get("status")
                    .is_some_and(|status| status.as_str() != Some("completed"))
            {
                return Err("completed response contains an unfinished output item".into());
            }
        }
        Ok(())
    }
    pub(crate) fn check_added(self, added: &Value, final_item: &Value) -> Result<(), String> {
        let keys: &[&str] = match self {
            Self::ResponsesOff => &["type", "id", "call_id", "name"],
            Self::Native => &["type", "id", "call_id", "name", "namespace", "role"],
        };
        check_fields("added", added, final_item, keys)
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
            let fields = final_item
                .as_object_mut()
                .expect("validated reasoning item");
            match done.get("encrypted_content") {
                Some(value) => {
                    fields.insert("encrypted_content".into(), value.clone());
                }
                None => {
                    fields.remove("encrypted_content");
                }
            }
        }
        if self == Self::ResponsesOff {
            check_fields(
                "done",
                done,
                final_item,
                &["type", "id", "call_id", "name", "arguments", "role"],
            )?;
            if done["content"].is_null() {
                return Ok(());
            }
        } else {
            // Compare replay and execution facts only. Provider metadata can
            // legitimately differ between a completed item and the envelope.
            for key in [
                "type",
                "id",
                "role",
                "call_id",
                "name",
                "arguments",
                "namespace",
                "encrypted_content",
                "summary",
            ] {
                if done.get(key) != final_item.get(key) {
                    return Err(format!(
                        "completed output changed finalized native item: {key}"
                    ));
                }
            }
            if done["status"] != final_item["status"]
                && [done, &*final_item]
                    .iter()
                    .any(|item| !item["status"].is_null() && item["status"] != "completed")
            {
                return Err("completed output changed finalized native item: status".into());
            }
            if done["type"] != "message" && done.get("phase") != final_item.get("phase") {
                return Err("completed output changed finalized native item: phase_value".into());
            }
        }
        if let Some(field) = content_difference(done, final_item) {
            return Err(match self {
                Self::Native => format!("completed output changed finalized native item: {field}"),
                Self::ResponsesOff => "completed output vs done: content changed".into(),
            });
        }
        Ok(())
    }
}

// Only message presentation metadata (annotations, logprobs, etc.) can vary.
// Reasoning content remains a replay fact.
fn content_difference(done: &Value, final_item: &Value) -> Option<&'static str> {
    if done.get("content") == final_item.get("content") {
        return None;
    }
    if done["type"] == "message"
        && let (Some(before), Some(after)) =
            (done["content"].as_array(), final_item["content"].as_array())
        && before.len() == after.len()
    {
        for (left, right) in before.iter().zip(after) {
            if left["type"] != "output_text" || right["type"] != "output_text" {
                return Some("content.type");
            }
            if left["text"] != right["text"] {
                return Some("content.text");
            }
        }
        return None;
    }
    Some("content")
}

fn check_fields(
    stage: &'static str,
    source: &Value,
    target: &Value,
    keys: &[&str],
) -> Result<(), String> {
    for key in keys {
        if source
            .get(*key)
            .is_some_and(|value| !value.is_null() && target.get(*key) != Some(value))
        {
            // Do not include provider-controlled keys or values in diagnostics.
            let change = match target.get(*key) {
                None => "missing",
                Some(Value::Null) => "null",
                Some(_) => "changed",
            };
            return Err(format!("completed output vs {stage}: {key} {change}"));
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
        .filter(|id| !id.is_empty())
        .ok_or_else(|| "completed response lacks id".into())
}
/// Validate a complete non-streaming provider body, without inventing SSE events.
/// Native schema/History admission remains the caller's responsibility.
pub fn validate_complete_response(mode: Mode, response: &Value) -> Result<(), Error> {
    check_header(response).map_err(Error::Invalid)?;
    let output = response["output"]
        .as_array()
        .ok_or_else(|| Error::Invalid("completed response lacks output array".into()))?;
    mode.check_output(output).map_err(Error::Invalid)
}

#[cfg(test)]
mod field_tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn field_conflicts_report_only_stage_key_and_change() {
        let added = json!({"id":"secret"});
        for (item, change) in [
            (json!({}), "missing"),
            (json!({"id":null}), "null"),
            (json!({"id":"other"}), "changed"),
        ] {
            assert_eq!(
                Mode::Native.check_added(&added, &item).unwrap_err(),
                format!("completed output vs added: id {change}")
            );
        }
        assert_eq!(
            Mode::ResponsesOff
                .reconcile_done(&json!({"arguments":"secret"}), &mut json!({}))
                .unwrap_err(),
            "completed output vs done: arguments missing"
        );
    }
}
