//! Accepted model usage, independent of model-visible history and UI state.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageModelIdentity {
    pub service: String,
    pub model: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageSample {
    pub model: Option<UsageModelIdentity>,
    pub input_tokens: u64,
    pub cached_input_tokens: Option<u64>,
    pub cache_write_input_tokens: Option<u64>,
    pub output_tokens: u64,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_context"
    )]
    pub context: Option<ContextObservation>,
}

// Optional diagnostics must never make an otherwise valid old usage record unloadable.
fn read_context<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ContextObservation>, D::Error> {
    let value = Option::<serde_json::Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

/// Provider-neutral client estimate, not billing or an admission limit.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextEstimate {
    pub rules: u64,
    pub tools: u64,
    pub images: u64,
    pub history: u64,
}

impl ContextEstimate {
    pub fn total(&self) -> u64 {
        self.rules
            .saturating_add(self.tools)
            .saturating_add(self.images)
            .saturating_add(self.history)
    }
}

/// Digests only: never persist system, rule, skill or tool bodies here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrefixFingerprints {
    pub rules: String,
    pub tools: String,
    pub skills: String,
    pub route: Option<String>,
    pub checkpoint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrefixChange {
    Rules,
    Tools,
    Skills,
    ModelProtocol,
    Checkpoint,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextObservation {
    pub estimate: ContextEstimate,
    pub prefix: PrefixFingerprints,
    /// None means no previous comparable ordinary sample, not unchanged.
    pub changes: Option<Vec<PrefixChange>>,
}

impl ContextObservation {
    pub(crate) fn compare(
        &mut self,
        previous: Option<&UsageSample>,
        model: Option<&UsageModelIdentity>,
    ) {
        let Some(previous) = previous else { return };
        let Some(old) = previous.context.as_ref() else {
            return;
        };
        let mut changes = Vec::new();
        for (changed, category) in [
            (old.prefix.rules != self.prefix.rules, PrefixChange::Rules),
            (old.prefix.tools != self.prefix.tools, PrefixChange::Tools),
            (
                old.prefix.skills != self.prefix.skills,
                PrefixChange::Skills,
            ),
            (
                previous.model.as_ref() != model || old.prefix.route != self.prefix.route,
                PrefixChange::ModelProtocol,
            ),
            (
                old.prefix.checkpoint != self.prefix.checkpoint,
                PrefixChange::Checkpoint,
            ),
        ] {
            if changed {
                changes.push(category);
            }
        }
        self.changes = Some(changes);
    }
}

/// Bounded view only; durable samples and lifetime totals are never truncated.
pub const USAGE_TREND_WINDOW: usize = 32;

/// Why the provider was asked to summarize instead of taking an ordinary Step.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CompactionPurpose {
    Automatic,
    Manual,
    Downshift,
}

/// Local admission inputs, not provider usage. Downshift checks the target
/// capacity, but the actual summary call uses the previous model's capacity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CompactionUsageContext {
    pub purpose: CompactionPurpose,
    pub attempt: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after_step: Option<u64>,
    pub request_bytes: usize,
    pub capacity_bytes: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_threshold_bytes: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub capacity_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_threshold_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compactor_capacity_input_tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admission_input_token_estimate: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_input_token_estimate: Option<u64>,
}

/// Evidence for the first metered ordinary response after installation, or
/// the first accepted response with unreported usage. This observation is
/// independent of whether metered generation was admitted as a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PostCompactionRequest {
    pub checkpoint_sequence: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_input_token_estimate: Option<u64>,
}

impl UsageSample {
    pub fn billed_input_tokens(&self) -> u64 {
        billed_input_tokens(
            self.input_tokens,
            self.cached_input_tokens,
            self.cache_write_input_tokens,
        )
    }
}

/// The same fold is used for persisted records and newly accepted samples.
/// Missing cache reads prevent a complete ratio; missing writes contribute zero.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsageSnapshot {
    pub requests: u64,
    pub input_tokens: u64,
    pub cached_input_tokens: u64,
    pub cached_reported_requests: u64,
    pub cache_write_input_tokens: u64,
    pub billed_input_tokens: u64,
    pub output_tokens: u64,
    pub last: Option<UsageSample>,
    pub recent: std::collections::VecDeque<UsageSample>,
    pub history_incomplete: bool,
}

impl UsageSnapshot {
    pub fn record(&mut self, sample: UsageSample) {
        if self.recent.len() == USAGE_TREND_WINDOW {
            self.recent.pop_front();
        }
        self.recent.push_back(sample.clone());
        self.record_auxiliary(sample);
    }

