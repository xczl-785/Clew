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
            Self::Native => &[
                "type",
                "id",
                "call_id",
                "name",
                "namespace",
                "role",
                "phase",
            ],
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
        match self {
            Self::Native if done != final_item => Err(format!(
                "completed output changed finalized native item: {}",
                finalized_item_difference(done, final_item)
            )),
            Self::Native => Ok(()),
            Self::ResponsesOff => check_fields(
                "done",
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
