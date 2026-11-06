//! Durable observations of approval and admission, never executable authority.

use super::model_reviewer::{Risk, UserAuthorization};
use super::{ApprovalError, ApprovalMode, Decision};
use serde::{Deserialize, Serialize};

pub const MAX_RATIONALE_BYTES: usize = 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalSource {
    #[default]
    Unknown,
    PolicyAllow,
    PolicyDeny,
    FullAccess,
    User,
    Automatic,
    SessionCache,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "ReceiptData")]
pub struct Receipt {
    pub mode: ApprovalMode,
    pub version: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<Decision>,
    pub start_admitted: bool,
    pub source: ApprovalSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub risk: Option<Risk>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub authorization: Option<UserAuthorization>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ApprovalError>,
}

impl Receipt {
    pub fn new(mode: ApprovalMode, version: u64, decision: Decision) -> Self {
        Self {
            mode,
            version,
            decision: Some(decision),
            start_admitted: false,
            source: ApprovalSource::Unknown,
            risk: None,
            authorization: None,
            rationale: None,
            failure: None,
        }
    }

    pub fn from_error(mode: ApprovalMode, version: u64, error: ApprovalError) -> Self {
        let mut receipt = Self::new(mode, version, Decision::ReviewFailed);
        receipt.decision = error.decision();
        receipt.failure = Some(error);
        receipt
    }

    pub fn with_review(
        mut self,
        risk: Option<Risk>,
        authorization: Option<UserAuthorization>,
        rationale: impl Into<String>,
    ) -> Self {
        self.risk = risk;
        self.authorization = authorization;
        self.with_rationale(rationale)
    }

    pub fn with_rationale(mut self, rationale: impl Into<String>) -> Self {
        let mut rationale = rationale.into();
        if rationale.len() > MAX_RATIONALE_BYTES {
            let mut end = MAX_RATIONALE_BYTES;
            while !rationale.is_char_boundary(end) {
                end -= 1;
            }
            rationale.truncate(end);
        }
        self.rationale = Some(rationale);
        self
    }

    pub fn is_valid(&self) -> bool {
        self.rationale
            .as_ref()
            .is_none_or(|text| text.len() <= MAX_RATIONALE_BYTES)
            && (!self.start_admitted
                || (matches!(
                    self.decision,
                    Some(Decision::Approved | Decision::ApprovedForSession)
                ) && self.failure.is_none()))
    }
}

#[derive(Deserialize)]
struct ReceiptData {
    mode: ApprovalMode,
    version: u64,
    #[serde(default)]
    decision: Option<Decision>,
    start_admitted: bool,
    #[serde(default)]
    source: ApprovalSource,
    #[serde(default)]
    risk: Option<Risk>,
    #[serde(default)]
    authorization: Option<UserAuthorization>,
    #[serde(default)]
    rationale: Option<String>,
    #[serde(default)]
    failure: Option<ApprovalError>,
}

impl TryFrom<ReceiptData> for Receipt {
    type Error = &'static str;

    fn try_from(data: ReceiptData) -> Result<Self, Self::Error> {
        let receipt = Self {
            mode: data.mode,
            version: data.version,
            decision: data.decision,
            start_admitted: data.start_admitted,
            source: data.source,
            risk: data.risk,
            authorization: data.authorization,
            rationale: data.rationale,
            failure: data.failure,
        };
        if receipt.is_valid() {
            Ok(receipt)
        } else {
            Err("invalid approval receipt")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rationale_is_bounded_and_forged_admission_is_rejected() {
        let receipt = Receipt::new(ApprovalMode::Auto, 2, Decision::Denied).with_review(
            Some(Risk::High),
            Some(UserAuthorization::Unknown),
            "界".repeat(1024),
        );
        assert!(receipt.rationale.as_ref().unwrap().len() <= MAX_RATIONALE_BYTES);
        let mut forged = serde_json::to_value(&receipt).unwrap();
        forged["start_admitted"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Receipt>(forged).is_err());
        let mut oversized = serde_json::to_value(&receipt).unwrap();
        oversized["rationale"] = serde_json::json!("x".repeat(MAX_RATIONALE_BYTES + 1));
        assert!(serde_json::from_value::<Receipt>(oversized).is_err());
    }

    #[test]
    fn host_failure_has_no_fabricated_review_decision_or_action_body() {
        let receipt = Receipt::from_error(ApprovalMode::Auto, 9, ApprovalError::Stale);
        assert_eq!(receipt.decision, None);
        assert_eq!(receipt.failure, Some(ApprovalError::Stale));
        assert!(!receipt.start_admitted);
        let json = serde_json::to_value(&receipt).unwrap();
        assert!(json.get("action").is_none());
        assert!(json.get("arguments").is_none());
        assert!(json.get("token").is_none());
        assert_eq!(serde_json::from_value::<Receipt>(json).unwrap(), receipt);
    }
}
