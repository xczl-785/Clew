//! Permanent, content-free Responses diagnostics shared by API and account adapters.
use serde_json::Value;

pub(super) fn code(value: &str) -> &'static str {
    const FINALIZED_DIAGNOSTICS: &[&str] = &[
        "completed output changed finalized native item: type",
        "completed output changed finalized native item: id",
        "completed output changed finalized native item: status",
        "completed output changed finalized native item: role",
        "completed output changed finalized native item: call_id",
        "completed output changed finalized native item: name",
        "completed output changed finalized native item: arguments",
        "completed output changed finalized native item: namespace",
        "completed output changed finalized native item: encrypted_content",
        "completed output changed finalized native item: summary",
        "completed output changed finalized native item: phase_presence",
        "completed output changed finalized native item: phase_value",
        "completed output changed finalized native item: content.type",
        "completed output changed finalized native item: content.text",
        "completed output changed finalized native item: content.annotations",
        "completed output changed finalized native item: content.logprobs",
        "completed output changed finalized native item: content",
        "completed output changed finalized native item: other_fields",
    ];
    if let Some(&known) = FINALIZED_DIAGNOSTICS.iter().find(|&&known| known == value) {
        return known;
    }
    match value {
        "Responses call arguments must be an object" => {
            "Responses call arguments must be an object"
        }
        "Responses event after completed response" => "Responses event after completed response",
        "Responses event lacks content_index" => "Responses event lacks content_index",
        "Responses event lacks output_index" => "Responses event lacks output_index",
        "Responses event lacks summary_index" => "Responses event lacks summary_index",
        "Responses event lacks type" => "Responses event lacks type",
        "Responses identity is missing" => "Responses identity is missing",
        "Responses item is not completed" => "Responses item is not completed",
        "Responses item must be an object" => "Responses item must be an object",
        "Responses reply did not complete" => "Responses reply did not complete",
        "Responses reply contained neither final text nor tools" => {
            "Responses reply contained neither final text nor tools"
        }
        "Responses reply identity is missing" => "Responses reply identity is missing",
        "Responses state and Call batch differ" => "Responses state and Call batch differ",
        "Responses state and Call identity or arguments differ" => {
            "Responses state and Call identity or arguments differ"
        }
        "Responses state and final text differ" => "Responses state and final text differ",
        "Responses stream changed response id" => "Responses stream changed response id",
        "Responses stream ended without response.completed" => {
            "Responses stream ended without response.completed"
        }
        "Responses stream returned no accepted reply" => {
            "Responses stream returned no accepted reply"
        }
        "SIWC stream ended without response.completed" => {
            "SIWC stream ended without response.completed"
        }
        "completed arguments are not text" => "completed arguments are not text",
        "complete tool arguments are not text" => "complete tool arguments are not text",
        "completed native Responses item changed identity" => {
            "completed native Responses item changed identity"
        }
        "completed native Responses reasoning contradicts finalized text" => {
            "completed native Responses reasoning contradicts finalized text"
        }
        "completed native Responses reasoning contradicts streamed prefix" => {
            "completed native Responses reasoning contradicts streamed prefix"
        }
        "completed output changed a streamed or finalized field" => {
            "completed output changed a streamed or finalized field"
        }
        "completed output changed finalized native item" => {
            "completed output changed finalized native item"
        }
        "completed response contains an unfinished output item" => {
            "completed response contains an unfinished output item"
        }
        "completed response contains failure details" => {
            "completed response contains failure details"
        }
        "completed response lacks complete output array" => {
            "completed response lacks complete output array"
        }
        "completed response lacks id" => "completed response lacks id",
        "completed response lacks output array" => "completed response lacks output array",
        "completed text contradicts output_text.done" => {
            "completed text contradicts output_text.done"
        }
        "completed text contradicts streamed prefix" => {
            "completed text contradicts streamed prefix"
        }
        "completed text is not text" => "completed text is not text",
        "completed tool arguments contradict a closed argument object" => {
            "completed tool arguments contradict a closed argument object"
        }
        "completed tool arguments contradict arguments.done" => {
            "completed tool arguments contradict arguments.done"
        }
        "completed tool arguments contradict streamed prefix" => {
            "completed tool arguments contradict streamed prefix"
        }
        "contradictory native Responses summary finalization" => {
            "contradictory native Responses summary finalization"
        }
        "contradictory native Responses text finalization" => {
            "contradictory native Responses text finalization"
        }
        "duplicate Responses call identity" => "duplicate Responses call identity",
        "duplicate Responses item identity" => "duplicate Responses item identity",
        "duplicate function arguments done" => "duplicate function arguments done",
        "duplicate native Responses reasoning finalization" => {
            "duplicate native Responses reasoning finalization"
        }
        "duplicate output text done" => "duplicate output text done",
        "duplicate output_item.added index" => "duplicate output_item.added index",
        "duplicate output_item.done index" => "duplicate output_item.done index",
        "function arguments delta is not text" => "function arguments delta is not text",
        "invalid Responses content" => "invalid Responses content",
        "invalid Responses content part" => "invalid Responses content part",
        "invalid Responses event JSON" => "invalid Responses event JSON",
        "invalid Responses message role" => "invalid Responses message role",
        "invalid Responses metadata response identity" => {
            "invalid Responses metadata response identity"
        }
        "invalid encrypted reasoning state" => "invalid encrypted reasoning state",
        "invalid native Responses finalized reasoning" => {
            "invalid native Responses finalized reasoning"
        }
        "invalid native Responses reasoning delta" => "invalid native Responses reasoning delta",
        "malformed Responses call arguments" => "malformed Responses call arguments",
        "missing Responses call arguments" => "missing Responses call arguments",
        "missing Responses output" => "missing Responses output",
        "missing Responses reply identity" => "missing Responses reply identity",
        "missing reasoning summary" => "missing reasoning summary",
        "model service returned error" => "model service returned error",
        "model service returned response.failed" => "model service returned response.failed",
        "model service returned response.incomplete" => {
            "model service returned response.incomplete"
        }
        "native Responses event lacks tool item identity" => {
            "native Responses event lacks tool item identity"
        }
        "native Responses event lacks output item identity" => {
            "native Responses event lacks output item identity"
        }
        "native Responses item was reopened after completion" => {
            "native Responses item was reopened after completion"
        }
        "native Responses stream changed output item identity" => {
            "native Responses stream changed output item identity"
        }
        "native Responses stream contains an unfinished output item" => {
            "native Responses stream contains an unfinished output item"
        }
        "native Responses stream has a missing output index" => {
            "native Responses stream has a missing output index"
        }
        "nested Responses state is not normalized" => "nested Responses state is not normalized",
        "nested assistant state would discard ordered Responses facts" => {
            "nested assistant state would discard ordered Responses facts"
        }
        "output text delta is not text" => "output text delta is not text",
        "reasoning signatures cannot be preserved in Responses-Off" => {
            "reasoning signatures cannot be preserved in Responses-Off"
        }
        "reasoning state is unsupported in Responses-Off" => {
            "reasoning state is unsupported in Responses-Off"
        }
        "response has non-completed status" => "response has non-completed status",
        "streamed output item is missing from completed output" => {
            "streamed output item is missing from completed output"
        }
        "unsupported Responses annotations" => "unsupported Responses annotations",
        "unsupported Responses content part" => "unsupported Responses content part",
        "unsupported Responses event" => "unsupported Responses event",
        "unsupported Responses message phase" => "unsupported Responses message phase",
        "unsupported Responses output field" => "unsupported Responses output field",
        "unsupported Responses output item" => "unsupported Responses output item",
        "unsupported Responses probability metadata" => {
            "unsupported Responses probability metadata"
        }
        "unsupported Responses tool namespace" => "unsupported Responses tool namespace",
        "unsupported Responses-Off output item" => "unsupported Responses-Off output item",
        "unsupported native Responses content part" => "unsupported native Responses content part",
        "unsupported native Responses output item" => "unsupported native Responses output item",
        "unsupported native Responses summary part" => "unsupported native Responses summary part",
        "unsupported output item status" => "unsupported output item status",
        "validated output" => "validated output",
        "Call batch crossed a History boundary before all Outputs" => {
            "Call batch crossed a History boundary before all Outputs"
        }
        "History has unfinished Calls" => "History has unfinished Calls",
        "duplicate History Call identity" => "duplicate History Call identity",
        "duplicate provider identity within Call batch" => {
            "duplicate provider identity within Call batch"
        }
        "empty Call batch" => "empty Call batch",
        "invalid SDK SSE JSON" => "invalid SDK SSE JSON",
        "invalid UTF-8 in SSE event" => "invalid UTF-8 in SSE event",
        "invalid stored tool identity or arguments" => "invalid stored tool identity or arguments",
        "misplaced or duplicate compaction summary" => "misplaced or duplicate compaction summary",
        "native state on unsupported History entry" => "native state on unsupported History entry",
        "stored tool arguments are not JSON" => "stored tool arguments are not JSON",
        "target request exceeds bounded projection expansion" => {
            "target request exceeds bounded projection expansion"
        }
        "tool Output has no pending Call" => "tool Output has no pending Call",
        "unsupported native item" => "unsupported native item",
        _ => "unmapped_protocol_diagnostic",
    }
}

