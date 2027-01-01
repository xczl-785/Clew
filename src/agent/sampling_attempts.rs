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
    AttemptUsage(crate::model::TokenUsage),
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
            // The candidate is too late to accept, but observed usage is
            // still a provider receipt. Keep it on the final deadline error.
            let usage = match result {
                Ok(sample) => sample.into_parts().1,
                Err(error) => error.usage().copied(),
            };
            return Err(deadline_error().with_usage(usage));
        }
        match result {
            Ok(sample) => return Ok(sample),
            Err(error) if error.is_retryable() && attempt < max_attempts => {
                let policy = retry_policy.expect("retry attempts require a retry policy");
                let delay = policy
                    .initial_backoff
                    .saturating_mul(1_u32 << (attempt - 1).min(31))
                    .max(error.retry_after().unwrap_or_default());
                if error.retry_after().is_some_and(|wait| {
                    wait >= deadline.saturating_duration_since(tokio::time::Instant::now())
                }) {
                    return Err(error);
                }
                // Once we schedule another attempt, the failed candidate's
                // usage must survive even cancellation or deadline during backoff.
                if let Some(usage) = error.usage().copied() {
                    events.lock().unwrap()(ModelSamplingEvent::AttemptUsage(usage));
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
            Err(error) => return Err(error),
        }
    }
    unreachable!("bounded model attempts always return a response or error")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ModelResponse, TokenUsage};
    use std::{collections::VecDeque, time::Duration};

    struct Fixture {
        results: VecDeque<Result<ModelSample, ModelError>>,
        blocking_delay: Option<Duration>,
    }

    impl Model for Fixture {
        async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.sample_with_usage(request)
                .await
                .map(|s| s.into_parts().0)
        }

        async fn sample_with_usage(&mut self, _: ModelRequest) -> Result<ModelSample, ModelError> {
            if let Some(delay) = self.blocking_delay {
                // Deliberately finish the current poll after the harness deadline.
                // The result is already observed but too late to accept.
                std::thread::sleep(delay);
            }
            self.results.pop_front().expect("unexpected extra attempt")
        }
    }

    fn request() -> ModelRequest {
        ModelRequest::new(String::new(), vec![], vec![])
    }

    fn transient(usage: TokenUsage) -> ModelError {
        ModelError::transient(ModelErrorKind::Unavailable, "stream interrupted")
            .with_usage(Some(usage))
    }

    #[tokio::test(start_paused = true)]
    async fn retry_reports_failed_usage_once_and_keeps_final_usage_on_result() {
        let first = TokenUsage::new(10, 2);
        let second = TokenUsage::new(11, 3);
        let last = TokenUsage::new(12, 4);
        for terminal_success in [false, true] {
            let terminal = if terminal_success {
                Ok(ModelSample::new(
                    ModelResponse::final_text("done"),
                    Some(last),
                ))
            } else {
                Err(ModelError::input_overflow().with_usage(Some(last)))
            };
            let mut model = Fixture {
                results: VecDeque::from([Err(transient(first)), Err(transient(second)), terminal]),
                blocking_delay: None,
            };
            let mut observed = vec![];
            let result = sample_model(
                &mut model,
                &request(),
                Some(
                    ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(10))
                        .unwrap(),
                ),
                Some(ModelRetryPolicy::new(3, Duration::from_millis(10)).unwrap()),
                |event| {
                    if let ModelSamplingEvent::AttemptUsage(usage) = event {
                        observed.push(usage);
                    }
                },
            )
            .await;
            assert_eq!(observed, [first, second]);
            assert_eq!(result.is_ok(), terminal_success);
            let direct = match result {
                Ok(sample) => sample.into_parts().1,
                Err(error) => {
                    assert!(error.can_compact_input());
                    error.usage().copied()
                }
            };
            assert_eq!(direct, Some(last));
            assert!(model.results.is_empty());
        }
    }

    #[tokio::test(start_paused = true)]
    async fn failed_usage_survives_deadline_during_backoff() {
        let usage = TokenUsage::new(10, 2);
        let mut model = Fixture {
            results: VecDeque::from([Err(transient(usage))]),
            blocking_delay: None,
        };
        let mut observed = vec![];
        let error = sample_model(
            &mut model,
            &request(),
            Some(
                ModelRequestTiming::new(Duration::from_millis(20), Duration::from_millis(100))
                    .unwrap(),
            ),
            Some(ModelRetryPolicy::new(2, Duration::from_secs(1)).unwrap()),
            |event| {
                if let ModelSamplingEvent::AttemptUsage(usage) = event {
                    observed.push(usage);
                }
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.kind(), ModelErrorKind::DeadlineExceeded);
        assert_eq!(observed, [usage]);
        assert_eq!(error.usage(), None);
        assert!(model.results.is_empty());
    }

    #[tokio::test]
    async fn late_observed_receipt_survives_deadline_for_success_and_failure() {
        let usage = TokenUsage::new(10, 2);
        for terminal in [
            Ok(ModelSample::new(
                ModelResponse::final_text("late"),
                Some(usage),
            )),
            Err(transient(usage)),
        ] {
            let mut model = Fixture {
                results: VecDeque::from([terminal]),
                blocking_delay: Some(Duration::from_millis(160)),
            };
            let mut observed = vec![];
            let error = sample_model(
                &mut model,
                &request(),
                Some(
                    ModelRequestTiming::new(Duration::from_millis(20), Duration::from_millis(100))
                        .unwrap(),
                ),
                Some(ModelRetryPolicy::new(2, Duration::from_millis(10)).unwrap()),
                |event| {
                    if let ModelSamplingEvent::AttemptUsage(usage) = event {
                        observed.push(usage);
                    }
                },
            )
            .await
            .unwrap_err();
            assert_eq!(error.kind(), ModelErrorKind::DeadlineExceeded);
            assert_eq!(error.usage(), Some(&usage));
            assert!(observed.is_empty());
            assert!(model.results.is_empty());
        }
    }
}
