//! Explicit offline admission/replay seam. Existing production backends do not use this path.
use crate::{
    AssistantState, HistoryEntry, ModelError, ModelErrorKind, ModelErrorReason, ModelResponse,
    ProviderCallId, ResponsesReplayScope, ResponsesReplyState, ToolCallBatch, ToolCallIntent,
};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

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

/// Replays accepted native items and actual tool Outputs in causal History order.
/// Scope must be supplied by the caller; ciphertext is never interpreted here.
pub fn replay_responses_history(
    scope: &ResponsesReplayScope,
    history: &[HistoryEntry],
) -> Result<Vec<Value>, ModelError> {
    let mut output = Vec::new();
    let mut calls = HashMap::new();
    let mut call_ids = HashSet::new();
    for entry in history {
        if !calls.is_empty() && !matches!(entry, HistoryEntry::FunctionCallOutput(_)) {
            return Err(invalid(
                "Responses Call batch crossed a History boundary before all Outputs",
            ));
        }
        if let Some(state) = entry.assistant_state() {
            state.validate_responses_fields().map_err(invalid)?;
            if state.reasoning.is_some() {
                return Err(rejected(
                    "Chat reasoning cannot be replayed as Responses state",
                ));
            }
            if let Some(saved) = &state.responses {
                if saved.scope() != scope {
                    return Err(rejected(
                        "Responses replay scope differs; use the original connection and model or a new Thread",
                    ));
                }
                match entry {
                    HistoryEntry::FunctionCallBatch(batch) => saved
                        .validate_calls(batch.calls().iter().map(|call| {
                            (
                                call.provider_call_id().as_str(),
                                call.tool_name(),
                                call.arguments(),
                            )
                        }))
                        .map_err(invalid)?,
                    HistoryEntry::AssistantMessageWithState { content, .. } => {
                        saved.validate_final(content).map_err(invalid)?
                    }
                    _ => {
                        return Err(invalid(
                            "Responses state is attached to an invalid History entry",
                        ));
                    }
                }
                output.extend_from_slice(saved.output());
            }
        }
        match entry {
            HistoryEntry::CompactionSummary(content) => {
                output.push(json!({"role":"developer","content":content}))
            }
            HistoryEntry::UserMessage(content) => {
                output.push(json!({"role":"user","content":content}))
            }
            HistoryEntry::AssistantMessage(content) => {
                output.push(json!({"role":"assistant","content":content}))
            }
            HistoryEntry::AssistantMessageWithState { content, state }
                if state.responses.is_none() =>
            {
                output.push(json!({"role":"assistant","content":content}))
            }
            HistoryEntry::FunctionCallBatch(batch) => {
                if batch.assistant_state().responses.is_none() {
                    return Err(rejected(
                        "tool batch lacks ordered Responses state; cannot fabricate it",
                    ));
                }
                for call in batch.calls() {
                    if !call_ids.insert(call.id()) {
                        return Err(invalid("duplicate Responses History Call identity"));
                    }
                    calls.insert(call.id(), call.provider_call_id().as_str());
                }
            }
            HistoryEntry::FunctionCallOutput(result) => {
                let id = calls
                    .remove(&result.call_id())
                    .ok_or_else(|| invalid("tool Output has no pending Responses Call"))?;
                output.push(
                    json!({"type":"function_call_output","call_id":id,"output":result.content()}),
                );
            }
            _ => {}
        }
    }
    if !calls.is_empty() {
        return Err(invalid("Responses History has unfinished Calls"));
    }
    Ok(output)
}
fn invalid(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        message,
    )
}
fn rejected(message: &'static str) -> ModelError {
    ModelError::new(ModelErrorKind::RequestRejected, message)
}
