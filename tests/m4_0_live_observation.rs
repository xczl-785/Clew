use std::collections::VecDeque;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use codebase_agent::{
    Agent, AgentLimits, Model, ModelError, ModelRequest, ModelRequestTiming, ModelResponse,
    ObservationDeliveryError, ProviderCallId, RunObservation, RunObserver, ScriptedTool,
    SessionIdentity, ToolCallIntent, ToolResult, TraceEvent,
};

struct DelayedModel {
    delay: Duration,
    response: Option<ModelResponse>,
}

impl Model for DelayedModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        tokio::time::sleep(self.delay).await;
        Ok(self.response.take().expect("the model is sampled once"))
    }
}

struct DeterministicModel(VecDeque<ModelResponse>);

impl Model for DeterministicModel {
    async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
        Ok(self
            .0
            .pop_front()
            .expect("the deterministic model has another response"))
    }
}

#[derive(Clone, Default)]
struct RecordingObserver(Arc<Mutex<Vec<RunObservation>>>);

impl RunObserver for RecordingObserver {
    fn observe(&mut self, observation: &RunObservation) -> Result<(), ObservationDeliveryError> {
        self.0.lock().unwrap().push(observation.clone());
        Ok(())
    }
}

struct RejectingObserver;

impl RunObserver for RejectingObserver {
    fn observe(&mut self, _observation: &RunObservation) -> Result<(), ObservationDeliveryError> {
        Err(ObservationDeliveryError)
    }
}

#[tokio::test(start_paused = true)]
async fn wait_threshold_is_observed_while_the_model_request_is_still_running() {
    let observer = RecordingObserver::default();
    let observations = observer.0.clone();
    let model = DelayedModel {
        delay: Duration::from_millis(100),
        response: Some(ModelResponse::final_text("done")),
    };
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 16, 1, 1024 * 1024).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_model_request_timing(
        ModelRequestTiming::new(Duration::from_millis(10), Duration::from_secs(1)).unwrap(),
    )
    .with_run_observer(observer);

    let turn = tokio::spawn(async move { agent.run_turn("question").await });
    tokio::task::yield_now().await;
    tokio::time::advance(Duration::from_millis(10)).await;
    tokio::task::yield_now().await;

    {
        let observed = observations.lock().unwrap();
        let wait_index = observed
            .iter()
            .position(|observation| {
                matches!(
                    observation,
                    RunObservation::Trace(record)
                        if matches!(record.event(), TraceEvent::ModelWaitThresholdReached { .. })
                )
            })
            .expect("the wait threshold must be delivered before the model returns");
        assert!(!observed[wait_index + 1..].iter().any(|observation| {
            matches!(
                observation,
                RunObservation::Trace(record)
                    if matches!(record.event(), TraceEvent::ModelReturnedFinalAnswer)
            )
        }));
    }

    tokio::time::advance(Duration::from_millis(90)).await;
    assert_eq!(turn.await.unwrap().unwrap().content(), "done");
}

#[tokio::test]
async fn observer_delivery_failure_does_not_change_the_turn_result_or_memory_trace() {
    let model = DeterministicModel(VecDeque::from([ModelResponse::final_text("done")]));
    let mut agent = Agent::new(
        model,
        AgentLimits::new(1, 16, 1, 1024 * 1024).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(RejectingObserver);

    let answer = agent.run_turn("question").await.unwrap();

    assert_eq!(answer.content(), "done");
    assert!(matches!(
        agent.trace_records().last().map(|record| record.event()),
        Some(TraceEvent::TurnCompleted)
    ));
}

#[tokio::test]
async fn local_tool_details_are_observed_without_entering_the_core_trace() {
    let private_arguments = r#"{"path":"private.rs"}"#;
    let private_output = "private output";
    let model = DeterministicModel(VecDeque::from([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call"),
            "read_file",
            private_arguments,
        )),
        ModelResponse::final_text("done"),
    ]));
    let observer = RecordingObserver::default();
    let observations = observer.0.clone();
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success(private_output)),
        AgentLimits::new(2, 16, 1, 1024 * 1024).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    )
    .with_run_observer(observer);

    agent.run_turn("question").await.unwrap();

    let observations = observations.lock().unwrap();
    assert!(observations.iter().any(|observation| {
        matches!(
            observation,
            RunObservation::ToolInvocation { arguments, .. } if arguments == private_arguments
        )
    }));
    assert!(observations.iter().any(|observation| {
        matches!(
            observation,
            RunObservation::ToolOutput { content, .. } if content == private_output
        )
    }));
    let trace = format!("{:?}", agent.trace_records());
    assert!(!trace.contains(private_arguments));
    assert!(!trace.contains(private_output));
}
