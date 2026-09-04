use codebase_agent::{
    Agent, AgentLimits, AgentLimitsError, ModelResponse, ProviderCallId, ScriptedTool,
    SessionIdentity, ToolCallIntent, ToolResult, TraceEvent, TurnError, TurnFailureKind,
};

mod support;
use support::ScriptedModel;

fn tool_call(provider_id: &str) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(provider_id),
        "read_file",
        r#"{"path":"src/main.rs","start_line":1,"end_line":1}"#,
    ))
}

#[tokio::test]
async fn a_final_answer_on_the_last_allowed_model_request_completes_the_turn() {
    let model = ScriptedModel::from_responses([
        tool_call("provider-call-1"),
        ModelResponse::final_text("done"),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::success("evidence"));
    let limits = AgentLimits::new(2, 16, 1, 1024 * 1024).unwrap();
    let identity = SessionIdentity::new("test-thread", "exact-limit-session").unwrap();
    let mut agent = Agent::with_tool_executor(model, tool, limits, identity);

    let answer = agent
        .run_turn("finish exactly at the limit")
        .await
        .expect("the last allowed model request may complete normally");

    assert_eq!(answer.content(), "done");
    assert_eq!(agent.into_model().received_requests().len(), 2);
}

#[tokio::test]
async fn exceeding_the_budget_fails_before_another_model_request() {
    let model = ScriptedModel::from_responses([
        tool_call("provider-call-1"),
        tool_call("provider-call-2"),
        ModelResponse::final_text("must not be sampled"),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::success("first output"));
    let limits = AgentLimits::new(2, 16, 1, 1024 * 1024).unwrap();
    let identity = SessionIdentity::new("test-thread", "exceeded-limit-session").unwrap();
    let mut agent = Agent::with_tool_executor(model, tool, limits, identity);

    let error = agent
        .run_turn("keep calling tools")
        .await
        .expect_err("a third model request must not start");

    assert_eq!(
        error,
        TurnError::ModelRequestLimitExceeded { limit: 2, used: 2 }
    );
    assert!(matches!(
        agent
            .trace_records()
            .iter()
            .rev()
            .take(2)
            .map(|record| record.event())
            .collect::<Vec<_>>()
            .as_slice(),
        [
            TraceEvent::TurnFailed {
                kind: TurnFailureKind::ModelRequestLimit
            },
            TraceEvent::ModelRequestLimitReached { limit: 2, used: 2 }
        ]
    ));

    let (model, tool, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(tool.received_invocations().len(), 2);
    assert_eq!(history.entries().len(), 5);
}

#[test]
fn zero_model_requests_is_rejected_as_invalid_configuration() {
    assert_eq!(
        AgentLimits::new(0, 16, 1, 1024 * 1024),
        Err(AgentLimitsError::ZeroModelRequestLimit)
    );
}