    /// Downshift billing retains existing totals/last semantics, but is not a trend step.
    pub fn record_auxiliary(&mut self, sample: UsageSample) {
        self.requests = self.requests.saturating_add(1);
        self.input_tokens = self.input_tokens.saturating_add(sample.input_tokens);
        self.billed_input_tokens = self
            .billed_input_tokens
            .saturating_add(sample.billed_input_tokens());
        self.output_tokens = self.output_tokens.saturating_add(sample.output_tokens);
        self.cache_write_input_tokens = self
            .cache_write_input_tokens
            .saturating_add(sample.cache_write_input_tokens.unwrap_or(0));
        if let Some(cached) = sample.cached_input_tokens {
            self.cached_reported_requests = self.cached_reported_requests.saturating_add(1);
            self.cached_input_tokens = self.cached_input_tokens.saturating_add(cached);
        }
        self.last = Some(sample);
    }

    pub fn cached_total(&self) -> Option<u64> {
        (self.requests > 0 && self.cached_reported_requests == self.requests)
            .then_some(self.cached_input_tokens)
    }
}

/// Provider input minus cached portions (clamped to zero), plus those portions.
pub fn billed_input_tokens(input: u64, cached: Option<u64>, cache_write: Option<u64>) -> u64 {
    let cached_total = cached.unwrap_or(0).saturating_add(cache_write.unwrap_or(0));
    input
        .saturating_sub(cached_total)
        .saturating_add(cached_total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(cached: Option<u64>, write: Option<u64>) -> UsageSample {
        UsageSample {
            context: None,
            model: Some(UsageModelIdentity {
                service: "api".into(),
                model: "first".into(),
            }),
            input_tokens: 100,
            cached_input_tokens: cached,
            cache_write_input_tokens: write,
            output_tokens: 10,
        }
    }

    #[test]
    fn legacy_samples_remain_unknown_and_trend_is_bounded_without_losing_totals() {
        let old = r#"{"model":null,"input_tokens":100,"cached_input_tokens":null,"cache_write_input_tokens":null,"output_tokens":10}"#;
        let restored: UsageSample = serde_json::from_str(old).unwrap();
        assert!(restored.context.is_none());
        let mut partial: serde_json::Value = serde_json::from_str(old).unwrap();
        partial["context"] = serde_json::json!({"estimate": {"rules": 1}});
        assert!(
            serde_json::from_value::<UsageSample>(partial)
                .unwrap()
                .context
                .is_none()
        );
        let mut snapshot = UsageSnapshot::default();
        for _ in 0..100 {
            snapshot.record(restored.clone());
        }
        assert_eq!(snapshot.recent.len(), USAGE_TREND_WINDOW);
        assert_eq!(snapshot.requests, 100);
        assert_eq!(snapshot.input_tokens, 10_000);
        assert_eq!(snapshot.cached_total(), None);
        assert!(
            snapshot
                .recent
                .iter()
                .all(|s| s.cached_input_tokens.is_none())
        );
        snapshot.record_auxiliary(sample(Some(50), Some(10)));
        assert_eq!(snapshot.requests, 101);
        assert_eq!(snapshot.recent.back(), Some(&restored));
    }

    #[test]
    fn serialized_samples_preserve_missing_zero_model_and_live_fold() {
        let samples = [
            sample(Some(40), None),
            sample(Some(0), Some(0)),
            sample(None, Some(5)),
        ];
        let encoded = serde_json::to_string(&samples).unwrap();
        let restored: Vec<UsageSample> = serde_json::from_str(&encoded).unwrap();
        assert_eq!(restored, samples);
        let mut live = UsageSnapshot::default();
        let mut replayed = UsageSnapshot::default();
        for sample in samples {
            live.record(sample);
        }
        for sample in restored {
            replayed.record(sample);
        }
        assert_eq!(live, replayed);
        assert_eq!(replayed.requests, 3);
        assert_eq!(replayed.cached_total(), None);
        assert_eq!(replayed.last.unwrap().model.unwrap().model, "first");
    }

    #[test]
    fn restoring_twice_does_not_change_totals_and_new_samples_extend_once() {
        let samples = [sample(Some(40), None), sample(Some(60), Some(0))];
        let restore = || {
            let mut snapshot = UsageSnapshot::default();
            for sample in &samples {
                snapshot.record(sample.clone());
            }
            snapshot
        };
        let first = restore();
        let mut second = restore();
        assert_eq!(first, second);
        second.record(sample(Some(80), Some(0)));
        assert_eq!(second.requests, 3);
        assert_eq!(second.input_tokens, 300);
        assert_eq!(second.cached_total(), Some(180));
    }
}
