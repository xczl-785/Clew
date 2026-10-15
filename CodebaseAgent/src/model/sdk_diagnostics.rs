//! Narrow failure-only diagnostics for fixed-provider sampling. Never persist raw errors.
use super::{ModelError, ModelProtocol, production::SdkProvider};
use serde_json::{Value, json};
use std::{
    io::Write,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

static WRITE_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Debug)]
pub(super) enum Stage {
    History,
    Request,
    Send,
    Response,
}

pub(super) fn record(
    provider: SdkProvider,
    protocol: ModelProtocol,
    stage: Stage,
    error: &ModelError,
) {
    // Best effort: no panic, retry, alternate path or change to the model result.
    let Ok(_guard) = WRITE_LOCK.lock() else {
        return;
    };
    let directory = std::env::temp_dir()
        .join("CodebaseAgent")
        .join("diagnostics");
    let result = (|| -> std::io::Result<()> {
        std::fs::create_dir_all(&directory)?;
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join("model-failures.jsonl"))?;
        let mut line = entry(provider, protocol, stage, error).to_string();
        line.push('\n');
        file.write_all(line.as_bytes())
    })();
    let _ = result;
}

fn entry(
    provider: SdkProvider,
    protocol: ModelProtocol,
    stage: Stage,
    error: &ModelError,
) -> Value {
    json!({
        "schema": 1,
        "unix_time_ms": SystemTime::now().duration_since(UNIX_EPOCH).ok().map(|d| d.as_millis()),
        "provider": format!("{provider:?}"),
        "protocol": format!("{protocol:?}"),
        "stage": format!("{stage:?}"),
        "kind": format!("{:?}", error.kind),
        "reason": error.reason.map(|reason| format!("{reason:?}")),
        "code": code(&error.diagnostic),
        "facts": error.facts.map(|facts| format!("{facts:?}")),
    })
}

