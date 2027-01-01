//! Bounded provider attempts, before the caller accepts or persists a result.
use super::{ModelRequestTiming, ModelRetryPolicy, TraceEvent, diagnostics};
use crate::compaction::{CompactionError, Compactor};
use crate::model::{Model, ModelError, ModelErrorKind, ModelRequest, ModelSample};
use std::time::Duration;

pub(super) enum CompactorSamplingEvent {
    Trace(TraceEvent),
    AttemptUsage {
        attempt: u8,
        usage: crate::model::TokenUsage,
    },
}

// Each provider attempt receives its own deadline. Backoff is not sampling time.
// The same timing machinery applies to ordinary and summary requests.
async fn timed_attempt<T>(
    future: impl std::future::Future<Output = T>,
    timing: ModelRequestTiming,
    mut notice: impl FnMut(),
) -> Result<(T, bool), ()> {
    let started = tokio::time::Instant::now();
    let deadline = started + timing.deadline();
    let notice_at = started + timing.wait_notice_after();
    let mut noticed = false;
    tokio::pin!(future);
    loop {
        tokio::select! {
            biased;
            result = &mut future => return Ok((result, tokio::time::Instant::now() >= deadline)),
            () = tokio::time::sleep_until(deadline) => return Err(()),
            () = tokio::time::sleep_until(notice_at), if !noticed => { noticed = true; notice(); }
        }
    }
}
fn retry_delay(policy: ModelRetryPolicy, attempt: u8, retry_after: Option<Duration>) -> Duration {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQUENCE: AtomicU64 = AtomicU64::new(1);
    let cap = Duration::from_secs(30);
    let base = policy
        .initial_backoff
        .saturating_mul(1_u32 << (attempt - 1).min(31))
        .min(cap);
    // Jitter only de-synchronizes clients; it is not a security random source.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .subsec_nanos() as u64
        ^ SEQUENCE
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_mul(0x9e3779b97f4a7c15);
    let jittered = base.mul_f64(0.75 + (seed % 501) as f64 / 1000.0);
    jittered.max(retry_after.unwrap_or_default()).min(cap)
}

