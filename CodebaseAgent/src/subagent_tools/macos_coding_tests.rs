//! Real macOS child-command execution through the application's SessionFactory.
//! The HTTP endpoint is local and scripted; no external model or credentials.
use super::tests::{Fixture, http_answer, http_request};
use super::*;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, ProviderCallId, ThreadDisplayEntry, ToolCallIntent,
};
use serde_json::Value;
use std::collections::BTreeSet;
use std::time::Duration;

fn parent_call(name: &str, arguments: Value) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(format!("parent-{name}")),
        name,
        arguments.to_string(),
    ))
}

#[derive(Default)]
struct ParentScript {
    phase: usize,
    child_id: Option<String>,
    wait_calls: usize,
    child_result_seen: bool,
}
impl Model for ParentScript {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        match self.phase {
            0 => {
                self.phase = 1;
                Ok(parent_call(
                    "spawn_agent",
                    json!({"task_name":"mac-command","message":"mac-command-task: write ordinary.txt once and verify readonly metadata cannot be changed","fork_turns":"none"}),
                ))
            }
            1 => {
                let output = request
                    .history()
                    .iter()
                    .rev()
                    .find_map(|entry| match entry {
                        HistoryEntry::FunctionCallOutput(output) => Some(output),
                        _ => None,
                    })
                    .unwrap();
                assert!(!output.is_error(), "{}", output.content());
                let value: Value = serde_json::from_str(output.content()).unwrap();
                self.child_id = Some(value["agent_id"].as_str().unwrap().to_owned());
                self.phase = 2;
                self.wait_calls += 1;
                Ok(parent_call("wait_agent", json!({"timeout_ms":10000})))
            }
            2 => {
                let result = request
                    .history()
                    .iter()
                    .filter_map(|entry| match entry {
                        HistoryEntry::UserMessage(content) => content
                            .split_once('\n')
                            .filter(|(header, _)| header.starts_with("[Collaboration input;"))
                            .and_then(|(_, body)| {
                                serde_json::from_str::<CollaborationMessage>(body).ok()
                            }),
                        _ => None,
                    })
                    .find(|message| message.kind == CollaborationKind::Result);
                if let Some(message) = result {
                    assert_eq!(
                        Some(message.source.thread_id.as_str()),
                        self.child_id.as_deref()
                    );
                    let value: Value = serde_json::from_str(&message.content).unwrap();
                    assert_eq!(value["status"], "completed", "{value}");
                    assert!(message.content.contains("child-command-complete"));
                    self.child_result_seen = true;
                    self.phase = 3;
                    Ok(ModelResponse::final_text(
                        "Mac child command completed and evidence received",
                    ))
                } else {
                    self.wait_calls += 1;
                    assert!(self.wait_calls <= 3, "bounded child completion");
                    Ok(parent_call("wait_agent", json!({"timeout_ms":10000})))
                }
            }
            _ => panic!("unexpected parent request"),
        }
    }
}

