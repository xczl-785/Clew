//! Private context phases; the Agent retains history, checkpoint and terminal ownership.
use super::*;

impl<M, T, C> Agent<M, T, C>
where
    M: Model + Send,
    T: ToolExecutor,
    C: Compactor,
{
    pub(super) fn should_auto_compact(
        &self,
        completed_steps: u64,
        just_compacted: bool,
        request_bytes: usize,
        request_tokens: Option<u64>,
    ) -> bool {
        completed_steps > 0
            && !just_compacted
            && match (self.limits.token_context, request_tokens) {
                (Some(policy), Some(tokens)) => tokens >= policy.auto_compact_threshold_tokens,
                _ => self
                    .limits
                    .auto_compact_threshold_bytes
                    .is_some_and(|threshold| request_bytes >= threshold),
            }
    }

    pub(super) fn check_request_capacity(
        &mut self,
        turn_id: TurnId,
        prepared: &PreparedModelRequest,
    ) -> Result<(), TurnError> {
        let request = &prepared.request;
        let request_tokens = prepared.estimated_tokens;
        if let (Some(policy), Some(actual_tokens)) = (self.limits.token_context, request_tokens)
            && actual_tokens > policy.input_capacity()
        {
            let limit_tokens = policy.input_capacity();
            self.record_trace(
                turn_id,
                None,
                TraceEvent::ContextTokenLimitReached {
                    limit_tokens,
                    actual_tokens,
                },
            );
            return Err(TurnError::ContextTokenLimitExceeded {
                limit_tokens,
                actual_tokens,
            });
        }
        if let Some(usage) = self.limits.context_limit.exceeded_by(request) {
            let limit_bytes = usage.limit_bytes;
            let actual_bytes = usage.actual_bytes;
            self.record_trace(
                turn_id,
                None,
                TraceEvent::ContextLimitReached {
                    limit_bytes,
                    actual_bytes,
                },
            );
            return Err(TurnError::ContextLimitExceeded {
                limit_bytes,
                actual_bytes,
            });
        }
        Ok(())
    }
}
