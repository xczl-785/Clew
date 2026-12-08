use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, ScriptedTool, SessionIdentity,
    ToolCallIntent, ToolOutcome, ToolResult, TraceEvent,
};

mod support;
use support::ScriptedModel;

fn identity(session_id: &str) -> SessionIdentity {
    SessionIdentity::new("test-thread", session_id).unwrap()
}

#[tokio::test]
async fn agent_records_call_before_output_and_samples_again() {
    let question = "main 函数在哪里？";
    let arguments = r#"{"path":"src/main.rs"}"#;
    let expected_answer = "main 函数位于 src/main.rs。";
    let provider_call_id = ProviderCallId::new("provider-call-1");
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            provider_call_id.clone(),
            "read_file",
            arguments,
        )),
        ModelResponse::final_text(expected_answer),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::success("fn main() {}"));
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("successful-loop"),
    );

    let answer = agent
        .run_turn(question)
        .await
        .expect("a successful tool result should continue to a final answer");

    assert_eq!(answer.content(), expected_answer);

    let call_id = match agent.trace_records()[3].event() {
        TraceEvent::CallIdAllocated {
            call_id,
            provider_call_id: recorded_provider_call_id,
        } => {
            assert_eq!(recorded_provider_call_id, &provider_call_id);
            *call_id
        }
        other => panic!("expected CallIdAllocated, got {other:?}"),
    };
    assert_eq!(call_id.value(), 1);
    assert_eq!(
        agent
            .trace_records()
            .iter()
            .map(|record| record.event().clone())
            .collect::<Vec<_>>(),
        [
            TraceEvent::TurnStarted {
                task_kind: codebase_agent::TaskKind::Regular
            },
            TraceEvent::ModelRequested { history_len: 1 },
            TraceEvent::ModelReturnedToolCalls { count: 1 },
            TraceEvent::CallIdAllocated {
                call_id,
                provider_call_id: provider_call_id.clone(),
            },
            TraceEvent::CallRecorded { call_id },
            TraceEvent::ToolQueued {
                call_id,
                batch_position: 1,
                concurrency: codebase_agent::ToolConcurrency::Shared,
                parallel_limit: Some(1),
                execution_capacity: None,
            },
            TraceEvent::ToolAdmitted {
                call_id,
                batch_in_flight: 1
            },
            TraceEvent::ToolStarted {
                call_id,
                tool_name: "read_file".to_owned(),
            },
            TraceEvent::ToolFinished {
                call_id,
                outcome: ToolOutcome::Success,
            },
            TraceEvent::OutputRecorded { call_id },
            TraceEvent::ModelRequested { history_len: 3 },
            TraceEvent::ModelReturnedFinalAnswer,
            TraceEvent::TurnCompleted,
        ]
    );

    let (model, tool, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 2);
    assert_eq!(tool.received_invocations().len(), 1);

    let entries = history.entries();
    assert!(matches!(
        &entries[0],
        HistoryEntry::UserMessage(content) if content == question
    ));

    let call = match &entries[1] {
        HistoryEntry::FunctionCallBatch(batch) => &batch.calls()[0],
        other => panic!("expected FunctionCallBatch, got {other:?}"),
    };
    assert_eq!(call.id().value(), 1);
    assert_eq!(call.provider_call_id(), &provider_call_id);
    assert_eq!(call.tool_name(), "read_file");
    assert_eq!(call.arguments(), arguments);
    assert_eq!(tool.received_invocations()[0].tool_name(), "read_file");
    assert_eq!(tool.received_invocations()[0].arguments(), arguments);

    let output = match &entries[2] {
        HistoryEntry::FunctionCallOutput(output) => output,
        other => panic!("expected FunctionCallOutput, got {other:?}"),
    };
    assert_eq!(output.call_id(), call.id());
    assert!(!output.is_error());
    assert_eq!(output.content(), "fn main() {}");

    assert_eq!(model.received_requests()[1].history(), &entries[..3]);
    assert!(matches!(
        &entries[3],
        HistoryEntry::AssistantMessage(content) if content == expected_answer
    ));
}

#[tokio::test]
async fn recoverable_tool_failure_is_recorded_and_shown_to_the_model() {
    let question = "读取缺失的文件";
    let expected_answer = "无法读取指定文件，目前证据不足。";
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call-missing-file"),
            "read_file",
            r#"{"path":"src/missing.rs"}"#,
        )),
        ModelResponse::final_text(expected_answer),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::failure("file not found"));
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("recoverable-failure"),
    );

    let answer = agent
        .run_turn(question)
        .await
        .expect("a recoverable tool failure should be returned to the model");

    assert_eq!(answer.content(), expected_answer);

    assert!(agent.trace_records().iter().any(|record| matches!(
        record.event(),
        TraceEvent::ToolFinished {
            call_id,
            outcome: ToolOutcome::Failure,
        } if call_id.value() == 1
    )));
    assert!(matches!(
        agent.trace_records().last().map(|record| record.event()),
        Some(&TraceEvent::TurnCompleted)
    ));

    let (model, _, history) = agent.into_parts();
    let output = match &history.entries()[2] {
        HistoryEntry::FunctionCallOutput(output) => output,
        other => panic!("expected FunctionCallOutput, got {other:?}"),
    };
    assert!(output.is_error());
    assert_eq!(output.content(), "file not found");
    assert_eq!(
        model.received_requests()[1].history(),
        &history.entries()[..3]
    );
}

#[tokio::test]
async fn repeated_provider_call_id_does_not_reuse_the_agent_owned_call_id() {
    let repeated_provider_id = ProviderCallId::new("provider-step-local-0");
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            repeated_provider_id.clone(),
            "read_file",
            r#"{"path":"src/first.rs"}"#,
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            repeated_provider_id.clone(),
            "read_file",
            r#"{"path":"src/second.rs"}"#,
        )),
        ModelResponse::final_text("done"),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::success("first"));
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        identity("repeated-provider-id"),
    );

    agent
        .run_turn("读取两个文件")
        .await
        .expect("provider-local identity must not control internal uniqueness");

    let (_, _, history) = agent.into_parts();
    let calls = history.entries().iter().flat_map(|entry| match entry {
        HistoryEntry::FunctionCallBatch(batch) => batch.calls(),
        _ => &[],
    });
    let calls = calls.collect::<Vec<_>>();

    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].id().value(), 1);
    assert_eq!(calls[1].id().value(), 2);
    assert_eq!(calls[0].provider_call_id(), &repeated_provider_id);
    assert_eq!(calls[1].provider_call_id(), &repeated_provider_id);
}
