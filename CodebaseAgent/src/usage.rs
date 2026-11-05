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
    pub history_incomplete: bool,
}

impl UsageSnapshot {
    pub fn record(&mut self, sample: UsageSample) {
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
