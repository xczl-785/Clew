use std::path::PathBuf;

use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, RepositoryBinding,
    SessionIdentity, ToolCallIntent, ToolOutcome, ToolRegistry, TraceEvent,
};
use serde_json::Value;

mod support;
use support::ScriptedModel;

#[tokio::test]
async fn r1_searches_then_reads_real_fixture_evidence_before_answering() {
    let question = "这个程序的可执行入口在哪里，它直接调用哪个函数？";
    let answer = "可执行入口是 src/main.rs:5 的 main；它在 src/main.rs:7 直接调用 app::run()。";
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("r1-search"),
            "search_text",
            r#"{"query":"fn main","extensions":["rs"]}"#,
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("r1-read"),
            "read_file",
            r#"{"path":"src/main.rs","start_line":1,"end_line":8}"#,
        )),
        ModelResponse::final_text(answer),
    ]);
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");
    let tools = ToolRegistry::new(RepositoryBinding::new(fixture).unwrap());
    let identity = SessionIdentity::new("r1-thread", "r1-test-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(3, 16, 1, 1024 * 1024).unwrap(),
        identity,
    );

    let result = agent.run_turn(question).await.expect("R1 should complete");

    assert_eq!(result.content(), answer);
    let tool_finishes = agent
        .trace_records()
        .iter()
        .filter_map(|record| match record.event() {
            TraceEvent::ToolFinished { outcome, .. } => Some(*outcome),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(tool_finishes, [ToolOutcome::Success, ToolOutcome::Success]);

    let (_, _, history) = agent.into_parts();
    let outputs = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => {
                Some(serde_json::from_str::<Value>(output.content()).unwrap())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(outputs.len(), 2);
    assert_eq!(outputs[0]["matches"][0]["path"], "src/main.rs");
    assert_eq!(outputs[0]["matches"][0]["line"], 5);
    assert_eq!(outputs[1]["lines"][4]["text"], "fn main() {");
    assert_eq!(outputs[1]["lines"][6]["text"], "    app::run();");
}
