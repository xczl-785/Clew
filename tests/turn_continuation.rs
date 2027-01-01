use clew::{
    Agent, AgentLimits, HistoryEntry, ModelRequest, ModelResponse, ProviderCallId, ScriptedTool,
    SessionIdentity, ToolCallIntent, ToolResult, TraceEvent, TurnError, TurnFailureKind,
};

mod support;
use support::ScriptedModel;

fn batch(step: usize, count: usize) -> ModelResponse {
    ModelResponse::tool_calls((0..count).map(|call| {
        ToolCallIntent::new(
            ProviderCallId::new(format!("provider-{step}-{call}")),
            "read_file",
            format!(r#"{{"path":"file-{step}-{call}.rs"}}"#),
        )
    }))
    .unwrap()
}

#[tokio::test]
async fn continues_past_former_request_and_tool_limits_until_the_model_finishes() {
    let responses = (0..10)
        .map(|step| batch(step, 3))
        .chain([ModelResponse::final_text("evidence complete")]);
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses(responses),
        ScriptedTool::respond_with(ToolResult::success("evidence")),
        AgentLimits::new(1, 256 * 1024).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );

    assert_eq!(
        agent.run_turn("inspect").await.unwrap().content(),
        "evidence complete"
    );
    let (model, tools, _) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 11);
    assert_eq!(tools.received_invocations().len(), 30);
    // The final request sees every accepted batch and its actual outputs.
    assert_eq!(model.received_requests()[10].history().len(), 41);
}

#[tokio::test]
async fn a_large_batch_is_not_rejected_by_the_former_tool_limit() {
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([batch(0, 20), ModelResponse::final_text("done")]),
        ScriptedTool::respond_with(ToolResult::success("evidence")),
        AgentLimits::new(1, 256 * 1024).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    assert_eq!(agent.run_turn("inspect").await.unwrap().content(), "done");
    assert_eq!(agent.into_parts().1.received_invocations().len(), 20);
}

#[tokio::test]
async fn growing_context_stops_before_resampling_and_preserves_the_completed_batch() {
    // Admit the initial request regardless of prompt length, then overflow on tool output.
    let limit_bytes = ModelRequest::new(
        include_str!("../src/prompts/coding.md").to_owned(),
        vec![HistoryEntry::UserMessage("inspect".to_owned())],
        Vec::new(),
    )
    .encoded_size_bytes()
        + 1024;
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([batch(0, 2), ModelResponse::final_text("must not sample")]),
        ScriptedTool::respond_with(ToolResult::success("x".repeat(2048))),
        AgentLimits::new(1, limit_bytes).unwrap(),
        SessionIdentity::new("thread", "session").unwrap(),
    );
    assert!(matches!(
        agent.run_turn("inspect").await,
        Err(TurnError::ContextLimitExceeded { limit_bytes: limit, actual_bytes }) if limit == limit_bytes && actual_bytes > limit
    ));
    assert!(matches!(
        agent.trace_records().last().unwrap().event(),
        TraceEvent::TurnFailed {
            kind: TurnFailureKind::ContextLimit
        }
    ));
    let (model, tools, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(tools.received_invocations().len(), 2);
    assert_eq!(history.entries().len(), 4);
}
