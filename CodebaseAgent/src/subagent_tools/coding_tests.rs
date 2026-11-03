//! Local HTTP exercises the actual parent/child application wiring and durable edits.
use super::tests::{Fixture, http_answer, http_request};
use super::*;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, JsonlThreadStore, Model, ModelError, ModelRequest,
    ModelResponse, ProviderCallId, ThreadDisplayEntry, ToolCallIntent, ToolExecutionRuntime,
};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;
use tokio::sync::oneshot;

pub(super) async fn call<T: ToolExecutor>(
    tools: T,
    parent: &str,
    name: &str,
    arguments: Value,
    runtime: ToolExecutionRuntime,
) -> (T, ToolResult) {
    let model = support::ScriptedModel::from_responses([
        model_call(name, arguments),
        ModelResponse::final_text("control complete"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new(parent, format!("{parent}-session")).unwrap(),
    )
    .with_tool_execution_runtime(runtime);
    tokio::time::timeout(
        Duration::from_secs(10),
        agent.run_turn("manage collaborator"),
    )
    .await
    .unwrap()
    .unwrap();
    let (_, tools, history) = agent.into_parts();
    let outputs: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), 1);
    let result = if outputs[0].is_error() {
        ToolResult::failure(outputs[0].content())
    } else {
        ToolResult::success(outputs[0].content())
    };
    (tools, result)
}

fn model_call(name: &str, arguments: Value) -> ModelResponse {
    ModelResponse::tool_call(ToolCallIntent::new(
        ProviderCallId::new(format!("parent-{name}")),
        name,
        arguments.to_string(),
    ))
}

fn last_output(request: &ModelRequest) -> Value {
    request
        .history()
        .iter()
        .rev()
        .find_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => {
                assert!(!output.is_error(), "{}", output.content());
                Some(serde_json::from_str(output.content()).unwrap())
            }
            _ => None,
        })
        .unwrap()
}

fn results(request: &ModelRequest) -> Vec<CollaborationMessage> {
    request
        .history()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::UserMessage(content) => content
                .split_once('\n')
                .filter(|(header, _)| header.starts_with("[Collaboration input;"))
                .and_then(|(_, body)| serde_json::from_str::<CollaborationMessage>(body).ok())
                .filter(|message| message.kind == CollaborationKind::Result),
            _ => None,
        })
        .collect()
}

struct ParentScript {
    phase: usize,
    ready: Option<oneshot::Receiver<()>>,
    release: Option<oneshot::Sender<()>>,
    child_ids: Vec<String>,
    wait_calls: usize,
}
impl Model for ParentScript {
    async fn sample(&mut self, request: ModelRequest) -> Result<ModelResponse, ModelError> {
        let response = match self.phase {
            0 => model_call(
                "spawn_agent",
                json!({"task_name":"alpha","message":"implement-alpha: create alpha.txt with alpha-value","fork_turns":"none"}),
            ),
            1 => {
                self.child_ids
                    .push(last_output(&request)["agent_id"].as_str().unwrap().into());
                model_call(
                    "spawn_agent",
                    json!({"task_name":"beta","message":"implement-beta: create beta.txt with beta-value","fork_turns":"none"}),
                )
            }
            2 => {
                self.child_ids
                    .push(last_output(&request)["agent_id"].as_str().unwrap().into());
                self.ready.take().unwrap().await.unwrap();
                model_call("list_agents", json!({}))
            }
            3 => {
                let output = last_output(&request);
                let agents = output["agents"].as_array().unwrap();
                assert_eq!(agents.len(), 2);
                assert!(agents.iter().all(|child| child["state"] == "Running"));
                self.release.take().unwrap().send(()).unwrap();
                self.wait_calls += 1;
                model_call("wait_agent", json!({"timeout_ms":10000}))
            }
            4 => {
                let messages = results(&request);
                if messages.len() < 2 {
                    self.wait_calls += 1;
                    assert!(
                        self.wait_calls <= 8,
                        "children must complete through ordinary tool results"
                    );
                    return Ok(model_call("wait_agent", json!({"timeout_ms":10000})));
                }
                assert_eq!(messages.len(), 2);
                for message in &messages {
                    assert!(self.child_ids.contains(&message.source.thread_id));
                    assert_ne!(message.source.session_id, "parent-session");
                    assert_eq!(message.source.turn_id, Some(1));
                    let content: Value = serde_json::from_str(&message.content).unwrap();
                    assert_eq!(content["status"], "completed");
                }
                model_call("get_turn_diff", json!({}))
            }
            5 => {
                let output = last_output(&request);
                assert_eq!(output["diff"], "");
                assert_eq!(output["exact"], true);
                model_call(
                    "read_file",
                    json!({"path":"alpha.txt","start_line":1,"end_line":1}),
                )
            }
            6 => {
                assert!(last_output(&request).to_string().contains("alpha-value"));
                model_call(
                    "read_file",
                    json!({"path":"beta.txt","start_line":1,"end_line":1}),
                )
            }
            7 => {
                assert!(last_output(&request).to_string().contains("beta-value"));
                ModelResponse::final_text(
                    "both child edits were read back; no parent patch was applied",
                )
            }
            _ => panic!("unexpected parent sampling"),
        };
        self.phase += 1;
        Ok(response)
    }
}

