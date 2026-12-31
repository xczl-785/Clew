//! Safe diagnostic projection. Never serialize domain observations or errors.
use super::*;
use std::time::Instant;

pub(super) fn trace(record: &TraceRecord) {
    let span = tracing::info_span!(
        "harness_event",
        thread_id = record.thread_id.as_str(),
        session_id = record.session_id.as_str(),
        turn_id = record.turn_id.value(),
        step_id = tracing::field::Empty,
        sequence = record.event_sequence.0
    );
    if let Some(step) = record.step_id {
        span.record("step_id", step.value());
    }
    let _entered = span.enter();
    macro_rules! info { ($name:literal $(, $field:ident = $value:expr)* ) => { tracing::info!(event = $name $(, $field = $value)*) }; }
    use TraceEvent::*;
    match &record.event {
        TurnStarted { task_kind } => info!(
            "turn_started",
            task_kind = match task_kind {
                super::TaskKind::Regular => "regular",
                super::TaskKind::Compact => "compact",
            }
        ),
        SkillsLoaded { count } => info!("skills_loaded", count = *count),
        ModelRequested { history_len } => info!("model_requested", history_len = *history_len),
        ModelWaitThresholdReached { threshold_millis } => {
            info!("model_wait_threshold", elapsed_ms = *threshold_millis)
        }
        ModelRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => tracing::warn!(
            event = "model_retry_scheduled",
            failed_attempt = *failed_attempt,
            kind = kind.log_name(),
            delay_ms = *delay_millis
        ),
        ModelRetryStarted { attempt } => info!("model_retry_started", attempt = *attempt),
        ModelReturnedToolCalls { count } => info!("model_returned_tools", count = *count),
        ModelReturnedFinalAnswer => info!("model_returned_final"),
        ModelUsageMeasured {
            context: _,
            ordinary: _,
            model: _,
            input_tokens,
            cached_input_tokens,
            cache_write_input_tokens,
            output_tokens,
        } => tracing::debug!(
            event = "model_usage_measured",
            input = *input_tokens,
            cached = ?cached_input_tokens,
            cache_write = ?cache_write_input_tokens,
            output = *output_tokens
        ),
        ModelFailed { kind, reason } => tracing::warn!(
            event = "model_failed",
            kind = kind.log_name(),
            reason = reason.map_or("unspecified", ModelErrorReason::log_name)
        ),
        ContextTokensMeasured {
            tokens,
            input_capacity_tokens,
            threshold_tokens,
            source,
        } => tracing::debug!(
            event = "context_tokens_measured",
            count = *tokens,
            capacity = *input_capacity_tokens,
            threshold = *threshold_tokens,
            kind = match source {
                ContextTokenSource::Estimated => "estimated",
                ContextTokenSource::Hybrid => "hybrid",
            }
        ),
        ContextLimitReached { actual_bytes, .. } => {
            info!("context_limit_reached", bytes = *actual_bytes)
        }
        ContextTokenLimitReached { actual_tokens, .. } => {
            info!("context_token_limit_reached", count = *actual_tokens)
        }
        CompactionStarted {
            history_entries,
            before_bytes,
            ..
        } => info!(
            "compaction_started",
            history_len = *history_entries,
            bytes = *before_bytes
        ),
        CompactionWaitThresholdReached { threshold_millis } => {
            info!("compaction_wait_threshold", elapsed_ms = *threshold_millis)
        }
        CompactionRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => tracing::warn!(
            event = "compaction_retry_scheduled",
            failed_attempt = *failed_attempt,
            kind = kind.log_name(),
            delay_ms = *delay_millis
        ),
        CompactionRetryStarted { attempt } => info!("compaction_retry_started", attempt = *attempt),
        CompactionSucceeded {
            history_entries_after,
            after_bytes,
            checkpoint_sequence,
            ..
        } => info!(
            "compaction_succeeded",
            history_len = *history_entries_after,
            bytes = *after_bytes,
            checkpoint_sequence = *checkpoint_sequence
        ),
        CompactionFailed { reason, .. } => tracing::warn!(
            event = "compaction_failed",
            reason = match reason {
                CompactionFailureReason::RequestFailed => "request_failed",
                CompactionFailureReason::RequestDeadlineExceeded => "deadline_exceeded",
                CompactionFailureReason::EmptyReplacement => "empty_replacement",
                CompactionFailureReason::IneffectiveReplacement => "ineffective_replacement",
                CompactionFailureReason::StillOverLimit => "still_over_limit",
                CompactionFailureReason::StoreUnavailable => "store_unavailable",
                CompactionFailureReason::CheckpointPersistenceFailed =>
                    "checkpoint_persistence_failed",
            }
        ),
        CallIdAllocated { call_id, .. } => {
            tracing::debug!(event = "call_allocated", call_id = call_id.value())
        }
        CallRecorded { call_id } => info!("call_recorded", call_id = call_id.value()),
        ToolQueued {
            call_id,
            parallel_limit,
            execution_capacity,
            ..
        } => tracing::debug!(
            event = "tool_queued",
            call_id = call_id.value(),
            count = *parallel_limit,
            capacity = *execution_capacity
        ),
        ToolAdmitted {
            call_id,
            batch_in_flight,
        } => info!(
            "tool_admitted",
            call_id = call_id.value(),
            count = *batch_in_flight
        ),
        ToolStarted { call_id, .. } => info!("tool_started", call_id = call_id.value()),
        ToolFinished { call_id, outcome } => info!(
            "tool_finished",
            call_id = call_id.value(),
            result = match outcome {
                ToolOutcome::Success => "success",
                ToolOutcome::Failure => "failure",
            }
        ),
        ToolSkipped { call_id } => info!("tool_skipped", call_id = call_id.value()),
        ToolAborted { call_id } => info!("tool_wait_cancelled", call_id = call_id.value()),
        ToolRejected { call_id } => {
            tracing::warn!(event = "tool_rejected", call_id = call_id.value())
        }
        OutputRecorded { call_id } => info!("output_recorded", call_id = call_id.value()),
        HistoryRejected { operation, .. } => tracing::error!(
            event = "history_rejected",
            stage = match operation {
                HistoryOperation::RecordCall => "record_call",
                HistoryOperation::RecordOutput => "record_output",
            }
        ),
        TurnCompleted => info!("turn_completed"),
        TurnCancelled => info!("turn_cancelled"),
        TurnFailed { kind } => {
            tracing::error!(event = "turn_failed", kind = kind.as_persisted_str())
        }
    }
}

