use clew::{TraceEvent, TraceRecord, usage::billed_input_tokens};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub(super) const SUITE: &str = "clew-coding-v1";
#[derive(Default, Clone, Serialize, Deserialize)]
pub(super) struct Metrics {
    pub steps: usize,
    pub model_samples: usize,
    pub tool_calls: usize,
    pub tool_outputs: usize,
    pub tool_successes: usize,
    pub denied_tool_calls: usize,
    pub tool_success_rate: Option<f64>,
    pub elapsed_ms: u64,
    pub usage_samples: usize,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
    pub cache_hit_rate: Option<f64>,
    // Keep an anomaly visible across aggregation even when a valid case offsets its counts.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cache_usage_anomaly: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct CaseReport {
    pub case: String,
    pub passed: bool,
    pub failure: Option<String>,
    pub checks: Vec<Check>,
    pub metrics: Metrics,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Check {
    pub name: String,
    pub passed: bool,
}
impl Check {
    pub fn new(name: &str, passed: bool) -> Self {
        Self {
            name: name.into(),
            passed,
        }
    }
}
#[derive(Serialize, Deserialize)]
pub(super) struct Report {
    pub schema_version: u32,
    pub suite: String,
    pub mode: String,
    pub model: Option<String>,
    pub platform: String,
    pub budgets: Value,
    pub cases: Vec<CaseReport>,
    pub summary: Value,
    pub diff: Option<Value>,
}
impl Report {
    pub fn refresh(&mut self) {
        let passed = self.cases.iter().filter(|case| case.passed).count();
        let calls: usize = self.cases.iter().map(|case| case.metrics.tool_calls).sum();
        let success: usize = self
            .cases
            .iter()
            .map(|case| case.metrics.tool_successes)
            .sum();
        let total = |select: fn(&Metrics) -> Option<u64>| -> Option<u64> {
            let values: Option<Vec<u64>> = self
                .cases
                .iter()
                .map(|case| select(&case.metrics))
                .collect();
            values
                .filter(|values| !values.is_empty())
                .map(|values| values.into_iter().fold(0u64, u64::saturating_add))
        };
        let input = total(|m| m.input_tokens);
        let cached = total(|m| m.cache_read_tokens);
        let cache_write = total(|m| m.cache_write_tokens);
        let known_write = self
            .cases
            .iter()
            .filter_map(|c| c.metrics.cache_write_tokens)
            .fold(0u64, u64::saturating_add);
        let cache_hit_rate = if self
            .cases
            .iter()
            .any(|case| case.metrics.cache_usage_anomaly)
        {
            None
        } else {
            cached
                .zip(input)
                .and_then(|(read, input)| cache_hit_ratio(input, read, known_write))
        };
        self.summary = json!({"completed_cases":self.cases.len(), "passed":passed,
            "pass_rate":ratio(passed as u64,self.cases.len() as u64),
            "tool_calls":calls,"tool_successes":success,"tool_success_rate":ratio(success as u64,calls as u64),
            "steps":self.cases.iter().map(|c|c.metrics.steps).sum::<usize>(),
            "model_samples":self.cases.iter().map(|c|c.metrics.model_samples).sum::<usize>(),
            "input_tokens":input,"output_tokens":total(|m|m.output_tokens),
            "cache_read_tokens":cached,"cache_write_tokens":cache_write,
            "cache_hit_rate":cache_hit_rate,
            "elapsed_ms":self.cases.iter().map(|c|c.metrics.elapsed_ms).sum::<u64>(),
            "usage_note":"Accepted provider usage only; null means unreported, zero-input ratio, or inconsistent cache counts. Dry-run has no real token billing. Verification/cleanup tools are not solver metrics."});
    }
    pub fn compare(&self, baseline: &Self) -> Result<Value, &'static str> {
        if baseline.schema_version != self.schema_version || baseline.suite != self.suite {
            return Err("baseline schema or suite differs");
        }
        let mut changes = Vec::new();
        for case in &self.cases {
            let before = baseline.cases.iter().find(|old| old.case == case.case);
            changes.push(match before {
                Some(old) => json!({"case":case.case,"before_passed":old.passed,"after_passed":case.passed,
                    "regression":old.passed && !case.passed,"steps_delta":case.metrics.steps as i64-old.metrics.steps as i64,
                    "tool_calls_delta":case.metrics.tool_calls as i64-old.metrics.tool_calls as i64,
                    "elapsed_ms_delta":case.metrics.elapsed_ms as i128-old.metrics.elapsed_ms as i128,
                    "input_tokens_delta":delta(case.metrics.input_tokens,old.metrics.input_tokens),
                    "output_tokens_delta":delta(case.metrics.output_tokens,old.metrics.output_tokens),
                    "cache_hit_rate_delta":case.metrics.cache_hit_rate.zip(old.metrics.cache_hit_rate).map(|(a,b)|a-b)}),
                None => json!({"case":case.case,"change":"added"}),
            });
        }
        let removed: Vec<_> = baseline
            .cases
            .iter()
            .filter(|old| !self.cases.iter().any(|c| c.case == old.case))
            .map(|c| &c.case)
            .collect();
        Ok(
            json!({"baseline_mode":baseline.mode,"current_mode":self.mode,"same_mode":baseline.mode==self.mode,
            "baseline_model":baseline.model,"same_platform":baseline.platform==self.platform,"cases":changes,"removed_cases":removed,
            "note":"Only matching case IDs are paired. Timing is observed, not deterministic. Different modes/platforms are not quality/performance-equivalent."}),
        )
    }
    pub fn markdown(&self) -> String {
        let mut text = format!(
            "# Clew coding eval\n\nSuite: {} · Mode: {} · Platform: {}\n\nPassed {}/{} cases. Provider usage missing or inconsistent cache counts = `n/a`, not zero. Dry-run measures the harness, not model quality.\n\n| Case | Result | Steps | Tools successful/attempted | Elapsed ms | Input / output tokens | Cache hit |\n|---|---|---:|---:|---:|---|---|\n",
            self.suite,
            self.mode,
            self.platform,
            self.cases.iter().filter(|c| c.passed).count(),
            self.cases.len()
        );
        for case in &self.cases {
            let m = &case.metrics;
            text.push_str(&format!(
                "| {} | {} | {} | {}/{} | {} | {} / {} | {} |\n",
                case.case,
                if case.passed {
                    "PASS"
                } else {
                    case.failure.as_deref().unwrap_or("FAIL")
                },
                m.steps,
                m.tool_successes,
                m.tool_calls,
                m.elapsed_ms,
                display(m.input_tokens),
                display(m.output_tokens),
                m.cache_hit_rate
                    .map(|r| format!("{:.1}%", r * 100.))
                    .unwrap_or("n/a".into())
            ));
        }
        for case in &self.cases {
            for check in case.checks.iter().filter(|c| !c.passed) {
                text.push_str(&format!(
                    "\nFailed check ({}): {}\n\n",
                    case.case, check.name
                ));
            }
        }
        if let Some(diff) = &self.diff {
            text.push_str(&format!(
                "\n## Baseline diff\n\n```json\n{}\n```\n",
                serde_json::to_string_pretty(diff).unwrap()
            ));
        }
        text
    }
}
fn display(value: Option<u64>) -> String {
    value.map(|v| v.to_string()).unwrap_or("n/a".into())
}
fn delta(a: Option<u64>, b: Option<u64>) -> Option<i128> {
    a.zip(b).map(|(a, b)| a as i128 - b as i128)
}
fn ratio(a: u64, b: u64) -> Option<f64> {
    (b > 0).then(|| a as f64 / b as f64)
}
fn cache_counts_inconsistent(input: u64, read: u64, write: u64) -> bool {
    read > input || write > input.saturating_sub(read)
}
fn cache_hit_ratio(input: u64, read: u64, write: u64) -> Option<f64> {
    if cache_counts_inconsistent(input, read, write) {
        return None;
    }
    ratio(read, billed_input_tokens(input, Some(read), Some(write)))
}
pub(super) fn successful_output(content: &str, is_error: bool) -> bool {
    !is_error
        && serde_json::from_str::<Value>(content)
            .ok()
            .and_then(|v| v["exit_code"].as_i64())
            .is_none_or(|code| code == 0)
}
pub(super) fn metrics(trace: &[TraceRecord], elapsed_ms: u64, samples: usize) -> Metrics {
    let mut m = Metrics {
        elapsed_ms,
        model_samples: samples,
        ..Default::default()
    };
    let (mut input, mut output, mut read, mut write, mut reported_read, mut reported_write) =
        (0u64, 0u64, 0u64, 0u64, 0usize, 0usize);
    for record in trace {
        match record.event() {
            TraceEvent::ModelRequested { .. } => m.steps += 1,
            TraceEvent::ModelUsageMeasured {
                input_tokens,
                cached_input_tokens,
                cache_write_input_tokens,
                output_tokens,
                ..
            } => {
                m.usage_samples += 1;
                m.cache_usage_anomaly |= cache_counts_inconsistent(
                    *input_tokens,
                    cached_input_tokens.unwrap_or(0),
                    cache_write_input_tokens.unwrap_or(0),
                );
                input = input.saturating_add(*input_tokens);
                output = output.saturating_add(*output_tokens);
                if let Some(n) = cached_input_tokens {
                    read = read.saturating_add(*n);
                    reported_read += 1;
                }
                if let Some(n) = cache_write_input_tokens {
                    write = write.saturating_add(*n);
                    reported_write += 1;
                }
            }
            _ => {}
        }
    }
    if m.usage_samples > 0 {
        m.input_tokens = Some(input);
        m.output_tokens = Some(output);
        if reported_read == m.usage_samples {
            m.cache_read_tokens = Some(read);
            m.cache_usage_anomaly |= cache_counts_inconsistent(input, read, write);
            if !m.cache_usage_anomaly {
                m.cache_hit_rate = cache_hit_ratio(input, read, write);
            }
        }
        if reported_write == m.usage_samples {
            m.cache_write_tokens = Some(write);
        }
    }
    m
}
