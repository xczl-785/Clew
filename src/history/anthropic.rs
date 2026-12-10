//! Provider facts for an accepted Messages response. Do not expose the
//! encrypted reasoning sent by the provider when inspecting the journal.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::HashSet;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum AnthropicBlock {
    Text {
        text: String,
    },
    Thinking {
        thinking: String,
        signature: String,
    },
    RedactedThinking {
        data: String,
    },
    ToolUse {
        id: String,
        name: String,
        input: Map<String, Value>,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StoredReply")]
pub struct AnthropicReplyState {
    scope: String,
    prefix_hash: String,
    blocks: Vec<AnthropicBlock>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredReply {
    scope: String,
    prefix_hash: String,
    blocks: Vec<AnthropicBlock>,
}
impl TryFrom<StoredReply> for AnthropicReplyState {
    type Error = &'static str;
    fn try_from(value: StoredReply) -> Result<Self, Self::Error> {
        Self::new(value.scope, value.prefix_hash, value.blocks)
    }
}

impl std::fmt::Debug for AnthropicReplyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicReplyState")
            .field("block_count", &self.blocks.len())
            .finish_non_exhaustive()
    }
}

impl AnthropicReplyState {
    pub(crate) fn new(
        scope: String,
        prefix_hash: String,
        blocks: Vec<AnthropicBlock>,
    ) -> Result<Self, &'static str> {
        if [&scope, &prefix_hash]
            .iter()
            .any(|hash| hash.len() != 64 || !hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        {
            return Err("invalid Anthropic replay scope");
        }
        if blocks.is_empty() {
            return Err("empty Anthropic content");
        }
        let mut ids = HashSet::new();
        for block in &blocks {
            match block {
                AnthropicBlock::Text { .. } => {}
                AnthropicBlock::Thinking { signature, .. } if !signature.is_empty() => {}
                AnthropicBlock::RedactedThinking { data } if !data.is_empty() => {}
                AnthropicBlock::ToolUse { id, name, .. } => {
                    let valid = |s: &str| !s.trim().is_empty() && !s.chars().any(char::is_control);
                    if !valid(id) || !valid(name) || !ids.insert(id) {
                        return Err("invalid Anthropic Call identity");
                    }
                }
                _ => return Err("incomplete Anthropic signed block"),
            }
        }
        Ok(Self {
            scope,
            prefix_hash,
            blocks,
        })
    }
    pub(crate) fn scope(&self) -> &str {
        &self.scope
    }
    pub(crate) fn prefix_hash(&self) -> &str {
        &self.prefix_hash
    }
    pub(crate) fn blocks(&self) -> &[AnthropicBlock] {
        &self.blocks
    }
    pub(crate) fn texts(&self) -> impl Iterator<Item = &str> {
        self.blocks.iter().filter_map(|block| match block {
            AnthropicBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
    }
    pub(crate) fn calls(&self) -> impl Iterator<Item = (&str, &str, &Map<String, Value>)> {
        self.blocks.iter().filter_map(|block| match block {
            AnthropicBlock::ToolUse { id, name, input } => {
                Some((id.as_str(), name.as_str(), input))
            }
            _ => None,
        })
    }

    pub(crate) fn validate_final(&self, content: &str) -> Result<(), &'static str> {
        if content.trim().is_empty()
            || self.calls().next().is_some()
            || self.texts().collect::<String>() != content
        {
            return Err("Anthropic final does not match saved Blocks");
        }
        Ok(())
    }

    pub(crate) fn validate_calls<'a>(
        &self,
        calls: impl Iterator<Item = (&'a str, &'a str, &'a str)>,
    ) -> Result<(), &'static str> {
        let mut saved = self.calls();
        for (id, name, args) in calls {
            let (saved_id, saved_name, saved_args) =
                saved.next().ok_or("unmatched Anthropic Call")?;
            if id != saved_id
                || name != saved_name
                || serde_json::from_str::<Map<String, Value>>(args)
                    .ok()
                    .as_ref()
                    != Some(saved_args)
            {
                return Err("Anthropic Call differs from accepted ToolUse");
            }
        }
        if saved.next().is_some() {
            return Err("Anthropic ToolUse missing an accepted Call");
        }
        Ok(())
    }
}
