//! Bounded provider attempts, before the caller accepts or persists a result.
use super::{ModelRequestTiming, ModelRetryPolicy, TraceEvent, diagnostics};
use crate::compaction::{CompactionError, Compactor};
use crate::model::{Model, ModelError, ModelErrorKind, ModelRequest, ModelSample};

// The attempt boundary ends at the first candidate. Validation and checkpoint
// commit stay in Agent::run_turn and can never cause a new provider attempt.
pub(super) async fn sample_compactor<C: Compactor>(
    compactor: &mut C,
    request: &ModelRequest,
    timing: Option<ModelRequestTiming>,
    retry_policy: Option<ModelRetryPolicy>,
    mut on_event: impl FnMut(TraceEvent),
) -> Result<(u8, crate::CompactionSample), CompactionError> {
    let Some(timing) = timing else {
        return diagnostics::compact(compactor, request, 1)
            .await
            .map(|sample| (1, sample));
    };
    let started = tokio::time::Instant::now();
    let deadline = started + timing.deadline();
    let notice_at = started + timing.wait_notice_after();
    let mut notice_recorded = false;
    let deadline_error = || CompactionError::DeadlineExceeded;
    let max_attempts = retry_policy.map_or(1, |policy| policy.max_attempts);
    for attempt in 1..=max_attempts {
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        if attempt > 1 {
            on_event(TraceEvent::CompactionRetryStarted { attempt });
        }
        let result = {
            let sample = diagnostics::compact(compactor, request, attempt);
            tokio::pin!(sample);
            loop {
                tokio::select! {
                    biased;
                    result = &mut sample => break result,
                    () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                    () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                        notice_recorded = true;
                        on_event(TraceEvent::CompactionWaitThresholdReached {
                            threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                        });
                    }
                }
            }
        };
        if tokio::time::Instant::now() >= deadline {
            // An observed provider receipt is spending even if the checkpoint
            // deadline was crossed before it could be accepted.
            return match result {
                Ok(mut sample) => {
                    sample.summary = Err(deadline_error());
                    Ok((attempt, sample))
                }
                Err(_) => Err(deadline_error()),
            };
        }
        match result {
            Err(CompactionError::Model(error))
                if error.is_retryable() && attempt < max_attempts =>
            {
                let policy = retry_policy.expect("retry attempts require a retry policy");
                let delay = policy
                    .initial_backoff
                    .saturating_mul(1_u32 << (attempt - 1).min(31))
                    .max(error.retry_after().unwrap_or_default());
                if error.retry_after().is_some_and(|wait| {
                    wait >= deadline.saturating_duration_since(tokio::time::Instant::now())
                }) {
                    return Err(CompactionError::Model(error));
                }
                on_event(TraceEvent::CompactionRetryScheduled {
                    failed_attempt: attempt,
                    kind: error.kind(),
                    delay_millis: delay.as_millis().try_into().unwrap_or(u64::MAX),
                });
                let backoff_end = tokio::time::Instant::now() + delay;
                loop {
                    tokio::select! {
                        biased;
                        () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                        () = tokio::time::sleep_until(backoff_end) => break,
                        () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                            notice_recorded = true;
                            on_event(TraceEvent::CompactionWaitThresholdReached {
                                threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                            });
                        }
                    }
                }
            }
            result => return result.map(|sample| (attempt, sample)),
        }
    }
    unreachable!("bounded compaction attempts always return a candidate or error")
}

pub(super) enum ModelSamplingEvent {
    Trace(TraceEvent),
    Started(u8),
    Sent,
    Content {
        attempt: u8,
        update: crate::model::ModelContentUpdate,
    },
}
struct AttemptContent<'a, F> {
    events: &'a std::sync::Mutex<F>,
    attempt: u8,
}
impl<F: FnMut(ModelSamplingEvent) + Send> crate::model::ModelContentObserver
    for AttemptContent<'_, F>
{
    fn request_started(&mut self) {
        self.events.lock().unwrap()(ModelSamplingEvent::Sent);
    }

    fn observe(&mut self, update: crate::model::ModelContentUpdate) {
        self.events.lock().unwrap()(ModelSamplingEvent::Content {
            attempt: self.attempt,
            update,
        });
    }
}

