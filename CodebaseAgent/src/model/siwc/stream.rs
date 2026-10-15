//! Thin bridge from the independent protocol session to application History facts.
use super::{ModelError, ModelErrorKind, ModelErrorReason, ModelSample, ResponsesReplayScope};
use serde_json::Value;

pub(super) struct Stream {
    scope: ResponsesReplayScope,
    session: responses_protocol::Session,
}
impl Stream {
    pub(super) fn new(scope: ResponsesReplayScope) -> Self {
        let session = responses_protocol::Session::new(responses_protocol::Mode::Native);
        Self { scope, session }
    }
    pub(super) fn push(&mut self, data: &str) -> Result<Option<ModelSample>, ModelError> {
        if let Ok(event) = serde_json::from_str::<Value>(data)
            && matches!(
                event["type"].as_str(),
                Some("response.failed" | "response.incomplete" | "error")
            )
            && let Some(error) = super::structured_failure(&event)
        {
            return Err(error);
        }
        let Some(response) = self.session.push(data).map_err(protocol_error)? else {
            return Ok(None);
        };
        let usage = response.get("usage").and_then(|usage| {
            Some(super::super::TokenUsage::new(
                usage["input_tokens"].as_u64()?,
                usage["output_tokens"].as_u64().unwrap_or(0),
            ))
        });
        let reply = super::super::accept_responses_reply(self.scope.clone(), response)?;
        Ok(Some(ModelSample::new(reply, usage)))
    }
    pub(super) fn content_preview(&self) -> responses_protocol::ContentPreview {
        self.session.content_preview()
    }
    pub(super) fn finish(&self) -> Result<(), ModelError> {
        self.session.finish().map_err(protocol_error)
    }
}
fn protocol_error(error: responses_protocol::Error) -> ModelError {
    let (reason, diagnostic) = match error {
        responses_protocol::Error::MissingTerminal => (
            ModelErrorReason::MissingTerminalEvent,
            "SIWC stream ended without response.completed".to_owned(),
        ),
        responses_protocol::Error::Invalid(message) => {
            (ModelErrorReason::ProviderResponseParse, message)
        }
    };
    ModelError::with_reason(ModelErrorKind::InvalidResponse, reason, diagnostic)
}