#[tokio::test]
async fn macos_spawned_child_uses_factory_seatbelt_commands_and_parent_receives_result() {
    let fixture = Fixture::new();
    let repo = fixture.0.join("repo");
    std::fs::create_dir(repo.join(".git")).unwrap();
    std::fs::write(repo.join(".git/guard"), b"protected-original\n").unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, catalog, session, runtime) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    // Negative control: the parent registry provides no run_command at all. The
    // child's command capability must come from application SessionFactory wiring.
    let registry = ToolRegistry::new(repository.clone());
    assert!(
        !registry
            .specifications()
            .iter()
            .any(|spec| spec.name() == "run_command")
    );
    let tools = SubagentTools::new(
        registry,
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let server = tokio::spawn(async move {
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let request = http_request(&mut stream).await;
        assert!(request["messages"].to_string().contains("mac-command-task"));
        for name in [
            "run_command",
            "poll_command",
            "stop_command",
            "read_command_output",
        ] {
            assert!(
                request["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|tool| tool["function"]["name"] == name),
                "child factory did not inject {name}"
            );
        }
        let script = "printf 'child-only\\n' >> ordinary.txt; if printf 'changed\\n' > .git/guard; then exit 23; fi; printf 'readonly-denied\\n'; exit 0";
        http_answer(stream,json!({"tool_calls":[{"index":0,"id":"child-mac-command-once","type":"function","function":{"name":"run_command","arguments":json!({"command":script,"timeout":5,"yield_time_ms":1000}).to_string()}}]}),"tool_calls").await;
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let request = http_request(&mut stream).await;
        let outputs = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|message| message["role"] == "tool")
            .collect::<Vec<_>>();
        assert_eq!(
            outputs.len(),
            1,
            "one child command must produce exactly one output"
        );
        let output: Value = serde_json::from_str(outputs[0]["content"].as_str().unwrap()).unwrap();
        assert_eq!(output["fact"], "root_exited", "{output}");
        assert_eq!(output["exit_code"], 0, "{output}");
        assert_eq!(output["resources_reclaimed"], true, "{output}");
        assert_eq!(output["reclamation_scope"], "process_group", "{output}");
        assert!(
            output["stdout"]
                .as_str()
                .unwrap()
                .contains("readonly-denied")
        );
        let id = output["process_id"].as_str().expect("child command handle");
        http_answer(stream, json!({"tool_calls":[{"index":0,"id":"child-output-read","type":"function",
            "function":{"name":"read_command_output","arguments":json!({"process_id":id,"start_offset":0}).to_string()}
        }]}), "tool_calls").await;
        let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
            .await
            .unwrap()
            .unwrap();
        let request = http_request(&mut stream).await;
        let viewed = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|msg| msg["role"] == "tool" && msg["tool_call_id"] == "child-output-read")
            .unwrap();
        let viewed: Value = serde_json::from_str(viewed["content"].as_str().unwrap()).unwrap();
        assert_eq!(viewed["process_id"], id, "{viewed}");
        assert_eq!(viewed["state"], "exited", "{viewed}");
        assert_eq!(viewed["text"], output["stdout"], "{viewed}");
        http_answer(stream,json!({"content":"child-command-complete: ordinary file written once and readonly metadata preserved"}),"stop").await;
        output
    });
    let mut parent = Agent::with_tool_executor(
        ParentScript::default(),
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "parent-mac-session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone())
    .with_collaboration_inbox(session.inbox());
    tokio::time::timeout(
        Duration::from_secs(20),
        parent.run_turn("delegate a bounded native Mac command to a child and wait for evidence"),
    )
    .await
    .unwrap()
    .unwrap();
    let (model, _tools, parent_history) = parent.into_parts();
    assert!(model.child_result_seen && model.wait_calls >= 1);
    assert!(parent_history.entries().iter().any(|entry|matches!(entry,
        HistoryEntry::FunctionCallBatch(batch) if batch.calls().iter().any(|call|call.tool_name()=="wait_agent"))));
    let output = tokio::time::timeout(Duration::from_secs(3), server)
        .await
        .unwrap()
        .unwrap();
    session.shutdown().await;
    assert!(runtime.shutdown_and_wait(Duration::from_secs(3)).await);
    assert_eq!(
        std::fs::read(repo.join("ordinary.txt")).unwrap(),
        b"child-only\n"
    );
    assert_eq!(
        std::fs::read(repo.join(".git/guard")).unwrap(),
        b"protected-original\n"
    );
    let child_id = model.child_id.unwrap();
    let child_path = catalog
        .workspace_dir()
        .join("subagents")
        .join(format!("{child_id}.jsonl"));
    for _ in 0..2 {
        let child = JsonlThreadStore::open(&child_path).unwrap();
        assert_eq!(
            child.subagent_origin().unwrap().parent_thread_id(),
            "parent"
        );
        assert!(child.recovery_events().is_empty());
        let mut calls = BTreeSet::new();
        let mut outputs = BTreeSet::new();
        let mut tool_names = Vec::new();
        for entry in child.restored_history().entries() {
            match entry {
                HistoryEntry::FunctionCallBatch(batch) => {
                    for call in batch.calls() {
                        tool_names.push(call.tool_name());
                        assert!(calls.insert(call.id().value()));
                    }
                }
                HistoryEntry::FunctionCallOutput(output) => {
                    assert!(outputs.insert(output.call_id().value()));
                }
                _ => {}
            }
        }
        assert_eq!(tool_names, ["run_command", "read_command_output"]);
        assert_eq!(calls.len(), 2);
        assert_eq!(calls, outputs);
        let command = child
            .display_history()
            .iter()
            .find_map(|entry| match entry {
                ThreadDisplayEntry::ToolCall(call) if call.tool_name == "run_command" => Some(call),
                _ => None,
            })
            .unwrap();
        assert!(!command.is_error);
        assert_eq!(
            serde_json::from_str::<Value>(command.output.as_ref().unwrap()).unwrap(),
            output
        );
    }
    // Opening durable records is observational: the one append-only command is
    // not executed again, and its original Call/Output remain paired exactly once.
    assert_eq!(
        std::fs::read(repo.join("ordinary.txt")).unwrap(),
        b"child-only\n"
    );
    assert_eq!(runtime.snapshot().running, 0);
}
