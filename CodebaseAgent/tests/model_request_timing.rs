use std::future::{Future, pending};
use std::time::Duration;

use codebase_agent::{
    Agent, AgentLimits, Model, ModelErrorKind, ModelRequest, ModelRequestTiming,
    ModelRequestTimingError, SessionIdentity, TraceEvent, TurnError,
};

mod support;
use support::ScriptedModel;

struct PendingModel;

impl Model for PendingModel {
    fn sample(
        &mut self,
        _request: ModelRequest,
    ) -> impl Future<Output = Result<codebase_agent::ModelResponse, codebase_agent::ModelError>> + Send
    {
        pending()
    }
}

#[tokio::test(start_paused = true)]
async fn request_deadline_fails_the_turn_after_recording_the_wait_threshold() {
    let timing =
        ModelRequestTiming::new(Duration::from_secs(30), Duration::from_secs(300)).unwrap();
    let identity = SessionIdentity::new("timing-thread", "timing-session").unwrap();
    let mut agent = Agent::new(
        PendingModel,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_model_request_timing(timing);

    let task = tokio::spawn(async move {
        let result = agent.run_turn("wait forever").await;
        (result, agent)
    });
    tokio::time::advance(Duration::from_secs(30)).await;
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_secs(270)).await;

    let (result, agent) = task.await.unwrap();
    assert_eq!(
        result,
        Err(TurnError::Model {
            kind: ModelErrorKind::DeadlineExceeded,
            reason: None,
            diagnostic: "model request exceeded the 300000 ms harness deadline".to_owned(),
            facts: None,
        })
    );
    assert!(agent.trace_records().iter().any(|record| {
        matches!(
            record.event(),
            TraceEvent::ModelWaitThresholdReached {
                threshold_millis: 30_000
            }
        )
    }));
    assert!(agent.trace_records().iter().any(|record| {
        matches!(
            record.event(),
            TraceEvent::ModelFailed {
                kind: ModelErrorKind::DeadlineExceeded,
                reason: None,
            }
        )
    }));
}

#[tokio::test(start_paused = true)]
async fn response_before_the_threshold_does_not_record_a_wait_event() {
    let timing =
        ModelRequestTiming::new(Duration::from_secs(30), Duration::from_secs(300)).unwrap();
    let identity = SessionIdentity::new("timing-thread", "fast-session").unwrap();
    let mut agent = Agent::new(
        ScriptedModel::respond_with("done"),
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity,
    )
    .with_model_request_timing(timing);

    let answer = agent.run_turn("finish quickly").await.unwrap();

    assert_eq!(answer.content(), "done");
    assert!(
        !agent.trace_records().iter().any(|record| {
            matches!(record.event(), TraceEvent::ModelWaitThresholdReached { .. })
        })
    );
}

#[test]
fn timing_configuration_requires_two_ordered_positive_thresholds() {
    assert_eq!(
        ModelRequestTiming::new(Duration::ZERO, Duration::from_secs(1)),
        Err(ModelRequestTimingError::ZeroWaitNotice)
    );
    assert_eq!(
        ModelRequestTiming::new(Duration::from_secs(1), Duration::ZERO),
        Err(ModelRequestTimingError::ZeroDeadline)
    );
    assert_eq!(
        ModelRequestTiming::new(Duration::from_secs(2), Duration::from_secs(1)),
        Err(ModelRequestTimingError::WaitNoticeNotBeforeDeadline)
    );
}