fn patch(role: &str) -> String {
    format!("*** Begin Patch\n*** Add File: {role}.txt\n+{role}-value\n*** End Patch")
}

async fn answer_tool(stream: tokio::net::TcpStream, role: &str, name: &str, attempt: usize) {
    let args = if name == "apply_patch" {
        json!({"patch":patch(role)})
    } else {
        json!({})
    };
    http_answer(stream,json!({"tool_calls":[{"index":0,"id":format!("{role}-{name}-{attempt}"),"type":"function", "function":{"name":name,"arguments":args.to_string()}}]}),"tool_calls").await;
}

fn role(request: &Value) -> &'static str {
    let text = request["messages"].to_string();
    if text.contains("implement-alpha") {
        "alpha"
    } else {
        assert!(text.contains("implement-beta"));
        "beta"
    }
}

async fn serve_children(
    listener: tokio::net::TcpListener,
    ready: oneshot::Sender<()>,
    gate: oneshot::Receiver<()>,
) -> usize {
    let (mut first, _) = listener.accept().await.unwrap();
    let first_request = http_request(&mut first).await;
    let (mut second, _) = listener.accept().await.unwrap();
    let second_request = http_request(&mut second).await;
    assert_ne!(role(&first_request), role(&second_request));
    for request in [&first_request, &second_request] {
        let tools = request["tools"].as_array().unwrap();
        for expected in ["apply_patch", "get_turn_diff"] {
            assert!(
                tools
                    .iter()
                    .any(|tool| tool["function"]["name"] == expected)
            );
        }
    }
    // Neither request is answered until both are accepted and the parent has
    // observed both children Running. This proves overlap without timing sleeps.
    ready.send(()).unwrap();
    gate.await.unwrap();
    tokio::join!(
        answer_tool(first, role(&first_request), "apply_patch", 0),
        answer_tool(second, role(&second_request), "apply_patch", 0)
    );
    let mut completed = BTreeSet::new();
    let mut retries = BTreeMap::<String, usize>::new();
    while completed.len() < 2 {
        let (mut stream, _) = listener.accept().await.unwrap();
        let request = http_request(&mut stream).await;
        let role = role(&request);
        let output = request["messages"]
            .as_array()
            .unwrap()
            .iter()
            .rev()
            .find(|message| message["role"] == "tool")
            .unwrap();
        let content: Value = serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
        if content["operation"] == "apply_patch" && content["status"] == "applied" {
            assert_eq!(content["exact"], true);
            answer_tool(stream, role, "get_turn_diff", 0).await;
        } else if content["operation"] == "get_turn_diff" {
            assert_eq!(content["exact"], true);
            let diff = content["diff"].as_str().unwrap();
            assert!(diff.contains(&format!("{role}.txt")));
            assert!(diff.contains(&format!("+{role}-value")));
            assert!(!diff.contains(if role == "alpha" {
                "beta.txt"
            } else {
                "alpha.txt"
            }));
            assert!(completed.insert(role.to_owned()));
            http_answer(
                stream,
                json!({"content":format!("{role} completed patch and checked isolated Turn diff")}),
                "stop",
            )
            .await;
        } else {
            let code = content["error"]["code"].as_str().unwrap();
            assert!(
                matches!(
                    code,
                    "ToolExecutionConflict" | "ToolExecutionCapacityExceeded"
                ),
                "unexpected tool failure: {content}"
            );
            let count = retries.entry(role.into()).or_default();
            *count += 1;
            assert!(
                *count <= 16,
                "ordinary conflicts must settle after the other worker exits"
            );
            // A new model response explicitly retries the rejected operation;
            // test code never executes a patch or releases the permit itself.
            let name = if output["tool_call_id"]
                .as_str()
                .unwrap()
                .contains("get_turn_diff")
            {
                "get_turn_diff"
            } else {
                "apply_patch"
            };
            tokio::time::sleep(Duration::from_millis(2)).await;
            answer_tool(stream, role, name, *count).await;
        }
    }
    // The same live alpha identity receives a second Turn through followup_task.
    // Its old files remain, but the new Turn begins with no patch observations.
    let (mut stream, _) = listener.accept().await.unwrap();
    let request = http_request(&mut stream).await;
    assert_eq!(role(&request), "alpha");
    assert!(request["messages"].to_string().contains("followup-alpha"));
    answer_tool(stream, "alpha", "get_turn_diff", 100).await;
    let (mut stream, _) = listener.accept().await.unwrap();
    let request = http_request(&mut stream).await;
    let output = request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|message| message["role"] == "tool")
        .unwrap();
    let value: Value = serde_json::from_str(output["content"].as_str().unwrap()).unwrap();
    assert_eq!(value["operation"], "get_turn_diff");
    assert_eq!(value["diff"], "");
    assert_eq!(value["exact"], true);
    assert_eq!(value["scope"]["turn_id"], 2);
    http_answer(
        stream,
        json!({"content":"alpha new Turn has no patch diff; old files remain"}),
        "stop",
    )
    .await;
    retries.values().sum()
}

