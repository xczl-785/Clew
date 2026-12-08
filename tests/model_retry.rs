use std::future::{Future, pending};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use codebase_agent::{
    Agent, AgentLimits, Model, ModelError, ModelErrorKind, ModelRequest, ModelRequestTiming,
    ModelResponse, ModelRetryPolicy, ModelRetryPolicyError, SessionIdentity, TraceEvent,
    TurnCancellation, TurnError,
};

mod support;
use support::ScriptedModel;

fn retry_policy() -> ModelRetryPolicy {
    ModelRetryPolicy::new(3, Duration::from_secs(1)).unwrap()
}

#[tokio::test]
async fn safe_facts_reach_turn_error_without_changing_trace_or_history() {
    use codebase_agent::ModelFailureFacts;
    let model = ScriptedModel::fail_with(
        ModelError::new(ModelErrorKind::RequestRejected, "safe HTTP failure")
            .with_facts(ModelFailureFacts::HttpStatus(402)),
    );
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("facts-thread", "facts-session").unwrap(),
    );
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::Model {
            kind: ModelErrorKind::RequestRejected,
            facts: Some(ModelFailureFacts::HttpStatus(402)),
            ..
        })
    ));
    assert!(!format!("{:?}", agent.trace_records()).contains("402"));
    assert_eq!(agent.into_parts().2.entries().len(), 1);
}

#[test]
fn retry_policy_requires_positive_bounds_and_a_total_request_deadline() {
    assert_eq!(
        ModelRetryPolicy::new(0, Duration::from_secs(1)),
        Err(ModelRetryPolicyError::ZeroAttempts)
    );
    assert_eq!(
        ModelRetryPolicy::new(3, Duration::ZERO),
        Err(ModelRetryPolicyError::ZeroBackoff)
    );
    let agent = Agent::new(
        ScriptedModel::respond_with("unused"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "missing-deadline").unwrap(),
    );
    assert_eq!(
        agent.with_model_retry_policy(retry_policy()).err(),
        Some(ModelRetryPolicyError::MissingRequestTiming)
    );
}

#[tokio::test(start_paused = true)]
async fn transient_model_failure_retries_the_same_step_without_new_history_facts() {
    let model = ScriptedModel::from_results([
        Err(ModelError::new(
            ModelErrorKind::RateLimited,
            "temporary 429",
        )),
        Ok(ModelResponse::final_text("answer")),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "retry-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();

    let answer = agent.run_turn("question").await.unwrap();
    assert_eq!(answer.content(), "answer");
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .filter(|record| matches!(record.event(), TraceEvent::ModelRequested { .. }))
            .count(),
        1
    );
    assert!(agent.trace_records().iter().any(|record| matches!(
        record.event(),
        TraceEvent::ModelRetryScheduled {
            failed_attempt: 1,
            kind: ModelErrorKind::RateLimited,
            delay_millis: 1000
        }
    )));
    assert!(
        agent
            .trace_records()
            .iter()
            .any(|record| matches!(record.event(), TraceEvent::ModelRetryStarted { attempt: 2 }))
    );
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(model.received_requests()[0], model.received_requests()[1]);
    assert_eq!(history.entries().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn retry_exhaustion_stops_after_three_attempts_and_one_failed_turn() {
    let model = ScriptedModel::from_results((0..4).map(|_| {
        Err(ModelError::new(
            ModelErrorKind::RateLimited,
            "temporary 429",
        ))
    }));
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "exhausted-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    assert_eq!(
        agent.run_turn("question").await,
        Err(TurnError::Model {
            kind: ModelErrorKind::RateLimited,
            reason: None,
            diagnostic: "temporary 429".to_owned(),
            facts: None,
        })
    );
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .filter(|record| matches!(record.event(), TraceEvent::ModelRetryScheduled { .. }))
            .count(),
        2
    );
    assert_eq!(agent.into_model().received_requests().len(), 3);
}

#[tokio::test]
async fn rejected_reasoning_reason_reaches_turn_error_without_retry() {
    use codebase_agent::{ModelErrorReason, ModelFailureFacts};
    let model = ScriptedModel::fail_with(
        ModelError::with_reason(
            ModelErrorKind::RequestRejected,
            ModelErrorReason::UnsupportedReasoningEffort,
            "safe reasoning rejection",
        )
        .with_facts(ModelFailureFacts::HttpStatus(400)),
    );
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("reason-thread", "reason-session").unwrap(),
    );
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::Model {
            reason: Some(ModelErrorReason::UnsupportedReasoningEffort),
            facts: Some(ModelFailureFacts::HttpStatus(400)),
            ..
        })
    ));
    assert_eq!(agent.into_model().received_requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn nontransient_model_error_is_not_retried() {
    let model = ScriptedModel::from_results([
        Err(ModelError::new(
            ModelErrorKind::Authentication,
            "bad credential",
        )),
        Ok(ModelResponse::final_text("must not be sampled")),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "nontransient-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::Model {
            kind: ModelErrorKind::Authentication,
            ..
        })
    ));
    assert_eq!(agent.into_model().received_requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn only_explicitly_transient_unavailable_errors_are_retried() {
    for (error, expected_attempts) in [
        (
            ModelError::new(ModelErrorKind::Unavailable, "unclassified"),
            1,
        ),
        (
            ModelError::transient(ModelErrorKind::Unavailable, "transport failed"),
            2,
        ),
    ] {
        let model =
            ScriptedModel::from_results([Err(error), Ok(ModelResponse::final_text("answer"))]);
        let mut agent = Agent::new(
            model,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("retry-thread", format!("unavailable-{expected_attempts}"))
                .unwrap(),
        )
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
        )
        .with_model_retry_policy(retry_policy())
        .unwrap();
        let _ = agent.run_turn("question").await;
        assert_eq!(
            agent.into_model().received_requests().len(),
            expected_attempts
        );
    }
}

