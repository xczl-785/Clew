use codebase_agent::{
    Agent, AgentLimits, AgentLimitsError, HistoryEntry, ModelResponse, ProviderCallId,
    ScriptedTool, SessionIdentity, ToolCallIntent, ToolResult, TraceEvent, TurnError,
    TurnFailureKind,
};

mod support;
use support::ScriptedModel;

fn intent(provider_call_id: &str, tool_name: &str) -> ToolCallIntent {
    ToolCallIntent::new(ProviderCallId::new(provider_call_id), tool_name, "{}")
}

#[tokio::test]
async fn records_one_model_batch_then_executes_every_call_serially_in_model_order() {
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_calls([
            intent("provider-call-a", "first_tool"),
            intent("provider-call-b", "second_tool"),
        ])
        .unwrap(),
        ModelResponse::final_text("done"),
    ]);
    let tool = ScriptedTool::from_results([
        ToolResult::success("first output"),
        ToolResult::success("second output"),
    ]);
    let identity = SessionIdentity::new("test-thread", "batch-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(2, 4, 1, 1024 * 1024).unwrap(),
        identity,
    );

    let answer = agent.run_turn("run both").await.unwrap();
    assert_eq!(answer.content(), "done");

    let events = agent
        .trace_records()
        .iter()
        .map(|record| record.event())
        .collect::<Vec<_>>();
    assert!(matches!(
        events[2],
        TraceEvent::ModelReturnedToolCalls { count: 2 }
    ));
    let first_tool_started = events
        .iter()
        .position(|event| matches!(event, TraceEvent::ToolStarted { .. }))
        .unwrap();
    assert_eq!(
        events[..first_tool_started]
            .iter()
            .filter(|event| matches!(event, TraceEvent::CallRecorded { .. }))
            .count(),
        2
    );

    let (model, tool, history) = agent.into_parts();
    let invocations = tool.received_invocations();
    assert_eq!(invocations.len(), 2);
    assert_eq!(invocations[0].tool_name(), "first_tool");
    assert_eq!(invocations[1].tool_name(), "second_tool");

    let HistoryEntry::FunctionCallBatch(batch) = &history.entries()[1] else {
        panic!("the provider response must remain one history batch");
    };
    assert_eq!(batch.calls().len(), 2);
    assert!(matches!(
        history.entries()[2],
        HistoryEntry::FunctionCallOutput(_)
    ));
    assert!(matches!(
        history.entries()[3],
        HistoryEntry::FunctionCallOutput(_)
    ));

    let second_request = &model.received_requests()[1];
    assert!(matches!(
        second_request.history()[1],
        HistoryEntry::FunctionCallBatch(_)
    ));
}

#[tokio::test]
async fn a_recoverable_failure_does_not_cancel_later_calls_in_the_batch() {
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_calls([
            intent("provider-call-a", "missing_tool"),
            intent("provider-call-b", "working_tool"),
        ])
        .unwrap(),
        ModelResponse::final_text("adapted"),
    ]);
    let tool = ScriptedTool::from_results([
        ToolResult::failure("first failed"),
        ToolResult::success("second succeeded"),
    ]);
    let identity = SessionIdentity::new("test-thread", "failure-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(2, 4, 1, 1024 * 1024).unwrap(),
        identity,
    );

    let answer = agent.run_turn("keep going").await.unwrap();
    assert_eq!(answer.content(), "adapted");
    assert_eq!(agent.into_parts().1.received_invocations().len(), 2);
}

#[tokio::test]
async fn rejects_an_entire_batch_before_execution_when_the_turn_tool_budget_is_exceeded() {
    let model = ScriptedModel::from_responses([ModelResponse::tool_calls([
        intent("provider-call-a", "first_tool"),
        intent("provider-call-b", "second_tool"),
    ])
    .unwrap()]);
    let tool = ScriptedTool::from_results([
        ToolResult::success("must not run"),
        ToolResult::success("must not run"),
    ]);
    let identity = SessionIdentity::new("test-thread", "budget-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(2, 1, 1, 1024 * 1024).unwrap(),
        identity,
    );

    let error = agent.run_turn("too many").await.unwrap_err();
    assert_eq!(
        error,
        TurnError::ToolCallLimitExceeded {
            limit: 1,
            used: 0,
            requested: 2,
        }
    );
    assert!(matches!(
        agent.trace_records()[3].event(),
        TraceEvent::ToolCallLimitReached {
            limit: 1,
            used: 0,
            requested: 2,
        }
    ));
    assert!(matches!(
        agent.trace_records().last().unwrap().event(),
        TraceEvent::TurnFailed {
            kind: TurnFailureKind::ToolCallLimit,
        }
    ));
    assert!(agent.into_parts().1.received_invocations().is_empty());
}

#[tokio::test]
async fn tool_call_budget_accumulates_across_model_steps() {
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(intent("provider-call-a", "first_tool")),
        ModelResponse::tool_call(intent("provider-call-b", "second_tool")),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::success("first output"));
    let identity = SessionIdentity::new("test-thread", "cumulative-budget-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(3, 1, 1, 1024 * 1024).unwrap(),
        identity,
    );

    let error = agent.run_turn("two steps").await.unwrap_err();
    assert_eq!(
        error,
        TurnError::ToolCallLimitExceeded {
            limit: 1,
            used: 1,
            requested: 1,
        }
    );
    assert_eq!(agent.into_parts().1.received_invocations().len(), 1);
}

#[test]
fn validates_tool_and_parallel_limits_explicitly() {
    assert_eq!(
        AgentLimits::new(1, 0, 1, 1024 * 1024),
        Err(AgentLimitsError::ZeroToolCallLimit)
    );
    assert_eq!(
        AgentLimits::new(1, 1, 0, 1024 * 1024),
        Err(AgentLimitsError::ZeroParallelToolCallLimit)
    );
    assert_eq!(
        AgentLimits::new(1, 1, 2, 1024 * 1024),
        Err(AgentLimitsError::UnsupportedParallelToolCallLimit { maximum: 1 })
    );
    assert_eq!(
        AgentLimits::new(1, 1, 1, 0),
        Err(AgentLimitsError::ZeroModelRequestByteLimit)
    );
}