/// Drop also records the end of local waiting when cancellation/deadline drops
/// the request future. It does not claim the remote server stopped execution.
struct Attempt {
    started: Instant,
    stage: &'static str,
    result: &'static str,
    span: tracing::Span,
}
impl Attempt {
    fn new(stage: &'static str) -> Self {
        tracing::info!(event = "request_attempt_started", stage);
        Self {
            started: Instant::now(),
            stage,
            result: "wait_aborted",
            span: tracing::Span::current(),
        }
    }
}
impl Drop for Attempt {
    fn drop(&mut self) {
        let _entered = self.span.enter();
        tracing::info!(
            event = "request_attempt_finished",
            stage = self.stage,
            result = self.result,
            elapsed_ms = self.started.elapsed().as_millis().min(u64::MAX as u128) as u64
        );
    }
}

#[tracing::instrument(skip_all, fields(attempt = attempt))]
pub(super) async fn sample<M: Model + Send>(
    model: &mut M,
    request: ModelRequest,
    observer: &mut impl crate::model::ModelContentObserver,
    attempt: u8,
) -> Result<ModelSample, ModelError> {
    let mut lifecycle = Attempt::new("model");
    let result = model.sample_observed(request, observer).await;
    lifecycle.result = if result.is_ok() { "success" } else { "failure" };
    if let Err(error) = &result {
        error.log_failure();
    }
    result
}

#[tracing::instrument(skip_all, fields(attempt = attempt))]
pub(super) async fn compact<C: Compactor>(
    compactor: &mut C,
    request: &ModelRequest,
    attempt: u8,
) -> Result<crate::CompactionSample, CompactionError> {
    let mut lifecycle = Attempt::new("compaction");
    let result = compactor.compact_with_usage(request).await;
    let candidate = match &result {
        Ok(sample) => &sample.summary,
        Err(error) => {
            if let CompactionError::Model(error) = error {
                error.log_failure();
            }
            lifecycle.result = "failure";
            return result;
        }
    };
    lifecycle.result = if candidate.is_ok() {
        "success"
    } else {
        "failure"
    };
    if let Err(CompactionError::Model(error)) = candidate {
        error.log_failure();
    }
    result
}