fn event_kind(value: &str) -> &str {
    match value {
        "response.completed" => "response.completed",
        "response.content_part.added" => "response.content_part.added",
        "response.content_part.done" => "response.content_part.done",
        "response.created" => "response.created",
        "response.failed" => "response.failed",
        "response.function_call_arguments.delta" => "response.function_call_arguments.delta",
        "response.function_call_arguments.done" => "response.function_call_arguments.done",
        "response.in_progress" => "response.in_progress",
        "response.incomplete" => "response.incomplete",
        "response.metadata" => "response.metadata",
        "response.output_item.added" => "response.output_item.added",
        "response.output_item.done" => "response.output_item.done",
        "response.output_text.delta" => "response.output_text.delta",
        "response.output_text.done" => "response.output_text.done",
        "response.queued" => "response.queued",
        "response.reasoning" => "response.reasoning",
        "response.reasoning_summary_part.added" => "response.reasoning_summary_part.added",
        "response.reasoning_summary_part.done" => "response.reasoning_summary_part.done",
        "response.reasoning_summary_text.delta" => "response.reasoning_summary_text.delta",
        "response.reasoning_summary_text.done" => "response.reasoning_summary_text.done",
        "response.reasoning_text.delta" => "response.reasoning_text.delta",
        "response.reasoning_text.done" => "response.reasoning_text.done",
        "error" => "error",
        _ => "unknown_event_type",
    }
}

