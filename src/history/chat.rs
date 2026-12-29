use super::ResponsesReplayScope;
use serde::{Deserialize, Serialize};

/// Signatures stay attached to their original Chat turn, including through a
/// cold read. Portable projections and public transcripts omit this state.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChatReplyState {
    pub(crate) scope: ResponsesReplayScope,
    pub(crate) message: Option<String>,
    pub(crate) calls: Vec<(String, Option<String>)>,
}

impl std::fmt::Debug for ChatReplyState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ChatReplyState(REDACTED)")
    }
}

impl ChatReplyState {
    pub(super) fn validate_calls<'a>(
        &self,
        ids: impl Iterator<Item = &'a str>,
    ) -> Result<(), &'static str> {
        if !ids.eq(self.calls.iter().map(|(id, _)| id.as_str())) {
            return Err("Chat signatures do not match the saved call batch");
        }
        if self
            .message
            .iter()
            .chain(
                self.calls
                    .iter()
                    .filter_map(|(_, signature)| signature.as_ref()),
            )
            .any(|value| value.trim().is_empty())
        {
            return Err("invalid Chat signature");
        }
        Ok(())
    }
}
