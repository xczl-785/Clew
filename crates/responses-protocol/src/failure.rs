//! Keep safe service semantics separate from SSE/frame admission diagnostics.
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceFailure {
    RateLimited,
    QuotaExhausted,
    Authentication,
    Unknown,
}

impl ServiceFailure {
    /// The provider's structured error object, not a search of its message text.
    pub fn from_error_object(error: &Value) -> Option<Self> {
        error.as_object()?;
        Self::classify(error, true)
    }

    pub(crate) fn from_stream_event(event: &Value) -> Option<Self> {
        match event["type"].as_str()? {
            "error" => match event.get("error") {
                Some(error) if !error.is_null() => Self::from_error_object(error),
                // Responses also encodes error code/message directly on the event.
                _ => Self::classify(event, false),
            },
            "response.failed" => {
                let response = event.get("response")?;
                if response
                    .get("status")
                    .is_some_and(|status| status != "failed")
                {
                    return None;
                }
                Self::from_error_object(response.get("error")?)
            }
            _ => None,
        }
    }

    fn classify(error: &Value, include_type: bool) -> Option<Self> {
        let code = error["code"].as_str().filter(|code| !code.is_empty());
        let error_type = include_type
            .then(|| error["type"].as_str().filter(|kind| !kind.is_empty()))
            .flatten();
        let codes = [code, error_type];
        if codes
            .iter()
            .flatten()
            .any(|code| matches!(*code, "insufficient_quota" | "billing_hard_limit_reached"))
        {
            return Some(Self::QuotaExhausted);
        }
        if codes.iter().flatten().any(|code| {
            matches!(
                *code,
                "invalid_api_key" | "authentication_error" | "permission_denied"
            )
        }) {
            return Some(Self::Authentication);
        }
        if codes.iter().flatten().any(|code| {
            matches!(
                *code,
                "rate_limit_exceeded" | "rate_limit_error" | "slow_down"
            )
        }) {
            return Some(Self::RateLimited);
        }
        (codes.iter().any(Option::is_some)
            || error["message"]
                .as_str()
                .is_some_and(|message| !message.is_empty()))
        .then_some(Self::Unknown)
    }
}