fn event_shape(event: &Value) -> String {
    // Fixed field names only. Unknown keys and all values stay out of the log.
    [
        "response",
        "response_id",
        "output_index",
        "item",
        "item_id",
        "delta",
        "text",
        "part",
        "metadata",
        "error",
        "sequence_number",
    ]
    .iter()
    .map(|key| {
        let shape = match event.get(*key) {
            None => "absent",
            Some(Value::Null) => "null",
            Some(Value::Bool(_)) => "bool",
            Some(Value::Number(_)) => "number",
            Some(Value::String(_)) => "string",
            Some(Value::Array(_)) => "array",
            Some(Value::Object(_)) => "object",
        };
        format!("{key}={shape}")
    })
    .collect::<Vec<_>>()
    .join(" ")
}

pub(super) fn failure(stage: &'static str, diagnostic: &str, data: Option<&str>, sequence: u64) {
    let parsed = data.and_then(|data| serde_json::from_str::<Value>(data).ok());
    emit_failure(stage, diagnostic, parsed.as_ref(), sequence, None);
}

/// Non-natural model termination is not a structural parser failure.
pub(super) fn sample_failure(
    stage: &'static str,
    error: &super::ModelError,
    data: Option<&str>,
    sequence: u64,
) {
    let terminal_reason = match error.reason() {
        Some(super::ModelErrorReason::OutputLimitReached) => Some("output_limit_reached"),
        Some(super::ModelErrorReason::ModelRefusal) => Some("model_refusal"),
        Some(super::ModelErrorReason::ContextWindowExceeded) => Some("context_window_exceeded"),
        _ if error.diagnostic
            == "Responses stream ended incompletely without a recognized reason" =>
        {
            Some("unknown_incomplete_reason")
        }
        _ => None,
    };
    let parsed = data.and_then(|data| serde_json::from_str::<Value>(data).ok());
    emit_failure(
        stage,
        &error.diagnostic,
        parsed.as_ref(),
        sequence,
        terminal_reason,
    );
}