// Exact equality only. Unknown or dynamically formatted diagnostics never reach disk.
fn code(diagnostic: &str) -> &'static str {
    match diagnostic {
        "unsupported history content" => "unsupported_history_content",
        "invalid UTF-8 in SSE event" => "invalid_utf_8_in_sse_event",
        "invalid SDK SSE JSON" => "invalid_sdk_sse_json",
        "model service returned an in-stream error" => "model_service_returned_an_in_stream_error",
        "SSE event lacks choices array" => "sse_event_lacks_choices_array",
        "multiple response choices are unsupported" => "multiple_response_choices_are_unsupported",
        "response choice arrived after finish_reason" => {
            "response_choice_arrived_after_finish_reason"
        }
        "SSE response choice index must be zero" => "sse_response_choice_index_must_be_zero",
        "SDK finish_reason is not text" => "sdk_finish_reason_is_not_text",
        "SDK response has unsupported terminal reason" => {
            "sdk_response_has_unsupported_terminal_reason"
        }
        "SSE choice lacks delta object" => "sse_choice_lacks_delta_object",
        "SDK response role is not assistant" => "sdk_response_role_is_not_assistant",
        "SDK refusal or legacy function_call is unsupported" => {
            "sdk_refusal_or_legacy_function_call_is_unsupported"
        }
        "SSE content is not text" => "sse_content_is_not_text",
        "SSE reasoning_content is not plaintext" => "sse_reasoning_content_is_not_plaintext",
        "unsupported opaque reasoning state" => "unsupported_opaque_reasoning_state",
        "tool_calls is not an array" => "tool_calls_is_not_an_array",
        "unsupported streamed tool call type" => "unsupported_streamed_tool_call_type",
        "tool call lacks stream index" => "tool_call_lacks_stream_index",
        "tool call id is not text" => "tool_call_id_is_not_text",
        "tool call stream index changed identity" => "tool_call_stream_index_changed_identity",
        "tool function delta is not an object" => "tool_function_delta_is_not_an_object",
        "tool name is not text" => "tool_name_is_not_text",
        "tool stream index changed function" => "tool_stream_index_changed_function",
        "tool arguments delta is not text" => "tool_arguments_delta_is_not_text",
        "SDK stream has incomplete tool indexes or types" => {
            "sdk_stream_has_incomplete_tool_indexes_or_types"
        }
        "custom reasoning_content requires a declared dialect" => {
            "custom_reasoning_content_requires_a_declared_dialect"
        }
        "SDK requires exactly one complete choice" => "sdk_requires_exactly_one_complete_choice",
        "SDK lacks assistant message" => "sdk_lacks_assistant_message",
        "SDK reasoning/refusal state is unsupported" => {
            "sdk_reasoning_refusal_state_is_unsupported"
        }
        "SDK content is not text" => "sdk_content_is_not_text",
        "SDK tool_calls is not an array" => "sdk_tool_calls_is_not_an_array",
        "SDK unknown tool type" => "sdk_unknown_tool_type",
        "SDK tool lacks identity" => "sdk_tool_lacks_identity",
        "SDK tool lacks function name" => "sdk_tool_lacks_function_name",
        "SDK tool arguments are not encoded JSON" => "sdk_tool_arguments_are_not_encoded_json",
        "SDK terminal reason disagrees with tool batch" => {
            "sdk_terminal_reason_disagrees_with_tool_batch"
        }
        "SDK legacy function_call is unsupported" => "sdk_legacy_function_call_is_unsupported",
        "SDK reasoning_content is not plaintext" => "sdk_reasoning_content_is_not_plaintext",
        "this backend cannot replay ordered Responses state; use an explicitly compatible backend or a new Thread" => {
            "this_backend_cannot_replay_ordered_responses_state_use_an_explicitly_compatible_backend_or_a_new_thread"
        }
        "saved reasoning dialect is incompatible; select a compatible Chat model or start a new Thread" => {
            "saved_reasoning_dialect_is_incompatible_select_a_compatible_chat_model_or_start_a_new_thread"
        }
        "old assistant history lacks reasoning; cannot fabricate it, start a new Thread before enabling thinking" => {
            "old_assistant_history_lacks_reasoning_cannot_fabricate_it_start_a_new_thread_before_enabling_thinking"
        }
        "this backend cannot accept ordered Responses state" => {
            "this_backend_cannot_accept_ordered_responses_state"
        }
        "received undeclared custom reasoning state" => {
            "received_undeclared_custom_reasoning_state"
        }
        "reasoning field required for continuation is missing; no assistant/tool batch accepted" => {
            "reasoning_required_for_continuation_missing"
        }
        "model stream ended without [DONE]" => "model_stream_ended_without_done",
        "model stream returned [DONE] without finish_reason" => {
            "model_stream_returned_done_without_finish_reason"
        }
        "SDK response has no supported successful terminal reason" => {
            "sdk_response_has_no_supported_successful_terminal_reason"
        }
        "model returned neither final text nor a tool call" => {
            "model_returned_neither_final_text_nor_a_tool_call"
        }
        "model returned an incomplete tool identity" => {
            "model_returned_an_incomplete_tool_identity"
        }
        "fixed provider request failed" => "fixed_provider_request_failed",
        "Chat conversion cannot replay ordered Responses state" => {
            "chat_conversion_cannot_replay_ordered_responses_state"
        }
        "model history contains more than one compaction summary" => {
            "model_history_contains_more_than_one_compaction_summary"
        }
        "tool output has no provider call identity" => "tool_output_has_no_provider_call_identity",
        "sdk_delta_role_null_before_assistant" => "sdk_delta_role_null_before_assistant",
        "sdk_delta_role_null_after_assistant" => "sdk_delta_role_null_after_assistant",
        "sdk_delta_role_empty_before_assistant" => "sdk_delta_role_empty_before_assistant",
        "sdk_delta_role_empty_after_assistant" => "sdk_delta_role_empty_after_assistant",
        "sdk_delta_role_non_string_before_assistant" => {
            "sdk_delta_role_non_string_before_assistant"
        }
        "sdk_delta_role_non_string_after_assistant" => "sdk_delta_role_non_string_after_assistant",
        "sdk_delta_role_unexpected_before_assistant" => {
            "sdk_delta_role_unexpected_before_assistant"
        }
        "sdk_delta_role_unexpected_after_assistant" => "sdk_delta_role_unexpected_after_assistant",
        "sdk_complete_role_missing" => "sdk_complete_role_missing",
        "sdk_complete_role_invalid" => "sdk_complete_role_invalid",
        _ => "unmapped_diagnostic",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_or_extended_diagnostics_never_leak() {
        for diagnostic in [
            "secret key/body/reasoning",
            "SDK response role is not assistant: secret",
        ] {
            let error = ModelError::new(super::super::ModelErrorKind::InvalidResponse, diagnostic);
            let row = entry(
                SdkProvider::MimoTokenPlan,
                ModelProtocol::ChatCompletions,
                Stage::Response,
                &error,
            );
            assert_eq!(row["code"], "unmapped_diagnostic");
            assert!(!row.to_string().contains("secret"));
        }
    }
    #[test]
    fn reasoning_and_terminal_rejections_remain_distinct() {
        assert_eq!(
            code(
                "reasoning field required for continuation is missing; no assistant/tool batch accepted"
            ),
            "reasoning_required_for_continuation_missing"
        );
        assert_ne!(
            code("model stream ended without [DONE]"),
            code("model stream returned [DONE] without finish_reason")
        );
        assert_ne!(
            code(
                "old assistant history lacks reasoning; cannot fabricate it, start a new Thread before enabling thinking"
            ),
            "unmapped_diagnostic"
        );
    }
}
