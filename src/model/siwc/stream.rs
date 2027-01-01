//! Thin bridge from the independent protocol session to application History facts.
use super::{ModelError, ModelErrorKind, ModelErrorReason, ModelSample, ResponsesReplayScope};
use responses_protocol::ServiceFailure;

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
        let result = self.session.push(data);
        if matches!(
            &result,
            Err(responses_protocol::Error::ServiceFailure(_))
                | Err(responses_protocol::Error::Invalid(_))
        ) && let Ok(event) = responses_protocol::parse_wire_json(data)
            && matches!(
                event["type"].as_str(),
                Some("response.failed" | "response.incomplete" | "error")
            )
        {
            let structured = super::structured_failure(&event).map(|error| {
                if error.kind() == ModelErrorKind::RateLimited {
                    ModelError::with_reason(
                        ModelErrorKind::RateLimited,
                        ModelErrorReason::ResponsesStreamRateLimit,
                        "SIWC stream was rate limited",
                    )
                } else {
                    error
                }
            });
            let service_error = event
                .get("error")
                .filter(|error| error.is_object())
                .or_else(|| {
                    event
                        .get("response")
                        .and_then(|response| response.get("error"))
                        .filter(|error| error.is_object())
                });
            if let Some(error) = structured {
                super::diagnostics::service_failure(&event, self.sequence);
                return Err(error.with_usage(
                    self.session
                        .terminal_usage()
                        .and_then(super::super::responses::usage_value),
                ));
            }
            if matches!(event["type"].as_str(), Some("error" | "response.failed"))
                && let Some(service_error) = service_error
            {
                let error = ServiceFailure::from_error_object(service_error)
                    .and_then(|failure| {
                        classify_stream_reason(failure, ModelErrorKind::Unavailable)
                    })
                    .unwrap_or_else(|| {
                        ModelError::new(
                            ModelErrorKind::Unavailable,
                            "SIWC model service returned an unclassified error",
                        )
                        .with_facts(super::super::ModelFailureFacts::SiwcServiceError)
                    });
                super::diagnostics::service_failure(&event, self.sequence);
                return Err(error.with_usage(
                    self.session
                        .terminal_usage()
                        .and_then(super::super::responses::usage_value),
                ));
            }
        }
        let Some(response) = result.map_err(|error| {
            let error = protocol_error(error).with_usage(
                self.session
                    .terminal_usage()
                    .and_then(super::super::responses::usage_value),
            );
            super::diagnostics::sample_failure("stream_event", &error, Some(data), self.sequence);
            error
        })?
        else {
            return Ok(None);
        };
        let input = response["usage"]["input_tokens"].as_u64();
        let usage = super::super::responses::response_usage(&response);
        let reply =
            super::super::responses_state::admit_completed_response(self.scope.clone(), response)
                .map_err(|error| error.with_usage(usage))
                .inspect_err(|error| {
                    super::diagnostics::sample_failure(
                        "final_admission",
                        error,
                        Some(data),
                        self.sequence,
                    );
                })?;
        Ok(Some(
            ModelSample::new(reply, usage).with_context_input(input),
        ))
    }
    pub(super) fn terminal_usage(&self) -> Option<super::super::TokenUsage> {
        self.session
            .terminal_usage()
            .and_then(super::super::responses::usage_value)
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
        responses_protocol::Error::InputOverflow => return ModelError::input_overflow(),
        responses_protocol::Error::Refusal
        | responses_protocol::Error::OutputLimitReached
        | responses_protocol::Error::ContextExhausted
        | responses_protocol::Error::IncompleteUnknown => {
            return super::super::responses::protocol_error(error);
        }
        responses_protocol::Error::DuplicateToolCallId => {
            return ModelError::with_reason(
                ModelErrorKind::InvalidResponse,
                ModelErrorReason::DuplicateToolCallId,
                "duplicate Responses call identity",
            );
        }
        responses_protocol::Error::MissingTerminal => (
            ModelErrorReason::MissingTerminalEvent,
            "SIWC stream ended without response.completed".to_owned(),
        ),
        responses_protocol::Error::Invalid(message) => {
            (ModelErrorReason::ProviderResponseParse, message)
        }
        responses_protocol::Error::IncompleteToolIdentity(message) => {
            (ModelErrorReason::IncompleteToolIdentity, message.to_owned())
        }
        responses_protocol::Error::MalformedToolArguments(message) => {
            (ModelErrorReason::MalformedToolArguments, message.to_owned())
        }
        responses_protocol::Error::ServiceFailure(failure) => {
            if let Some(error) = classify_stream_reason(failure, ModelErrorKind::InvalidResponse) {
                return error;
            }
            (
                ModelErrorReason::ProviderResponseParse,
                "SIWC stream returned an unsupported service failure".to_owned(),
            )
        }
    };
    ModelError::with_reason(ModelErrorKind::InvalidResponse, reason, diagnostic)
}