#[tokio::test(start_paused = true)]
async fn transient_annotation_never_overrides_permanent_error_classes() {
    let model = ScriptedModel::from_results([
        Err(ModelError::transient(
            ModelErrorKind::InvalidResponse,
            "malformed result",
        )),
        Ok(ModelResponse::final_text("must not be sampled")),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "invalid-response-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    assert!(matches!(
        agent.run_turn("question").await,
        Err(TurnError::Model {
            kind: ModelErrorKind::InvalidResponse,
            ..
        })
    ));
    assert_eq!(agent.into_model().received_requests().len(), 1);
}

struct FirstFailureThenPending {
    attempts: Arc<AtomicUsize>,
}

impl Model for FirstFailureThenPending {
    fn sample(
        &mut self,
        _request: ModelRequest,
    ) -> impl Future<Output = Result<ModelResponse, ModelError>> + Send {
        let attempt = self.attempts.fetch_add(1, Ordering::SeqCst);
        async move {
            if attempt == 0 {
                Err(ModelError::new(
                    ModelErrorKind::RateLimited,
                    "temporary 429",
                ))
            } else {
                pending().await
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn total_deadline_covers_retry_wait_and_the_next_attempt() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let mut agent = Agent::new(
        FirstFailureThenPending {
            attempts: attempts.clone(),
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "deadline-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_millis(500), Duration::from_millis(1500)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    let task = tokio::spawn(async move { agent.run_turn("question").await });
    tokio::time::advance(Duration::from_millis(1500)).await;
    let result = task.await.unwrap();
    assert!(matches!(
        result,
        Err(TurnError::Model {
            kind: ModelErrorKind::DeadlineExceeded,
            ..
        })
    ));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn deadline_during_backoff_prevents_the_second_attempt() {
    let model = ScriptedModel::from_results([
        Err(ModelError::new(
            ModelErrorKind::RateLimited,
            "temporary 429",
        )),
        Ok(ModelResponse::final_text("must not be sampled")),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "backoff-deadline-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_millis(100), Duration::from_millis(750)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    let result = agent.run_turn("question").await;
    assert!(matches!(
        result,
        Err(TurnError::Model {
            kind: ModelErrorKind::DeadlineExceeded,
            ..
        })
    ));
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .filter(|record| matches!(record.event(), TraceEvent::ModelWaitThresholdReached { .. }))
            .count(),
        1
    );
    assert_eq!(agent.into_model().received_requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn cancellation_during_retry_wait_prevents_a_new_attempt() {
    let cancellation = TurnCancellation::new();
    let signal = cancellation.clone();
    let model = ScriptedModel::from_results([
        Err(ModelError::new(
            ModelErrorKind::RateLimited,
            "temporary 429",
        )),
        Ok(ModelResponse::final_text("must not be sampled")),
    ]);
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "cancel-session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    let task = tokio::spawn(async move {
        let result = agent.run_turn_with_cancellation("question", &signal).await;
        (result, agent)
    });
    tokio::time::advance(Duration::from_millis(100)).await;
    cancellation.cancel();
    let (result, agent) = task.await.unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    assert_eq!(agent.into_model().received_requests().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn cancellation_during_second_model_attempt_stops_the_step() {
    let attempts = Arc::new(AtomicUsize::new(0));
    let cancellation = TurnCancellation::new();
    let signal = cancellation.clone();
    let mut agent = Agent::new(
        FirstFailureThenPending {
            attempts: attempts.clone(),
        },
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("retry-thread", "cancel-active-attempt").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_secs(5), Duration::from_secs(20)).unwrap(),
    )
    .with_model_retry_policy(retry_policy())
    .unwrap();
    let task = tokio::spawn(async move {
        let result = agent.run_turn_with_cancellation("question", &signal).await;
        (result, agent)
    });
    for _ in 0..20 {
        if attempts.load(Ordering::SeqCst) == 2 {
            break;
        }
        tokio::time::advance(Duration::from_millis(100)).await;
    }
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    cancellation.cancel();
    let (result, agent) = task.await.unwrap();
    assert_eq!(result, Err(TurnError::Cancelled));
    assert_eq!(attempts.load(Ordering::SeqCst), 2);
    assert!(
        !agent
            .trace_records()
            .iter()
            .any(|record| matches!(record.event(), TraceEvent::ModelFailed { .. }))
    );
}