pub(super) async fn sample_compactor<C: Compactor>(
    compactor: &mut C,
    request: &ModelRequest,
    timing: Option<ModelRequestTiming>,
    retry_policy: Option<ModelRetryPolicy>,
    mut on_event: impl FnMut(CompactorSamplingEvent),
) -> Result<(u8, crate::CompactionSample), CompactionError> {
    let Some(timing) = timing else {
        let result = diagnostics::compact(compactor, request, 1).await;
        if let Err(CompactionError::Model(error)) = &result {
            if let Some(usage) = error.usage().copied() {
                on_event(CompactorSamplingEvent::AttemptUsage { attempt: 1, usage });
            }
        }
        return result.map(|sample| (1, sample));
    };
    let max_attempts = retry_policy.map_or(1, |policy| policy.max_attempts);
    for attempt in 1..=max_attempts {
        if attempt > 1 {
            on_event(CompactorSamplingEvent::Trace(
                TraceEvent::CompactionRetryStarted { attempt },
            ));
        }
        let (result, late) = timed_attempt(
            diagnostics::compact(compactor, request, attempt),
            timing,
            || {
                on_event(CompactorSamplingEvent::Trace(
                    TraceEvent::CompactionWaitThresholdReached {
                        threshold_millis: timing
                            .wait_notice_after()
                            .as_millis()
                            .try_into()
                            .unwrap_or(u64::MAX),
                    },
                ));
            },
        )
        .await
        .map_err(|()| CompactionError::DeadlineExceeded)?;
        if late {
            return match result {
                Ok(mut sample) => {
                    sample.summary = Err(CompactionError::DeadlineExceeded);
                    Ok((attempt, sample))
                }
                Err(CompactionError::Model(error)) => {
                    if let Some(usage) = error.usage().copied() {
                        on_event(CompactorSamplingEvent::AttemptUsage { attempt, usage });
                    }
                    Err(CompactionError::DeadlineExceeded)
                }
                Err(_) => Err(CompactionError::DeadlineExceeded),
            };
        }
        match result {
            Err(CompactionError::Model(error))
                if error.is_retryable() && attempt < max_attempts =>
            {
                if let Some(usage) = error.usage().copied() {
                    on_event(CompactorSamplingEvent::AttemptUsage { attempt, usage });
                }
                let Some(policy) = retry_policy else {
                    return Err(CompactionError::Model(error));
                };
                let delay = retry_delay(policy, attempt, error.retry_after());
                on_event(CompactorSamplingEvent::Trace(
                    TraceEvent::CompactionRetryScheduled {
                        failed_attempt: attempt,
                        kind: error.kind(),
                        delay_millis: delay.as_millis().try_into().unwrap_or(u64::MAX),
                    },
                ));
                tokio::time::sleep(delay).await;
            }
            result => {
                if let Err(CompactionError::Model(error)) = &result {
                    if let Some(usage) = error.usage().copied() {
                        on_event(CompactorSamplingEvent::AttemptUsage { attempt, usage });
                    }
                }
                return result.map(|sample| (attempt, sample));
            }
        }
    }
    Err(CompactionError::Failed(
        "no compaction attempt configured".into(),
    ))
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
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)(ModelSamplingEvent::Sent);
    }
    fn observe(&mut self, update: crate::model::ModelContentUpdate) {
        self.events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)(
            ModelSamplingEvent::Content {
                attempt: self.attempt,
                update,
            },
        );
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
    let emit = |event| {
        events
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)(event)
    };
    let Some(timing) = timing else {
        emit(ModelSamplingEvent::Started(1));
        return diagnostics::sample(
            model,
            request.clone(),
            &mut AttemptContent {
                events: &events,
                attempt: 1,
            },
            1,
        )
        .await;
    };
    let deadline_error = || {
        ModelError::new(
            ModelErrorKind::DeadlineExceeded,
            format!(
                "model attempt exceeded the {} ms harness deadline",
                timing.deadline().as_millis()
            ),
        )
    };
    let max_attempts = retry_policy.map_or(1, |policy| policy.max_attempts);
    for attempt in 1..=max_attempts {
        if attempt > 1 {
            emit(ModelSamplingEvent::Trace(TraceEvent::ModelRetryStarted {
                attempt,
            }));
        }
        emit(ModelSamplingEvent::Started(attempt));
        let mut observer = AttemptContent {
            events: &events,
            attempt,
        };
        let (result, late) = timed_attempt(
            diagnostics::sample(model, request.clone(), &mut observer, attempt),
            timing,
            || {
                emit(ModelSamplingEvent::Trace(
                    TraceEvent::ModelWaitThresholdReached {
                        threshold_millis: timing
                            .wait_notice_after()
                            .as_millis()
                            .try_into()
                            .unwrap_or(u64::MAX),
                    },
                ));
            },
        )
        .await
        .map_err(|()| deadline_error())?;
        if late {
            let usage = match result {
                Ok(sample) => sample.into_parts().1,
                Err(error) => error.usage().copied(),
            };
            return Err(deadline_error().with_usage(usage));
        }
        match result {
            Ok(sample) => return Ok(sample),
            Err(error) if error.is_retryable() && attempt < max_attempts => {
                if let Some(usage) = error.usage().copied() {
                    emit(ModelSamplingEvent::AttemptUsage(usage));
                }
                let Some(policy) = retry_policy else {
                    return Err(error);
                };
                let delay = retry_delay(policy, attempt, error.retry_after());
                emit(ModelSamplingEvent::Trace(TraceEvent::ModelRetryScheduled {
                    failed_attempt: attempt,
                    kind: error.kind(),
                    delay_millis: delay.as_millis().try_into().unwrap_or(u64::MAX),
                }));
                tokio::time::sleep(delay).await;
            }
            Err(error) => return Err(error),
        }
    }
    Err(ModelError::new(
        ModelErrorKind::Unavailable,
        "no model attempt configured",
    ))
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
    async fn compactor_exhausted_and_untimed_error_receipts_are_reported() {
        struct FailedCompactor;
        impl Compactor for FailedCompactor {
            async fn compact(&mut self, _: &ModelRequest) -> Result<String, CompactionError> {
                Err(CompactionError::Model(transient(TokenUsage::new(7, 3))))
            }
        }
        for timed in [false, true] {
            let mut observed = vec![];
            let result = sample_compactor(
                &mut FailedCompactor,
                &request(),
                timed.then(|| {
                    ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(5)).unwrap()
                }),
                timed.then(|| ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap()),
                |event| {
                    if let CompactorSamplingEvent::AttemptUsage { attempt, usage } = event {
                        observed.push((attempt, usage));
                    }
                },
            )
            .await;
            assert!(result.is_err());
            let expected = if timed { 2 } else { 1 };
            assert_eq!(observed.len(), expected);
            assert!(
                observed
                    .iter()
                    .all(|(_, usage)| *usage == TokenUsage::new(7, 3))
            );
            assert_eq!(observed.last().unwrap().0, expected as u8);
        }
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
    async fn backoff_does_not_consume_next_attempt_deadline() {
        let usage = TokenUsage::new(10, 2);
        let mut model = Fixture {
            results: VecDeque::from([
                Err(transient(usage)),
                Ok(ModelSample::new(ModelResponse::final_text("done"), None)),
            ]),
            blocking_delay: None,
        };
        let mut observed = vec![];
        let result = sample_model(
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
        .await;
        assert!(result.is_ok());
        assert_eq!(observed, [usage]);
    }
    #[test]
    fn retry_backoff_is_bounded_even_for_large_retry_after() {
        let policy = ModelRetryPolicy::new(3, Duration::from_secs(20)).unwrap();
        for attempt in 1..=3 {
            assert!(
                retry_delay(policy, attempt, Some(Duration::from_secs(999)))
                    <= Duration::from_secs(30)
            );
        }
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
