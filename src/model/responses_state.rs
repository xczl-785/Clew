//! Strict native response admission and read-only target request projection.
use crate::history::ReplyAdmissionError;
use crate::{
    AssistantState, HistoryEntry, ModelError, ModelErrorKind, ModelErrorReason, ModelResponse,
    ProviderCallId, ResponsesReplayScope, ResponsesReplyState, ToolCallBatch, ToolCallIntent,
};
use serde_json::Value;

pub fn accept_responses_reply(
    scope: ResponsesReplayScope,
    response: Value,
) -> Result<ModelResponse, ModelError> {
    let usage = super::responses::response_usage(&response);
    responses_protocol::validate_complete_response(responses_protocol::Mode::Native, &response)
        .map_err(|error| super::responses::protocol_error(error).with_usage(usage))?;
    admit_completed_response(scope, response).map_err(|error| error.with_usage(usage))
}

/// Streaming adapters have already reconciled and checked the complete batch.
pub(super) fn admit_completed_response(
    scope: ResponsesReplayScope,
    response: Value,
) -> Result<ModelResponse, ModelError> {
    let response_id = response["id"]
        .as_str()
        .filter(|id| !id.trim().is_empty())
        .ok_or_else(|| invalid("missing Responses reply identity"))?;
    let output = response["output"]
        .as_array()
        .ok_or_else(|| invalid("missing Responses output"))?;
    if output.is_empty() {
        return Err(empty_response());
    }
    let state = ResponsesReplyState::admit(scope, response_id.to_owned(), output.clone()).map_err(
        |error| {
            let reason = match error {
                ReplyAdmissionError::Invalid(_) => ModelErrorReason::ProviderResponseParse,
                ReplyAdmissionError::IncompleteToolIdentity => {
                    ModelErrorReason::IncompleteToolIdentity
                }
                ReplyAdmissionError::MalformedToolArguments(_) => {
                    ModelErrorReason::MalformedToolArguments
                }
                ReplyAdmissionError::DuplicateToolCallId(_) => {
                    ModelErrorReason::DuplicateToolCallId
                }
            };
            ModelError::with_reason(ModelErrorKind::InvalidResponse, reason, error.diagnostic())
        },
    )?;
    let calls: Vec<_> = state
        .calls()
        .map(|item| {
            ToolCallIntent::new(
                ProviderCallId::new(item["call_id"].as_str().unwrap()),
                item["name"].as_str().unwrap(),
                item["arguments"].as_str().unwrap(),
            )
        })
        .collect();
    let reply = if calls.is_empty() {
        let text = state.text();
        if text.trim().is_empty() {
            return Err(empty_response());
        }
        state.validate_final(&text).map_err(invalid)?;
        ModelResponse::FinalText(text)
    } else {
        ModelResponse::ToolCalls(ToolCallBatch::new(calls).map_err(|_| {
            ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::DuplicateToolCallId,
                "duplicate Responses call identity",
            )
        })?)
    };
    Ok(reply.with_state(AssistantState {
        responses: Some(state),
        ..AssistantState::default()
    }))
}

pub(crate) fn normalize_assistant_reply(
    response: ModelResponse,
) -> Result<(ModelResponse, AssistantState), ModelError> {
    let mut cursor = &response;
    let mut depth = 0;
    let mut has_native = false;
    while let ModelResponse::WithState { reply, state } = cursor {
        depth += 1;
        has_native |= state.responses.is_some()
            || state.gemini.is_some()
            || state.anthropic.is_some()
            || state.chat.is_some();
        cursor = reply;
    }
    if has_native && depth > 1 {
        return Err(invalid(
            "nested assistant state would discard ordered provider facts",
        ));
    }
    let (reply, state) = response.into_assistant_parts();
    match &reply {
        ModelResponse::ToolCalls(batch) => {
            state.validate_calls(batch.intents().iter().map(|call| {
                (
                    call.provider_call_id().as_str(),
                    call.tool_name(),
                    call.arguments(),
                )
            }))
        }
        ModelResponse::FinalText(text) => state.validate_final(text),
        ModelResponse::WithState { .. } => Err("nested assistant state is not normalized"),
    }
    .map_err(invalid)?;
    Ok((reply, state))
}

/// Builds a target request, reusing compatible native segments without changing History.
pub fn replay_responses_history(
    scope: &ResponsesReplayScope,
    history: &[HistoryEntry],
) -> Result<Vec<Value>, ModelError> {
    super::history_projection::responses_input(history, Some(scope))
}
fn empty_response() -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::EmptyResponse,
        "Responses reply contained neither final text nor tools",
    )
}
fn invalid(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        message,
    )
}
