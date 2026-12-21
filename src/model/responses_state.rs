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
    let state = ResponsesReplyState::from_provider(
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

pub(crate) fn normalize_assistant_reply(
    response: ModelResponse,
) -> Result<(ModelResponse, AssistantState), ModelError> {
    let mut cursor = &response;
    let mut depth = 0;
    let mut has_native = false;
    while let ModelResponse::WithState { reply, state } = cursor {
        depth += 1;
        has_native |=
            state.responses.is_some() || state.gemini.is_some() || state.anthropic.is_some();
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
fn invalid(message: &'static str) -> ModelError {
    ModelError::with_reason(
        ModelErrorKind::InvalidResponse,
        ModelErrorReason::ProviderResponseParse,
        message,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn native_projection_accepts_display_extensions_without_replaying_them() {
        let scope = ResponsesReplayScope {
            connection: "test".into(),
            endpoint: "https://example.invalid/responses".into(),
            model: "test".into(),
        };
        let response = json!({"id":"r","status":"completed","output":[
            {"type":"reasoning","id":"a","encrypted_content":"opaque","summary":[],"extra":42},
            {"type":"message","id":"b","role":"assistant","phase":"commentary",
             "content":[{"type":"output_text","text":"working"}]},
            {"type":"message","id":"c","role":"assistant","display":true,
             "content":[{"type":"output_text","text":"answer","future":true,
                         "annotations":[{"type":"url_citation"}],"logprobs":[{"token":"hidden"}]}]}
        ]});
        let (reply, state) = accept_responses_reply(scope.clone(), response)
            .unwrap()
            .into_assistant_parts();
        let ModelResponse::FinalText(content) = reply else {
            panic!("missing final answer")
        };
        assert_eq!(content, "answer");
        let history = [HistoryEntry::AssistantMessageWithState { content, state }];
        let replay = replay_responses_history(&scope, &history).unwrap();
        assert_eq!(
            replay[0],
            json!({"type":"reasoning","id":"a","encrypted_content":"opaque","summary":[]})
        );
        assert_eq!(replay[1]["phase"], "commentary");
        assert_eq!(
            replay[2],
            json!({"type":"message","id":"c","role":"assistant","content":[{"type":"output_text","text":"answer"}]})
        );
    }
}
