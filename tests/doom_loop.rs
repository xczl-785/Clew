mod support;
use clew::{
    Agent, AgentLimits, ModelResponse, ProviderCallId, ScriptedTool, SessionIdentity,
    ToolCallIntent, ToolResult, TraceEvent, TurnError,
};
use support::ScriptedModel;
fn call(id: usize, command: &str) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(format!("call-{id}")),
        "run_command",
        format!(r#"{{"command":"{command}"}}"#),
    ))
}
#[tokio::test]
async fn same_operation_is_warned_then_paused_without_dispatching_fourth_call() {
    let model = ScriptedModel::from_responses(
        (0..4)
            .map(|i| call(i, "git status"))
            .chain([ModelResponse::final_text("continued by user")]),
    );
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("same result")),
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    );
    assert_eq!(
        agent.run_turn("inspect").await,
        Err(TurnError::RepeatedToolCalls)
    );
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .filter(|r| matches!(r.event(), TraceEvent::ToolStarted { .. }))
            .count(),
        3
    );
    assert_eq!(
        agent
            .run_turn("continue with my confirmation")
            .await
            .unwrap()
            .content(),
        "continued by user"
    );
    let model = agent.into_model();
    assert!(
        model.received_requests()[3]
            .instructions()
            .contains("three consecutive times")
    );
    assert!(
        !model.received_requests()[4]
            .instructions()
            .contains("three consecutive times")
    );
}
#[tokio::test]
async fn changing_approach_after_warning_keeps_running() {
    let model = ScriptedModel::from_responses(
        (0..3)
            .map(|i| call(i, "git status"))
            .chain([call(3, "git diff"), ModelResponse::final_text("resolved")]),
    );
    let mut agent = Agent::with_tool_executor(
        model,
        ScriptedTool::respond_with(ToolResult::success("result")),
        AgentLimits::new(1, 1000000).unwrap(),
        SessionIdentity::new("t", "s").unwrap(),
    );
    assert_eq!(
        agent.run_turn("inspect").await.unwrap().content(),
        "resolved"
    );
}