fn assert_paired_history(store: &JsonlThreadStore) {
    let mut calls = BTreeSet::new();
    let mut outputs = BTreeSet::new();
    for entry in store.restored_history().entries() {
        match entry {
            HistoryEntry::FunctionCallBatch(batch) => {
                for call in batch.calls() {
                    assert!(calls.insert(call.id().value()));
                }
            }
            HistoryEntry::FunctionCallOutput(output) => {
                assert!(outputs.insert(output.call_id().value()));
            }
            _ => {}
        }
    }
    assert_eq!(calls, outputs);
    assert!(store.recovery_events().is_empty());
}

#[tokio::test]
async fn two_real_children_edit_separate_files_and_parent_keeps_sources_and_diffs_separate() {
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, catalog, session, runtime) =
        fixture.setup(listener.local_addr().unwrap(), 2);
    let (ready, ready_rx) = oneshot::channel();
    let (release, gate) = oneshot::channel();
    let server = tokio::spawn(serve_children(listener, ready, gate));
    let permissions = settings
        .permissions()
        .resolve(repository.root(), &[])
        .unwrap();
    let tools = SubagentTools::new(
        ToolRegistry::new(repository.clone())
            .with_permissions(permissions)
            .unwrap()
            .with_file_editing(),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let parent_path = fixture.0.join("parent.jsonl");
    let store = JsonlThreadStore::create(&parent_path, "parent", &repository).unwrap();
    let mut parent = Agent::with_tool_executor(
        ParentScript {
            phase: 0,
            ready: Some(ready_rx),
            release: Some(release),
            child_ids: vec![],
            wait_calls: 0,
        },
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "parent-session").unwrap(),
    )
    .with_tool_execution_runtime(runtime.clone())
    .with_thread_store(store)
    .unwrap()
    .with_collaboration_inbox(session.inbox());
    tokio::time::timeout(
        Duration::from_secs(20),
        parent.run_turn("delegate independent file edits and integrate evidence"),
    )
    .await
    .unwrap()
    .unwrap();
    let (model, tools, _) = parent.into_parts();
    assert_eq!(model.child_ids.len(), 2);
    assert_ne!(model.child_ids[0], model.child_ids[1]);
    assert!(model.wait_calls >= 1);
    let (tools, listed) = call(tools, "parent", "list_agents", json!({}), runtime.clone()).await;
    assert!(!listed.is_error(), "{}", listed.content());
    let listed: Value = serde_json::from_str(listed.content()).unwrap();
    assert!(
        listed["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|child| child["state"] == "Idle")
    );
    let (_, followed) = call(tools, "parent", "followup_task", json!({"target":"alpha","message":"followup-alpha: inspect the new Turn diff without editing files"}), runtime.clone()).await;
    assert!(!followed.is_error(), "{}", followed.content());
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(&model.child_ids[0])
            .await
            .unwrap();
    })
    .await
    .unwrap();
    session.shutdown().await;
    assert_eq!(runtime.snapshot().running, 0);
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("repo/alpha.txt")).unwrap(),
        "alpha-value\n"
    );
    assert_eq!(
        std::fs::read_to_string(fixture.0.join("repo/beta.txt")).unwrap(),
        "beta-value\n"
    );
    let parent = JsonlThreadStore::open(&parent_path).unwrap();
    assert_paired_history(&parent);
    let messages: Vec<_> = parent
        .display_history()
        .iter()
        .filter_map(|entry| match entry {
            ThreadDisplayEntry::CollaborationMessage(message)
                if message.kind == CollaborationKind::Result =>
            {
                Some(message)
            }
            _ => None,
        })
        .collect();
    assert_eq!(messages.len(), 2);
    assert_ne!(messages[0].source.session_id, messages[1].source.session_id);
    for id in model.child_ids {
        let child = JsonlThreadStore::open(
            catalog
                .workspace_dir()
                .join("subagents")
                .join(format!("{id}.jsonl")),
        )
        .unwrap();
        assert_paired_history(&child);
        assert_eq!(
            child.subagent_origin().unwrap().parent_thread_id(),
            "parent"
        );
        let role = child.subagent_origin().unwrap().name();
        let source = &messages
            .iter()
            .find(|message| message.source.thread_id == id)
            .unwrap()
            .source;
        let calls: Vec<_> = child
            .display_history()
            .iter()
            .filter_map(|entry| match entry {
                ThreadDisplayEntry::ToolCall(call) => Some(call),
                _ => None,
            })
            .collect();
        assert!(
            calls
                .iter()
                .any(|call| call.tool_name == "apply_patch" && !call.is_error)
        );
        let diff = calls
            .iter()
            .find(|call| call.tool_name == "get_turn_diff" && !call.is_error)
            .unwrap();
        assert_eq!(diff.session_id, source.session_id);
        assert_eq!(diff.turn_id, source.turn_id.unwrap());
        let value: Value = serde_json::from_str(diff.output.as_ref().unwrap()).unwrap();
        assert_eq!(value["scope"]["thread_id"], id);
        assert_eq!(value["scope"]["session_id"], source.session_id);
        assert!(
            value["diff"]
                .as_str()
                .unwrap()
                .contains(&format!("{role}.txt"))
        );
        assert!(
            !value["diff"]
                .as_str()
                .unwrap()
                .contains(if role == "alpha" {
                    "beta.txt"
                } else {
                    "alpha.txt"
                })
        );
        if role == "alpha" {
            let next = calls
                .iter()
                .find(|call| call.tool_name == "get_turn_diff" && call.turn_id == 2)
                .unwrap();
            assert_eq!(next.session_id, source.session_id);
            let next: Value = serde_json::from_str(next.output.as_ref().unwrap()).unwrap();
            assert_eq!(next["scope"]["thread_id"], id);
            assert_eq!(next["scope"]["session_id"], source.session_id);
            assert_eq!(next["scope"]["turn_id"], 2);
            assert_eq!(next["diff"], "");
            assert_eq!(next["exact"], true);
        }
    }
}
