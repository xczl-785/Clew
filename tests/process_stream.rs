use codebase_agent::{
    Agent, AgentLimits, AssistantState, Model, ModelContentObserver, ModelContentUpdate,
    ModelError, ModelErrorKind, ModelProcessMessage, ModelRequest, ModelRequestTiming,
    ModelResponse, ModelRetryPolicy, ModelSample, ObservationDeliveryError, RunObservation,
    RunObserver, SessionIdentity, TraceEvent, TurnCancellation, TurnError,
};
use std::sync::{Arc, Mutex};
use std::time::Duration;

struct StreamingModel {
    requests: usize,
    fail_first: bool,
    cancel: Option<TurnCancellation>,
}
impl Model for StreamingModel {
    async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
        unreachable!("observed sampling required")
    }
    async fn sample_observed(
        &mut self,
        _: ModelRequest,
        observer: &mut dyn ModelContentObserver,
    ) -> Result<ModelSample, ModelError> {
        self.requests += 1;
        observer.observe(ModelContentUpdate::ProcessSnapshot(vec![
            ModelProcessMessage {
                output_index: 3,
                content: "checking".into(),
                process_index: None,
            },
        ]));
        if let Some(cancel) = &self.cancel {
            cancel.cancel();
        }
        if self.fail_first && self.requests == 1 {
            return Err(ModelError::transient(
                ModelErrorKind::Unavailable,
                "retry fixture",
            ));
        }
        observer.observe(ModelContentUpdate::ProcessSnapshot(vec![
            ModelProcessMessage {
                output_index: 3,
                content: "checking done".into(),
                process_index: Some(1),
            },
        ]));
        Ok(ModelSample::without_usage(
            ModelResponse::final_text("answer").with_state(AssistantState {
                process_messages: vec![String::new(), "checking done".into()],
                ..Default::default()
            }),
        ))
    }
}
#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<RunObservation>>>);
impl RunObserver for Recorder {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        self.0.lock().unwrap().push(event.clone());
        Ok(())
    }
}

#[tokio::test]
async fn process_stream_maps_source_identity_to_canonical_commit_after_acceptance() {
    for fail_first in [false, true] {
        let recorder = Recorder::default();
        let mut agent = Agent::new(
            StreamingModel {
                requests: 0,
                fail_first,
                cancel: None,
            },
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("thread", "session").unwrap(),
        )
        .with_run_observer(recorder.clone())
        .with_model_request_timing(
            ModelRequestTiming::new(Duration::from_secs(1), Duration::from_secs(3)).unwrap(),
        )
        .with_model_retry_policy(ModelRetryPolicy::new(2, Duration::from_millis(1)).unwrap())
        .unwrap();
        assert_eq!(
            agent.run_turn("question").await.unwrap().content(),
            "answer"
        );
        let events = recorder.0.lock().unwrap();
        let snapshots = events
            .iter()
            .filter_map(|event| match event {
                RunObservation::ProcessSnapshot { scope, messages } => Some((scope, messages)),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(snapshots.len(), if fail_first { 3 } else { 2 });
        assert_eq!(snapshots[0].1[0].message_id, None);
        let last = snapshots.last().unwrap();
        assert_eq!(last.0.attempt, if fail_first { 2 } else { 1 });
        assert_eq!(last.1[0].output_index, 3);
        assert_eq!(last.1[0].message_id.as_deref(), Some("step-1-process-1"));
        let accepted = events.iter().position(|event| matches!(event, RunObservation::Trace(record) if matches!(record.event(), TraceEvent::ModelReturnedFinalAnswer))).unwrap();
        let committed = events.iter().position(|event| matches!(event, RunObservation::AssistantProcessMessageCommitted { message_id, content, .. } if message_id == "step-1-process-1" && content == "checking done")).unwrap();
        assert!(events[..accepted].iter().any(|event| matches!(event, RunObservation::ProcessSnapshot { messages, .. } if messages[0].message_id.is_some())));
        assert!(committed > accepted);
        assert_eq!(
            events
                .iter()
                .filter(|event| matches!(
                    event,
                    RunObservation::AssistantProcessMessageCommitted { .. }
                ))
                .count(),
            1
        );
    }
}

#[tokio::test]
async fn process_stream_cancelled_candidate_never_commits_even_after_terminal_mapping() {
    let recorder = Recorder::default();
    let cancellation = TurnCancellation::new();
    let mut agent = Agent::new(
        StreamingModel {
            requests: 0,
            fail_first: false,
            cancel: Some(cancellation.clone()),
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(recorder.clone());
    assert!(matches!(
        agent
            .run_turn_with_cancellation("question", &cancellation)
            .await,
        Err(TurnError::Cancelled)
    ));
    let events = recorder.0.lock().unwrap();
    assert!(events.iter().any(|event| matches!(event, RunObservation::ProcessSnapshot { messages, .. } if messages[0].message_id.is_some())));
    assert!(!events.iter().any(|event| matches!(
        event,
        RunObservation::AssistantProcessMessageCommitted { .. }
    )));
    assert!(events.iter().any(|event| matches!(event, RunObservation::Trace(record) if matches!(record.event(), TraceEvent::TurnCancelled))));
}
