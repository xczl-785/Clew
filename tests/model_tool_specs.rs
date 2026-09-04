use std::path::PathBuf;

use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, RepositoryBinding,
    SessionIdentity, ToolCallIntent, ToolRegistry,
};

mod support;
use support::ScriptedModel;

#[tokio::test]
async fn agent_supplies_the_same_instructions_and_tool_view_to_each_model_step() {
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("provider-call-1"),
            "list_files",
            r#"{"path":".","limit":1}"#,
        )),
        ModelResponse::final_text("done"),
    ]);
    let fixture =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/repositories/rust-sample");
    let tools = ToolRegistry::new(RepositoryBinding::new(fixture).unwrap());
    let identity = SessionIdentity::new("tool-spec-thread", "tool-spec-session").unwrap();
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(2, 16, 1, 1024 * 1024).unwrap(),
        identity,
    );

    agent.run_turn("inspect the repository").await.unwrap();

    let (model, _, completed_history) = agent.into_parts();
    let requests = model.received_requests();
    assert_eq!(requests.len(), 2);

    assert_eq!(requests[0].history().len(), 1);
    assert!(matches!(
        &requests[0].history()[0],
        HistoryEntry::UserMessage(content) if content == "inspect the repository"
    ));
    assert_eq!(requests[1].history(), &completed_history.entries()[..3]);
    assert!(matches!(
        &requests[1].history()[1],
        HistoryEntry::FunctionCallBatch(_)
    ));
    assert!(matches!(
        &requests[1].history()[2],
        HistoryEntry::FunctionCallOutput(_)
    ));
    assert_eq!(completed_history.entries().len(), 4);
    assert!(matches!(
        &completed_history.entries()[3],
        HistoryEntry::AssistantMessage(content) if content == "done"
    ));
    assert_eq!(requests[0].history().len(), 1);

    let instructions = requests[0].instructions();
    assert!(instructions.contains("仓库证据"));
    assert!(instructions.contains("未验证"));
    assert!(instructions.contains("相对文件路径和行号"));
    for request in requests {
        assert_eq!(request.instructions(), instructions);
        let names = request
            .tools()
            .iter()
            .map(|tool| tool.name())
            .collect::<Vec<_>>();
        assert_eq!(names, ["list_files", "search_text", "read_file"]);
    }

    let list_files = &requests[0].tools()[0];
    assert_eq!(
        list_files.parameters()["properties"]["limit"]["maximum"],
        500
    );
    assert_eq!(
        list_files.parameters()["properties"]["limit"]["default"],
        200
    );
}