fn emit_failure(
    stage: &'static str,
    diagnostic: &str,
    event: Option<&Value>,
    sequence: u64,
    terminal_reason: Option<&'static str>,
) {
    let kind = event
        .and_then(|event| event["type"].as_str())
        .map(event_kind)
        .unwrap_or("missing_or_invalid_event_type");
    let response = event.and_then(|event| event.get("response"));
    let error = event
        .and_then(|event| event.get("error"))
        .filter(|error| error.is_object())
        .or_else(|| response.and_then(|response| response.get("error")));
    let status = match response.and_then(|response| response["status"].as_str()) {
        Some("completed") => "completed",
        Some("incomplete") => "incomplete",
        Some("failed") => "failed",
        None => "absent",
        _ => "unknown",
    };
    let incomplete =
        match response.and_then(|response| response["incomplete_details"]["reason"].as_str()) {
            Some("max_output_tokens") => "max_output_tokens",
            Some("content_filter") => "content_filter",
            Some("steered") => "steered",
            None => "absent",
            _ => "unknown",
        };
    let summary = format!(
        "status={status} incomplete={incomplete} {}",
        service_error_shape(error.unwrap_or(&Value::Null))
    );
    let event_name = if terminal_reason.is_some() {
        "responses_terminal"
    } else if matches!(kind, "response.failed" | "response.incomplete" | "error") {
        "responses_service_failure"
    } else {
        "responses_protocol_failure"
    };
    tracing::warn!(
        event = event_name,
        stage,
        reason = terminal_reason.unwrap_or_else(|| code(diagnostic)),
        kind,
        result = summary.as_str(),
        sequence
    );
    let shape = event.map(event_shape).unwrap_or_else(|| "unparsed".into());
    tracing::debug!(
        event = "responses_failure_details",
        stage,
        kind,
        result = shape.as_str(),
        sequence,
        max_output_tokens = response.and_then(|response| response["max_output_tokens"].as_u64()),
        output_tokens = response.and_then(|response| response["usage"]["output_tokens"].as_u64()),
        reasoning_tokens = response.and_then(|response| response["usage"]["output_tokens_details"]
            ["reasoning_tokens"]
            .as_u64())
    );
}

fn error_identifier(value: Option<&Value>) -> &str {
    match value {
        None | Some(Value::Null) => "absent",
        Some(Value::String(text))
            if !text.is_empty()
                && text.len() <= 64
                && text.bytes().all(|b| {
                    b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-' | b'.')
                }) =>
        {
            match text.as_str() {
                "server_error" => "server_error",
                "internal_error" => "internal_error",
                "invalid_request_error" => "invalid_request_error",
                "rate_limit_exceeded" => "rate_limit_exceeded",
                "insufficient_quota" => "insufficient_quota",
                "context_length_exceeded" => "context_length_exceeded",
                "unsupported_value" => "unsupported_value",
                "unsupported_parameter" => "unsupported_parameter",
                "invalid_api_key" => "invalid_api_key",
                "authentication_error" => "authentication_error",
                "permission_denied" => "permission_denied",
                "model_not_found" => "model_not_found",
                "subscription_sharing_usage_limit_exceeded" => {
                    "subscription_sharing_usage_limit_exceeded"
                }
                "subscription_sharing_usage_unavailable" => {
                    "subscription_sharing_usage_unavailable"
                }
                "subscription_sharing_user_not_eligible" => {
                    "subscription_sharing_user_not_eligible"
                }
                "subscription_sharing_unsupported_capability" => {
                    "subscription_sharing_unsupported_capability"
                }
                "subscription_sharing_route_not_supported" => {
                    "subscription_sharing_route_not_supported"
                }
                "usage_unavailable" => "usage_unavailable",
                "user_not_eligible" => "user_not_eligible",
                "unsupported_capability" => "unsupported_capability",
                "route_not_supported" => "route_not_supported",
                _ => "unknown",
            }
        }
        _ => "invalid_or_oversized",
    }
}

fn service_error_shape(error: &Value) -> String {
    format!(
        "code={} type={}",
        error_identifier(error.get("code")),
        error_identifier(error.get("type"))
    )
}