pub(super) async fn sample_model<M: Model + Send>(
    model: &mut M,
    request: &ModelRequest,
    timing: Option<ModelRequestTiming>,
    retry_policy: Option<ModelRetryPolicy>,
    on_event: impl FnMut(ModelSamplingEvent) + Send,
) -> Result<ModelSample, ModelError> {
    let events = std::sync::Mutex::new(on_event);
    let Some(timing) = timing else {
        events.lock().unwrap()(ModelSamplingEvent::Started(1));
        let mut observer = AttemptContent {
            events: &events,
            attempt: 1,
        };
        return diagnostics::sample(model, request.clone(), &mut observer, 1).await;
    };

    let started = tokio::time::Instant::now();
    let deadline = started + timing.deadline();
    let notice_at = started + timing.wait_notice_after();
    let mut notice_recorded = false;
    let deadline_error = || {
        ModelError::new(
            ModelErrorKind::DeadlineExceeded,
            format!(
                "model request exceeded the {} ms harness deadline",
                timing.deadline().as_millis()
            ),
        )
    };

    let max_attempts = retry_policy.map_or(1, |policy| policy.max_attempts);
    let mut uncertain_attempt = false;
    for attempt in 1..=max_attempts {
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        if attempt > 1 {
            events.lock().unwrap()(ModelSamplingEvent::Trace(TraceEvent::ModelRetryStarted {
                attempt,
            }));
        }
        events.lock().unwrap()(ModelSamplingEvent::Started(attempt));
        let mut observer = AttemptContent {
            events: &events,
            attempt,
        };
        let sample = diagnostics::sample(model, request.clone(), &mut observer, attempt);
        tokio::pin!(sample);
        let result = loop {
            tokio::select! {
                biased;
                result = &mut sample => break result,
                () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                    notice_recorded = true;
                    events.lock().unwrap()(ModelSamplingEvent::Trace(TraceEvent::ModelWaitThresholdReached {
                        threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                    }));
                }
            }
        };
        if tokio::time::Instant::now() >= deadline {
            return Err(deadline_error());
        }
        match result {
            Ok(sample) => return Ok(sample),
            Err(error) if error.is_retryable() && attempt < max_attempts => {
                let policy = retry_policy.expect("retry attempts require a retry policy");
                let delay = policy
                    .initial_backoff
                    .saturating_mul(1_u32 << (attempt - 1).min(31))
                    .max(error.retry_after().unwrap_or_default());
                uncertain_attempt |= !matches!(
                    error.facts(),
                    Some(
                        crate::model::ModelFailureFacts::HttpStatus(_)
                            | crate::model::ModelFailureFacts::Gemini {
                                status: Some(_),
                                ..
                            }
                    )
                );
                if error.retry_after().is_some_and(|wait| {
                    wait >= deadline.saturating_duration_since(tokio::time::Instant::now())
                }) {
                    return Err(error);
                }
                let delay_millis = delay.as_millis().try_into().unwrap_or(u64::MAX);
                events.lock().unwrap()(ModelSamplingEvent::Trace(
                    TraceEvent::ModelRetryScheduled {
                        failed_attempt: attempt,
                        kind: error.kind(),
                        delay_millis,
                    },
                ));
                let backoff_end = tokio::time::Instant::now() + delay;
                loop {
                    tokio::select! {
                        biased;
                        () = tokio::time::sleep_until(deadline) => return Err(deadline_error()),
                        () = tokio::time::sleep_until(backoff_end) => break,
                        () = tokio::time::sleep_until(notice_at), if !notice_recorded => {
                            notice_recorded = true;
                            events.lock().unwrap()(ModelSamplingEvent::Trace(TraceEvent::ModelWaitThresholdReached {
                                threshold_millis: timing.wait_notice_after().as_millis().try_into().unwrap_or(u64::MAX),
                            }));
                        }
                    }
                }
            }
            Err(mut error) => {
                if uncertain_attempt {
                    error.disable_overflow_recovery();
                }
                return Err(error);
            }
        }
    }
    unreachable!("bounded model attempts always return a response or error")
}
