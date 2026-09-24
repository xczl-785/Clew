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
            "find_files",
            r#"{"path":".","query":"main.rs"}"#,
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
        AgentLimits::new(1, 1024 * 1024).unwrap(),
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
        HistoryEntry::FunctionCallOutput(output) if !output.is_error() && output.content().contains("src/main.rs")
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
        assert_eq!(
            names,
            ["list_files", "find_files", "search_text", "read_file"]
        );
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

#[tokio::test]
async fn replacing_all_repository_tools_does_not_change_the_agent_loop() {
    use codebase_agent::{ToolExecutor, ToolResult, ToolSpec};

    struct ReplacementTools;
    impl ToolExecutor for ReplacementTools {
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![ToolSpec::new(
                "lookup_symbol",
                "An alternative evidence backend",
                serde_json::json!({"type":"object"}),
            )]
        }

        fn prepare(&mut self, name: &str, arguments: &str) -> codebase_agent::ToolJob {
            assert_eq!(name, "lookup_symbol");
            assert_eq!(arguments, "{}");
            Box::new(|_| ToolResult::success("alternative backend evidence"))
        }
    }
    let model = ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("alternative-1"),
            "lookup_symbol",
            "{}",
        )),
        ModelResponse::final_text("done"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        ReplacementTools,
        AgentLimits::new(1, 1024 * 1024).unwrap(),
        SessionIdentity::new("replacement-thread", "replacement-session").unwrap(),
    );
    assert_eq!(
        agent
            .run_turn("locate an entry point")
            .await
            .unwrap()
            .content(),
        "done"
    );
    let (model, _, _) = agent.into_parts();
    for request in model.received_requests() {
        assert_eq!(request.tools().len(), 1);
        assert_eq!(request.tools()[0].name(), "lookup_symbol");
    }
    assert!(matches!(&model.received_requests()[1].history()[2],
        HistoryEntry::FunctionCallOutput(output) if output.content() == "alternative backend evidence"));
}