pub(super) fn service_failure(event: &Value, sequence: u64) {
    emit_failure(
        "stream_event",
        "model service returned error",
        Some(event),
        sequence,
        None,
    );
}

pub(super) fn request(body: &Value) {
    if !tracing::enabled!(tracing::Level::DEBUG) {
        return;
    }
    let mut counts = [0usize; 9];
    for item in body["input"].as_array().into_iter().flatten() {
        let index = match item["type"].as_str() {
            Some("reasoning") => 4,
            Some("function_call") => 5,
            Some("function_call_output") => 6,
            None | Some("message") => match item["role"].as_str() {
                Some("user") => 0,
                Some("assistant") => 1,
                Some("developer") => 2,
                Some("system") => 3,
                _ => 7,
            },
            _ => 7,
        };
        counts[index] += 1;
        if item.get("id").is_some() {
            counts[8] += 1;
        }
    }
    let summary = format!(
        "user={} assistant={} developer={} system={} reasoning={} calls={} outputs={} other={} with_id={}",
        counts[0],
        counts[1],
        counts[2],
        counts[3],
        counts[4],
        counts[5],
        counts[6],
        counts[7],
        counts[8]
    );
    tracing::debug!(
        event = "responses_request_shape",
        stage = "send",
        kind = summary.as_str(),
        count = body["input"].as_array().map_or(0, Vec::len) as u64,
        max_output_tokens = body["max_output_tokens"].as_u64()
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn service_error_codes_are_bounded_and_never_include_error_messages() {
        let summary = service_error_shape(
            &serde_json::json!({"code":"server_error", "type":"internal_error", "message":"PRIVATE", "param":"PRIVATE", "unknown":"PRIVATE"}),
        );
        assert_eq!(summary, "code=server_error type=internal_error");
        for value in [
            serde_json::json!("private\nmessage"),
            serde_json::json!("https://private"),
            serde_json::json!("x".repeat(65)),
            serde_json::json!({"secret":"PRIVATE"}),
            serde_json::json!(123),
        ] {
            assert_eq!(error_identifier(Some(&value)), "invalid_or_oversized");
        }
        assert_eq!(
            service_error_shape(&serde_json::json!({})),
            "code=absent type=absent"
        );
        assert_eq!(
            service_error_shape(
                &serde_json::json!({"code":"private_secret", "type":"private_secret"})
            ),
            "code=unknown type=unknown"
        );
        let limit = serde_json::json!("x".repeat(64));
        assert!(service_error_shape(&serde_json::json!({"code":limit, "type":limit})).len() < 160);
    }
    #[test]
    fn diagnostics_only_accept_exact_static_labels() {
        assert_eq!(
            code("unsupported Responses event"),
            "unsupported Responses event"
        );
        assert_eq!(
            code("Responses message role is invalid SECRET"),
            "unmapped_protocol_diagnostic"
        );
        assert_eq!(code("secret response text"), "unmapped_protocol_diagnostic");
        assert_eq!(
            code("completed output changed finalized native item: encrypted_content"),
            "completed output changed finalized native item: encrypted_content"
        );
        assert_eq!(
            code("completed output changed finalized native item: private_field"),
            "unmapped_protocol_diagnostic"
        );
        assert_eq!(event_kind("response.metadata"), "response.metadata");
        assert_eq!(event_kind("response.new_event"), "unknown_event_type");
        for value in [
            "",
            "response..bad",
            "response.secret\ntext",
            "https://private",
            "{\"secret\":1}",
            &"x".repeat(97),
        ] {
            assert_eq!(event_kind(value), "unknown_event_type");
        }
    }

    #[test]
    fn event_shape_preserves_types_without_provider_values_or_unknown_keys() {
        let shape = event_shape(&serde_json::json!({
            "response_id":"SECRET", "item":{"text":"SECRET"},
            "delta":"SECRET", "private_SECRET":"SECRET", "metadata":null,
            "output_index":123
        }));
        assert!(shape.contains("response_id=string"));
        assert!(shape.contains("item=object"));
        assert!(shape.contains("metadata=null"));
        assert!(shape.contains("output_index=number"));
        assert!(!shape.contains("SECRET"));
        assert!(!shape.contains("123"));
        assert!(shape.len() <= 256);
    }
}
