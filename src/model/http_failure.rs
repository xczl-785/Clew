//! HTTP advice applies only to the transport response carrying it.
use super::{ModelError, ModelErrorKind};
use reqwest::header::{HeaderMap, RETRY_AFTER};
use serde_json::Value;
use std::time::{Duration, SystemTime};

fn minimum_wait(value: &str, now: SystemTime) -> Option<Duration> {
    let value = value.trim();
    if !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()) {
        return Some(Duration::from_secs(value.parse().unwrap_or(u64::MAX)));
    }
    let timestamp = chrono::DateTime::parse_from_rfc2822(value).ok()?;
    Some(
        SystemTime::from(timestamp)
            .duration_since(now)
            .unwrap_or_default(),
    )
}

impl ModelError {
    pub(super) fn with_retry_headers(mut self, headers: &HeaderMap) -> Self {
        if headers.get("x-should-retry").is_some_and(|h| h == "false") {
            if self.is_retryable() {
                self.kind = ModelErrorKind::RequestRejected;
                self.transient = false;
            }
            self.input_overflow = false;
        } else if self.is_retryable() {
            self.retry_after = headers
                .get(RETRY_AFTER)
                .and_then(|h| h.to_str().ok())
                .and_then(|h| minimum_wait(h, SystemTime::now()));
        }
        self
    }
}

pub(super) async fn error_body(response: &mut reqwest::Response) -> Option<Value> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > 16 * 1024 {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    super::parse_wire_json(std::str::from_utf8(&bytes).ok()?).ok()
}

pub(super) fn overflow_code(value: &Value) -> bool {
    matches!(
        value.as_str(),
        Some(
            "context_length_exceeded" | "context_window_exceeded" | "model_context_window_exceeded"
        )
    )
}

#[test]
fn explicit_context_error_codes_are_recognized_without_guessing() {
    use serde_json::json;
    for code in [
        "context_length_exceeded",
        "context_window_exceeded",
        "model_context_window_exceeded",
    ] {
        assert!(overflow_code(&json!(code)));
    }
    for value in [
        Value::Null,
        json!("max_output_tokens"),
        json!("model_context_window_exceeded_extra"),
        json!("invalid_request_error"),
        json!({"message":"model_context_window_exceeded"}),
    ] {
        assert!(!overflow_code(&value));
    }
}

pub(super) async fn openai_overflow(response: &mut reqwest::Response) -> bool {
    matches!(response.status().as_u16(), 400 | 413)
        && error_body(response)
            .await
            .is_some_and(|body| overflow_code(&body["error"]["code"]))
}

pub(super) fn token_number(value: &str) -> bool {
    !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit() || b == b',')
}

#[test]
fn respects_seconds_http_date_and_invalid_waits() {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(1);
    assert_eq!(minimum_wait(" 13 ", now), Some(Duration::from_secs(13)));
    assert_eq!(
        minimum_wait("Thu, 01 Jan 1970 00:00:05 GMT", now),
        Some(Duration::from_secs(4))
    );
    assert_eq!(
        minimum_wait("Thu, 01 Jan 1970 00:00:00 GMT", now),
        Some(Duration::ZERO)
    );
    for invalid in ["-1", "1.5", "5 seconds", ""] {
        assert_eq!(minimum_wait(invalid, now), None);
    }
}

#[cfg(test)]
mod attempts {
    use super::*;
    use crate::{
        Agent, AgentLimits, Model, ModelRequest, ModelRequestTiming, ModelResponse,
        ModelRetryPolicy, SessionIdentity, TraceEvent,
    };
    use std::collections::VecDeque;

    struct Provider(VecDeque<Result<ModelResponse, ModelError>>);
    impl Model for Provider {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.0.pop_front().expect("extra retry")
        }
    }

    #[tokio::test(start_paused = true)]
    async fn http_wait_is_bounded_and_does_not_spend_next_attempt_deadline() {
        for (seconds, expected_wait) in [(2, 2_000), (5, 5_000), (u64::MAX, 30_000)] {
            let mut headers = HeaderMap::new();
            headers.insert(RETRY_AFTER, seconds.to_string().parse().unwrap());
            let error = ModelError::new(ModelErrorKind::RateLimited, "rate limited")
                .with_retry_headers(&headers);
            let model = Provider(VecDeque::from([
                Err(error),
                Ok(ModelResponse::final_text("ok")),
            ]));
            let mut agent = Agent::new(
                model,
                AgentLimits::new(1, 65536).unwrap(),
                SessionIdentity::new("fixture", "retry").unwrap(),
            )
            .with_model_request_timing(
                ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(5)).unwrap(),
            )
            .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
            .unwrap();
            let started = tokio::time::Instant::now();
            assert_eq!(agent.run_turn("hello").await.unwrap().content(), "ok");
            assert!(started.elapsed() >= Duration::from_millis(expected_wait));
            assert!(agent.trace_records().iter().any(|r| matches!(
                r.event(),
                TraceEvent::ModelRetryScheduled { delay_millis, .. } if *delay_millis == expected_wait
            )));
            assert_eq!(
                agent
                    .trace_records()
                    .iter()
                    .filter(|r| matches!(r.event(), TraceEvent::ModelRetryStarted { attempt: 2 }))
                    .count(),
                1
            );
        }
    }
}
