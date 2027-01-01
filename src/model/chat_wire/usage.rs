use super::{ModelError, TokenUsage, Value, invalid};

#[derive(Default)]
struct Count {
    value: Option<u64>,
}

impl Count {
    fn observe(&mut self, top: Option<u64>, local: Option<u64>) {
        // Each supplied field is a cumulative observation. A later frame
        // may correct it; absence is not zero. Prefer the top-level field
        // when this frame reports both locations.
        if let Some(value) = top.or(local) {
            self.value = Some(value);
        }
    }
}

#[derive(Default)]
struct Snapshot {
    input: Option<u64>,
    output: Option<u64>,
    cached: Option<u64>,
    written: Option<u64>,
    reported: bool,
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
        Self {
            input,
            output,
            cached,
            written,
            reported,
        }
    }
}

/// Cumulative counts can arrive in either envelope and be updated by tails.
/// Preserve independent fields when later frames omit them.
#[derive(Default)]
pub(super) struct ChatUsage {
    input: Count,
    output: Count,
    cached: Count,
    written: Count,
}

impl ChatUsage {
    pub(super) fn observe(
        &mut self,
        frame: &Value,
        choice: Option<&Value>,
        prefer_creation: bool,
    ) -> Result<bool, ModelError> {
        if !frame["usage"].is_null() && !frame["usage"].is_object() {
            return Err(invalid("invalid Chat usage"));
        }
        let top = Snapshot::from_usage(&frame["usage"], prefer_creation);
        let local = choice
            .map(|c| Snapshot::from_usage(&c["usage"], prefer_creation))
            .unwrap_or_default();
        self.input.observe(top.input, local.input);
        self.output.observe(top.output, local.output);
        self.cached.observe(top.cached, local.cached);
        self.written.observe(top.written, local.written);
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
