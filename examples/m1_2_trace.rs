use codebase_agent::{
    Agent, AgentLimits, ModelResponse, ProviderCallId, ScriptedModel, ScriptedTool,
    SessionIdentity, ToolCallIntent, ToolResult,
};

#[tokio::main]
async fn main() {
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("scripted-call-missing-file"),
            "read_file",
            r#"{"path":"src/missing.rs"}"#,
        )),
        ModelResponse::final_text("工具读取失败，当前证据不足。"),
    ]);
    let tool = ScriptedTool::respond_with(ToolResult::failure("file not found"));
    let identity = SessionIdentity::new("example-thread", "example-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tool,
        AgentLimits::new(2, 16, 1).expect("valid example limits"),
        identity,
    );

    let result = agent.run_turn("读取缺失的文件").await;

    for record in agent.trace_records() {
        println!("{record:?}");
    }

    match result {
        Ok(answer) => println!("FinalAnswer: {}", answer.content()),
        Err(error) => println!("TurnError: {error:?}"),
    }
}
