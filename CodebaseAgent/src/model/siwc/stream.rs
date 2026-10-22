//! Thin bridge from the independent protocol session to application History facts.
use super::{ModelError, ModelErrorKind, ModelErrorReason, ModelSample, ResponsesReplayScope};
use serde_json::Value;

pub(super) struct Stream {
    scope: ResponsesReplayScope,
    session: responses_protocol::Session,
    sequence: u64,
}
impl Stream {
    pub(super) fn new(scope: ResponsesReplayScope) -> Self {
        let session = responses_protocol::Session::new(responses_protocol::Mode::Native);
        Self {
            scope,
            session,
            sequence: 0,
        }
    }
    pub(super) fn push(&mut self, data: &str) -> Result<Option<ModelSample>, ModelError> {
        self.sequence += 1;
        if let Ok(event) = serde_json::from_str::<Value>(data)
            && matches!(
                event["type"].as_str(),
                Some("response.failed" | "response.incomplete" | "error")
            )
            && let Some(error) = super::structured_failure(&event)
        {
            return Err(error);
        }
        let Some(response) = self.session.push(data).map_err(|error| {
            let error = protocol_error(error);
            super::diagnostics::failure(
                "stream_event",
                &error.diagnostic,
                Some(data),
                self.sequence,
            );
            error
        })?
        else {
            return Ok(None);
        };
        let usage = response.get("usage").and_then(|usage| {
            Some(super::super::TokenUsage::new(
                usage["input_tokens"].as_u64()?,
                usage["output_tokens"].as_u64().unwrap_or(0),
            ))
        });
        let reply = super::super::accept_responses_reply(self.scope.clone(), response)
            .inspect_err(|error| {
                super::diagnostics::failure(
                    "final_admission",
                    &error.diagnostic,
                    Some(data),
                    self.sequence,
                );
            })?;
        Ok(Some(ModelSample::new(reply, usage)))
    }
    pub(super) fn content_preview(&self) -> responses_protocol::ContentPreview {
        self.session.content_preview()
    }
    pub(super) fn process_preview(&self) -> Vec<responses_protocol::ProcessPreview> {
        self.session.process_preview()
    }
    pub(super) fn finish(&self) -> Result<(), ModelError> {
        self.session.finish().map_err(|error| {
            let error = protocol_error(error);
            super::diagnostics::failure("stream_finish", &error.diagnostic, None, self.sequence);
            error
        })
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn metadata_after_text_preview_allows_final_delivery() {
        use serde_json::json;
        let mut stream = Stream::new(ResponsesReplayScope {
            connection: "fixture".into(),
            endpoint: "https://fixture.invalid".into(),
            model: "m".into(),
        });
        for event in [
            json!({"type":"response.created","response":{"id":"reply"}}),
            json!({"type":"response.output_item.added","output_index":0,"item":{"type":"message","id":"msg","role":"assistant","phase":"final_answer","content":[]}}),
            json!({"type":"response.output_text.delta","output_index":0,"item_id":"msg","content_index":0,"delta":"answer"}),
            json!({"type":"response.metadata","response_id":"reply","metadata":{"display_hint":"private-metadata"}}),
        ] {
            assert!(stream.push(&event.to_string()).unwrap().is_none());
        }
        assert_eq!(
            stream.content_preview(),
            responses_protocol::ContentPreview::Text("answer".into())
        );
        assert!(stream.finish().is_err());
        let item = json!({"type":"message","id":"msg","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]});
        assert!(stream.push(&json!({"type":"response.output_item.done","output_index":0,"item":item.clone()}).to_string()).unwrap().is_none());
        assert!(stream.push(&json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[item]}}).to_string()).unwrap().is_some());
        assert!(stream.finish().is_ok());
    }
}