// This is a presentation refinement only. SIWC-specific service codes
// above continue to own retry policy; the shared protocol parser does not.
fn classify_stream_reason(failure: ServiceFailure, kind: ModelErrorKind) -> Option<ModelError> {
    let (reason, diagnostic) = match failure {
        ServiceFailure::QuotaExhausted => (
            ModelErrorReason::ProviderQuotaExhausted,
            "SIWC model service quota is exhausted",
        ),
        ServiceFailure::RateLimited => (
            ModelErrorReason::ResponsesStreamRateLimit,
            "SIWC stream was rate limited",
        ),
        ServiceFailure::Authentication | ServiceFailure::Unknown => return None,
    };
    Some(ModelError::with_reason(kind, reason, diagnostic))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unclassified_service_error_is_not_a_protocol_failure_or_automatic_retry() {
        for event in [
            serde_json::json!({"type":"error","error":{"code":"server_error","type":"server_error","message":"PRIVATE"},"sequence_number":4}),
            serde_json::json!({"type":"response.failed","response":{"error":{"code":"new_error","message":"PRIVATE"}}}),
            serde_json::json!({"type":"error","error":{}}),
        ] {
            let mut stream = Stream::new(ResponsesReplayScope {
                connection: "fixture".into(),
                endpoint: "https://fixture.invalid".into(),
                model: "m".into(),
            });
            let error = stream.push(&event.to_string()).unwrap_err();
            assert_eq!(error.kind(), ModelErrorKind::Unavailable);
            assert_eq!(error.reason(), None);
            assert_eq!(
                error.facts(),
                Some(super::super::super::ModelFailureFacts::SiwcServiceError)
            );
            assert!(!error.is_retryable());
            assert!(!format!("{error:?}").contains("PRIVATE"));
        }
    }

    #[test]
    fn classified_service_errors_keep_their_existing_behavior() {
        for (code, kind, retryable) in [
            ("rate_limit_exceeded", ModelErrorKind::RateLimited, true),
            ("usage_unavailable", ModelErrorKind::Unavailable, true),
            (
                "subscription_sharing_usage_limit_exceeded",
                ModelErrorKind::RequestRejected,
                false,
            ),
        ] {
            let mut stream = Stream::new(ResponsesReplayScope {
                connection: "fixture".into(),
                endpoint: "https://fixture.invalid".into(),
                model: "m".into(),
            });
            let error = stream
                .push(&serde_json::json!({"type":"error","error":{"code":code}}).to_string())
                .unwrap_err();
            assert_eq!(error.kind(), kind);
            assert_eq!(error.is_retryable(), retryable);
        }
    }

    #[test]
    fn malformed_error_remains_failure_but_unknown_event_is_not_terminal() {
        let mut stream = Stream::new(ResponsesReplayScope {
            connection: "fixture".into(),
            endpoint: "https://fixture.invalid".into(),
            model: "m".into(),
        });
        assert!(
            stream
                .push(r#"{"type":"response.unknown"}"#)
                .unwrap()
                .is_none()
        );
        assert!(stream.finish().is_err());
        let error = stream
            .push(r#"{"type":"error","error":"bad"}"#)
            .unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::InvalidResponse);
    }

    #[test]
    fn incomplete_refused_and_invalid_final_admission_keep_reported_usage() {
        use serde_json::json;
        let usage = json!({"input_tokens":42,"output_tokens":16384,"input_tokens_details":{"cached_tokens":11,"cache_write_tokens":2}});
        for (event, reason) in [
            (
                json!({"type":"response.incomplete","response":{"id":"r","status":"incomplete","incomplete_details":{"reason":"max_output_tokens"},"usage":usage}}),
                ModelErrorReason::OutputLimitReached,
            ),
            (
                json!({"type":"response.incomplete","response":{"id":"r","status":"incomplete","incomplete_details":{"reason":"model_context_window_exceeded"},"usage":usage}}),
                ModelErrorReason::ContextWindowExceeded,
            ),
            (
                json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"message","id":"m","role":"assistant","content":[{"type":"refusal","refusal":"private"}]}],"usage":usage}}),
                ModelErrorReason::ModelRefusal,
            ),
            (
                json!({"type":"response.completed","response":{"id":"r","status":"completed","output":[{"type":"function_call","call_id":"c","name":"read_file","arguments":"{}"}],"usage":usage}}),
                ModelErrorReason::IncompleteToolIdentity,
            ),
        ] {
            let mut stream = Stream::new(ResponsesReplayScope {
                connection: "fixture".into(),
                endpoint: "https://fixture.invalid".into(),
                model: "m".into(),
            });
            let error = stream.push(&event.to_string()).unwrap_err();
            assert_eq!(error.reason(), Some(reason));
            assert_eq!(
                error.can_compact_input(),
                reason == ModelErrorReason::ContextWindowExceeded
            );
            assert_eq!(
                error.usage().copied(),
                Some(super::super::super::TokenUsage::with_cached_and_write(
                    42,
                    Some(11),
                    Some(2),
                    16384
                ))
            );
            assert!(!error.is_retryable());
        }
    }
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

    #[test]
    fn completed_response_parses_reported_missing_zero_and_malformed_cache_details() {
        use serde_json::json;
        fn usage_for(usage: serde_json::Value) -> Option<super::super::super::TokenUsage> {
            let mut stream = Stream::new(ResponsesReplayScope {
                connection: "fixture".into(),
                endpoint: "https://fixture.invalid".into(),
                model: "m".into(),
            });
            let item = json!({"type":"message","id":"msg","role":"assistant","phase":"final_answer","content":[{"type":"output_text","text":"answer","annotations":[]}]});
            let sample = stream
                .push(
                    &json!({"type":"response.completed","response":{"id":"reply","status":"completed","output":[item],"usage":usage}})
                        .to_string(),
                )
                .unwrap()
                .expect("completed response");
            sample.into_parts().1
        }

        let present = usage_for(json!({
            "input_tokens": 100,
            "output_tokens": 5,
            "input_tokens_details": {"cached_tokens": 40, "cache_write_tokens": 10}
        }))
        .unwrap();
        assert_eq!(present.input_tokens(), 100);
        assert_eq!(present.cached_input_tokens(), Some(40));
        assert_eq!(present.cache_write_input_tokens(), Some(10));

        assert_eq!(
            usage_for(json!({"input_tokens": 100, "output_tokens": 5}))
                .unwrap()
                .cached_input_tokens(),
            None
        );
        assert_eq!(
            usage_for(json!({"input_tokens": 100, "output_tokens": 5}))
                .unwrap()
                .cache_write_input_tokens(),
            None
        );
        assert_eq!(
            usage_for(json!({
                "input_tokens": 100,
                "output_tokens": 5,
                "input_tokens_details": {"cached_tokens": 0, "cache_write_tokens": 0}
            }))
            .unwrap()
            .cached_input_tokens(),
            Some(0)
        );
        assert_eq!(
            usage_for(json!({
                "input_tokens": 100,
                "output_tokens": 5,
                "input_tokens_details": {"cached_tokens": 0, "cache_write_tokens": 0}
            }))
            .unwrap()
            .cache_write_input_tokens(),
            Some(0)
        );
        for malformed in [
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cached_tokens":null}}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cached_tokens":"40"}}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":null}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cache_write_tokens":null}}),
            json!({"input_tokens":100,"output_tokens":5,"input_tokens_details":{"cache_write_tokens":"10"}}),
        ] {
            let usage = usage_for(malformed).unwrap();
            assert_eq!(usage.cached_input_tokens(), None);
            assert_eq!(usage.cache_write_input_tokens(), None);
        }
    }
}
