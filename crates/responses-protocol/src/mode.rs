//! Fixed dialect rules, separate from stream state and application admission.
use crate::Error;
use serde_json::Value;

/// Closed protocol profiles; these are not independently configurable flags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Thinking disabled; complete terminal output.
    ResponsesOff,
    /// Strict identity, lossless native facts and done-item terminal recovery.
    Native,
}
impl Mode {
    pub(crate) fn check_item(self, item: &Value) -> Result<(), String> {
        let kind = item["type"].as_str();
        if kind.is_none() {
            return Err("Responses item lacks type".into());
        }
        if !supported_item(item) {
            if kind.is_some_and(|kind| kind.ends_with("_call"))
                || (!item["call_id"].is_null()
                    && (!item["arguments"].is_null() || !item["name"].is_null()))
            {
                return Err("unsupported Responses tool type".into());
            }
            tracing::debug!("ignored unsupported Responses output item fields");
            return Ok(());
        }
        if kind == Some("function_call")
            && !item["namespace"].is_null()
            && item["namespace"] != "functions"
        {
            return Err("unsupported Responses tool namespace".into());
        }
        if kind == Some("message") && !item["phase"].is_null() {
            if item["phase"].as_str().is_none_or(str::is_empty) {
                return Err("invalid Responses message phase".into());
            }
            if message_phase(item).is_none() {
                tracing::debug!("ignored unknown Responses message phase");
            }
        }
        if item.get("status").is_some_and(|status| {
            !matches!(
                status.as_str(),
                Some("completed" | "in_progress" | "incomplete")
            )
        }) {
            return Err("unsupported output item status".into());
        }
        if self == Self::ResponsesOff
            && (kind == Some("reasoning")
                || [
                    "encrypted_content",
                    "thought_signature",
                    "thought_signatures",
                    "signature",
                ]
                .iter()
                .any(|key| item.get(*key).is_some_and(|v| !v.is_null())))
        {
            return Err("reasoning state is unsupported in Responses-Off".into());
        }
        Ok(())
    }
    pub(crate) fn check_output(self, output: &[Value]) -> Result<(), String> {
        for item in output {
            self.check_item(item)?;
            if supported_item(item)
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
        check_fields(
            added,
            final_item,
            &["type", "id", "call_id", "name", "role"],
        )
    }
    pub(crate) fn reconcile_done(self, done: &Value, final_item: &mut Value) -> Result<(), Error> {
        self.check_added(done, final_item).map_err(Error::Invalid)?;
        if done["type"] == "function_call"
            && (done["status"].is_null() || done["status"] == "completed")
            && let Some(raw) = done.get("arguments").filter(|value| !value.is_null())
        {
            check_closed_arguments(raw, &final_item["arguments"])?;
        }
        // A completed terminal is authoritative for presentation and provisional data.
        // Compare only independently closed tool argument objects, not SSE prefixes.
        // Keep the native opaque reasoning fact from the done event, not a
        // byte comparison with a separately encrypted terminal snapshot.
        if self == Self::Native && done["type"] == "reasoning" {
            for item in [done, &*final_item] {
                if item
                    .get("encrypted_content")
                    .is_some_and(|v| !v.is_null() && !v.is_string())
                {
                    return Err(Error::Invalid(
                        "invalid finalized Responses encrypted_content".into(),
                    ));
                }
            }
            if let Some(value) = done.get("encrypted_content") {
                final_item["encrypted_content"] = value.clone();
            } else {
                final_item
                    .as_object_mut()
                    .expect("reasoning object")
                    .remove("encrypted_content");
            }
        }
        Ok(())
    }
}

fn closed_arguments(value: &Value) -> Result<Value, Error> {
    let raw = value
        .as_str()
        .ok_or(Error::MalformedToolArguments("missing Responses arguments"))?;
    let arguments = crate::parse_wire_json(raw)
        .map_err(|_| Error::MalformedToolArguments("malformed Responses arguments"))?;
    if !arguments.is_object() {
        return Err(Error::MalformedToolArguments(
            "Responses arguments must be an object",
        ));
    }
    Ok(arguments)
}

pub(crate) fn check_closed_arguments(before: &Value, terminal: &Value) -> Result<(), Error> {
    if closed_arguments(before)? != closed_arguments(terminal)? {
        return Err(Error::Invalid(
            "completed tool arguments contradict a closed argument object".into(),
        ));
    }
    Ok(())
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
    if response["status"] == "incomplete" {
        return Err(incomplete_error(response));
    }
    check_header(response).map_err(Error::Invalid)?;
    let output = response["output"]
        .as_array()
        .ok_or_else(|| Error::Invalid("completed response lacks output array".into()))?;
    if output
        .iter()
        .any(|item| supported_item(item) && item["status"] == "incomplete")
    {
        return Err(Error::Invalid(
            "completed response contains incomplete output".into(),
        ));
    }
    mode.check_output(output).map_err(Error::Invalid)?;
    check_sample(mode, output)
}

/// Called for new samples only. Old history is admitted separately by the host.
pub(crate) fn check_sample(mode: Mode, output: &[Value]) -> Result<(), Error> {
    let mut ids = std::collections::HashSet::new();
    let mut calls = std::collections::HashSet::new();
    for item in output {
        if !supported_item(item) {
            continue;
        }
        let tool = item["type"] == "function_call";
        if tool {
            if let Some(id) = item["call_id"].as_str()
                && !calls.insert(id)
            {
                return Err(Error::DuplicateToolCallId);
            }
            if ["call_id", "name"]
                .iter()
                .any(|key| item[*key].as_str().is_none_or(|s| s.trim().is_empty()))
            {
                return Err(Error::IncompleteToolIdentity(
                    "missing Responses tool identity",
                ));
            }
            closed_arguments(&item["arguments"])?;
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
                .is_some_and(|parts| parts.iter().any(refusal))
        {
            return Err(Error::Refusal);
        }
    }
    Ok(())
}

pub(crate) fn incomplete_error(response: &Value) -> Error {
    match response["incomplete_details"]["reason"].as_str() {
        Some("content_filter") => Error::Refusal,
        Some(
            "context_length_exceeded" | "context_window_exceeded" | "model_context_window_exceeded",
        ) => Error::InputOverflow,
        Some("max_output_tokens") => Error::OutputLimitReached,
        _ => Error::IncompleteUnknown,
    }
}

/// Only these labels carry presentation semantics. Other nonempty strings
/// are extensions, equivalent to an omitted phase for projection.
pub(crate) fn message_phase(item: &Value) -> Option<&str> {
    item["phase"]
        .as_str()
        .filter(|phase| matches!(*phase, "commentary" | "partial_answer" | "final_answer"))
}

pub(crate) fn supported_item(item: &Value) -> bool {
    matches!(
        item["type"].as_str(),
        Some("message" | "reasoning" | "function_call")
    )
}

/// Same explicit refusal marker for streamed and complete-body admission.
pub(crate) fn refusal(part: &Value) -> bool {
    part["type"] == "refusal" || !part["refusal"].is_null()
}
