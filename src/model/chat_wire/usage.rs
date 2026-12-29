use super::{ModelError, TokenUsage, Value, invalid};

#[derive(Default)]
struct Count {
    value: Option<u64>,
    settled: bool,
}

impl Count {
    fn observe(&mut self, top: Option<u64>, local: Option<u64>, terminal: bool) {
        let Some(value) = top.or(local) else { return };
        self.value = if top.zip(local).is_some_and(|(a, b)| a != b)
            || self.settled && self.value != Some(value)
        {
            None
        } else {
            Some(value)
        };
        self.settled |= terminal;
    }
}

#[derive(Default)]
struct Snapshot {
    input: Option<u64>,
    output: Option<u64>,
    cached: Option<u64>,
    written: Option<u64>,
    reported: bool,
    metered_output: bool,
}

impl Snapshot {
    fn from_usage(raw: &Value, prefer_creation: bool) -> Self {
        let details = &raw["prompt_tokens_details"];
        let cached = match details.get("cached_tokens") {
            Some(value) => value.as_u64(),
            None => [
                "prompt_cache_hit_tokens",
                "cached_tokens",
                "cache_read_input_tokens",
            ]
            .iter()
            .find_map(|key| raw[*key].as_u64()),
        };
        let created = details["cache_creation_tokens"].as_u64();
        let written = details["cache_write_tokens"].as_u64();
        let written = if prefer_creation {
            created.or(written)
        } else {
            written.or(created)
        }
        .or_else(|| raw["cache_created_input_tokens"].as_u64());
        let input = raw["prompt_tokens"].as_u64();
        let output = raw["completion_tokens"].as_u64();
        let reported = [input, output, cached, written, raw["total_tokens"].as_u64()]
            .iter()
            .any(Option::is_some);
        let metered_output = [
            output,
            raw["reasoning_tokens"].as_u64(),
            raw["completion_tokens_details"]["reasoning_tokens"].as_u64(),
        ]
        .into_iter()
        .flatten()
        .any(|n| n > 0);
        Self {
            input,
            output,
            cached,
            written,
            reported,
            metered_output,
        }
    }
}

/// Cumulative counts can arrive in either envelope. A conflicting terminal
/// receipt invalidates only that field, without erasing evidence of generation.
#[derive(Default)]
pub(super) struct ChatUsage {
    input: Count,
    output: Count,
    cached: Count,
    written: Count,
    pub(super) metered_output: bool,
}

impl ChatUsage {
    pub(super) fn observe(
        &mut self,
        frame: &Value,
        choice: Option<&Value>,
        terminal: bool,
        prefer_creation: bool,
    ) -> Result<bool, ModelError> {
        if !frame["usage"].is_null() && !frame["usage"].is_object() {
            return Err(invalid("invalid Chat usage"));
        }
        let top = Snapshot::from_usage(&frame["usage"], prefer_creation);
        let local = choice
            .map(|c| Snapshot::from_usage(&c["usage"], prefer_creation))
            .unwrap_or_default();
        self.metered_output |= top.metered_output || local.metered_output;
        self.input.observe(top.input, local.input, terminal);
        self.output.observe(top.output, local.output, terminal);
        self.cached.observe(top.cached, local.cached, terminal);
        self.written.observe(top.written, local.written, terminal);
        Ok(top.reported || local.reported)
    }

    pub(super) fn result(&self) -> Option<TokenUsage> {
        Some(TokenUsage::with_cached_and_write(
            self.input.value?,
            self.cached.value,
            self.written.value,
            self.output.value?,
        ))
    }
    pub(super) fn input(&self) -> Option<u64> {
        self.input.value
    }
}
