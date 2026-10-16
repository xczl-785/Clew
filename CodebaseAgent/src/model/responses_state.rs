//! Strict native response admission and read-only target request projection.
use crate::{
    AssistantState, HistoryEntry, ModelError, ModelErrorKind, ModelErrorReason, ModelResponse,
    ProviderCallId, ResponsesReplayScope, ResponsesReplyState, ToolCallBatch, ToolCallIntent,
};
use serde_json::Value;

pub fn accept_responses_reply(
    scope: ResponsesReplayScope,
    response: Value,
) -> Result<ModelResponse, ModelError> {
    if response["status"] != "completed"
        || response.get("error").is_some_and(|v| !v.is_null())
        || response
            .get("incomplete_details")
            .is_some_and(|v| !v.is_null())
    {
        return Err(invalid("Responses reply did not complete"));
    }
    let state = ResponsesReplyState::new(
        scope,
        response["id"]
            .as_str()
            .ok_or_else(|| invalid("missing Responses reply identity"))?
            .to_owned(),
        response["output"]
            .as_array()
            .ok_or_else(|| invalid("missing Responses output"))?
            .clone(),
    )
    .map_err(invalid)?;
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
        state.validate_final(&text).map_err(invalid)?;
        ModelResponse::FinalText(text)
    } else {
        ModelResponse::ToolCalls(
            ToolCallBatch::new(calls).map_err(|_| invalid("duplicate Responses call identity"))?,
        )
    };
    Ok(reply.with_state(AssistantState {
        responses: Some(state),
        ..AssistantState::default()
    }))
}

pub(crate) fn normalize_responses_reply(
    response: ModelResponse,
) -> Result<(ModelResponse, AssistantState), ModelError> {
    let mut cursor = &response;
    let mut depth = 0;
    let mut has_responses = false;
    while let ModelResponse::WithState { reply, state } = cursor {
        depth += 1;
        has_responses |= state.responses.is_some();
        cursor = reply;
    }
    if has_responses && depth > 1 {
        return Err(invalid(
            "nested assistant state would discard ordered Responses facts",
        ));
    }
    let (reply, state) = response.into_assistant_parts();
    state.validate_responses_fields().map_err(invalid)?;
    let Some(saved) = &state.responses else {
        return Ok((reply, state));
    };
    match &reply {
        ModelResponse::ToolCalls(batch) => {
            saved.validate_calls(batch.intents().iter().map(|call| {
                (
                    call.provider_call_id().as_str(),
                    call.tool_name(),
                    call.arguments(),
                )
            }))
        }
        ModelResponse::FinalText(text) => saved.validate_final(text),
        ModelResponse::WithState { .. } => Err("nested Responses state is not normalized"),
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
fn invalid(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        message,
    )
}
