use super::tests::{Fixture, http_answer, http_request};
use super::*;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, ToolCallIntent,
};
use serde_json::Value;
use std::time::Duration;

async fn call<T: ToolExecutor>(tools: T, name: &str, arguments: Value) -> (T, ToolResult) {
    let model = support::ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("recovery-control"),
            name,
            arguments.to_string(),
        )),
        ModelResponse::final_text("control complete"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "parent-session").unwrap(),
    );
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
    assert_eq!(outputs.len(), 1, "one terminal output per recovery call");
    let result = if outputs[0].is_error() {
        ToolResult::failure(outputs[0].content())
    } else {
        ToolResult::success(outputs[0].content())
    };
    (tools, result)
}

fn success(result: &ToolResult) -> Value {
    assert!(!result.is_error(), "{}", result.content());
    serde_json::from_str(result.content()).unwrap()
}

#[test]
fn instruction_truncation_sources_are_bounded_and_preserve_order() {
    use codebase_agent::project_instructions::{
        InstructionDocument, InstructionScope, InstructionSnapshot,
    };
    struct SnapshotTools(InstructionSnapshot);
    impl ToolExecutor for SnapshotTools {
        fn project_instructions(&self) -> Option<&InstructionSnapshot> {
            Some(&self.0)
        }
        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            panic!("metadata extraction must not execute a tool")
        }
    }
    let mut tools = SnapshotTools(InstructionSnapshot {
        discovery: Default::default(),
        documents: (0..64)
            .map(|index| InstructionDocument {
                source: format!("/fixture/{index}/{}AGENTS.md", "路径\\\"".repeat(400)).into(),
                scope: InstructionScope::Directory("/fixture".into()),
                content: String::new(),
                truncated: true,
            })
            .collect(),
    });
    let notice = instruction_truncation_metadata(&tools).unwrap();
    let sources = notice["sources"].as_array().unwrap();
    let omitted = notice["omitted_sources"].as_u64().unwrap() as usize;
    assert!(omitted > 0);
    assert_eq!(sources.len() + omitted, 64);
    assert!(serde_json::to_vec(sources).unwrap().len() <= 16 * 1024);
    for (source, document) in sources.iter().zip(&tools.0.documents) {
        assert_eq!(
            source.as_str().unwrap(),
            document.source.display().to_string()
        );
    }
    let output = json!({"agent_id":"child", "task_name":"reader", "instruction_truncation":notice});
    assert!(output.to_string().len() < 32 * 1024);
    for document in &mut tools.0.documents {
        document.truncated = false;
    }
    assert!(instruction_truncation_metadata(&tools).is_none());
}

#[tokio::test]
async fn child_instruction_truncation_is_reported_on_spawn_and_unloaded_followup() {
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let rules = fixture.0.join("repo/AGENTS.md");
    std::fs::write(&rules, "SMALL_PARENT_RULE").unwrap();
    let (settings, snapshot, repository, _, session, _) = fixture.setup(address, 1);
    let parent_tools = ToolRegistry::new(repository)
        .with_project_instructions()
        .unwrap();
    assert!(!parent_tools.project_instructions().unwrap().is_truncated());
    let tools = SubagentTools::new(
        parent_tools,
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    // The child's fresh project snapshot differs from its parent's installed one.
    std::fs::write(&rules, "r".repeat(32 * 1024 + 1)).unwrap();
    let (_, spawned) = call(
        tools,
        "spawn_agent",
        json!({"task_name":"truncated-reader", "message":"inspect project", "fork_turns":"none"}),
    )
    .await;
    let spawned = success(&spawned);
    let id = spawned["agent_id"].as_str().unwrap().to_owned();
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    http_request(&mut stream).await;
    http_answer(stream, json!({"content":"first finding"}), "stop").await;
    settle(&session, &id).await;
    session.shutdown().await;

    let (tools, restored, _) = tools_for(&fixture, address, 1);
    let (_, followed) = call(
        tools,
        "followup_task",
        json!({"target":id,"message":"continue saved work"}),
    )
    .await;
    let followed = success(&followed);
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    http_request(&mut stream).await;
    http_answer(stream, json!({"content":"second finding"}), "stop").await;
    settle(&restored, &id).await;
    restored.shutdown().await;

    // Assert the new behavior only after both live drivers have been reclaimed.
    for output in [spawned, followed] {
        let notice = &output["instruction_truncation"];
        assert_eq!(notice["project_budget_bytes"], 32 * 1024);
        assert_eq!(notice["omitted_sources"], 0);
        let sources = notice["sources"].as_array().unwrap();
        assert_eq!(sources.len(), 1);
        assert!(sources[0].as_str().unwrap().ends_with("AGENTS.md"));
    }
}

#[tokio::test]
async fn recovery_preserves_effective_reasoning_instead_of_profile_default() {
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let (_, _, repository, catalog, unused, shared) = fixture.setup(address, 1);
    unused.shutdown().await;
    let mut document: Value =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    document["models"]["services"]["strata"]["base_url"] = json!(format!("http://{address}/v1"));
    document["models"]["services"]["strata"]["reasoning"] =
        json!({"dialect":"deepseek", "supported_levels":["high"]});
    document["models"]["profiles"]["strata"]["reasoning"] = json!({"mode":"service_default"});
    let settings = AppConfig::parse(&document.to_string()).unwrap();
    assert!(
        settings
            .resolve_model_with_reasoning(
                "strata",
                &codebase_agent::ReasoningPolicy::Enabled {
                    effort: Some("unsupported".into())
                }
            )
            .is_err()
    );
    let mut effective = settings.resolve_model(Some("strata")).unwrap();
    effective.reasoning = codebase_agent::ReasoningPolicy::Enabled {
        effort: Some("high".into()),
    };
    let snapshot = ModelSnapshot::prepare(effective).unwrap();
    let session = SubagentSession::new(
        "parent".into(),
        SessionFactory::new(repository.clone(), settings.clone(), shared.clone(), false),
        catalog.clone(),
    );
    let tools = SubagentTools::new(
        ToolRegistry::new(repository.clone()),
        session.clone(),
        snapshot,
        settings.clone(),
        fixture.0.join("accounts"),
    );
    let (_, spawned) = call(
        tools,
        "spawn_agent",
        json!({"task_name":"reasoning-reader", "message":"original task", "fork_turns":"none"}),
    )
    .await;
    let id = success(&spawned)["agent_id"].as_str().unwrap().to_owned();
    let (mut stream, _) = listener.accept().await.unwrap();
    let request = http_request(&mut stream).await;
    assert_eq!(request["reasoning_effort"], "high");
    http_answer(
        stream,
        json!({"content":"old finding", "reasoning_content":"analysis"}),
        "stop",
    )
    .await;
    settle(&session, &id).await;
    session.shutdown().await;
    let path = catalog
        .workspace_dir()
        .join("subagents")
        .join(format!("{id}.jsonl"));
    let before = std::fs::read(&path).unwrap();
    let old_sessions = sessions(&before);

    // Reopening uses a fresh owner and the unchanged base profile, not the UI override.
    let restored = SubagentSession::new(
        "parent".into(),
        SessionFactory::new(repository.clone(), settings.clone(), shared, false),
        catalog.clone(),
    );
    let parent = ModelSnapshot::prepare(settings.resolve_model(Some("strata")).unwrap()).unwrap();
    let tools = SubagentTools::new(
        ToolRegistry::new(repository),
        restored.clone(),
        parent,
        settings,
        fixture.0.join("accounts"),
    );
    let (_, result) = call(
        tools,
        "followup_task",
        json!({"target":id,"message":"continue saved work"}),
    )
    .await;
    success(&result);
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let request = http_request(&mut stream).await;
    assert_eq!(
        request["reasoning_effort"], "high",
        "saved effective policy must reach the wire"
    );
    assert!(request["messages"].to_string().contains("old finding"));
    http_answer(
        stream,
        json!({"content":"new finding", "reasoning_content":"analysis"}),
        "stop",
    )
    .await;
    settle(&restored, &id).await;
    restored.shutdown().await;
    assert_eq!(
        sessions(&std::fs::read(path).unwrap())
            .difference(&old_sessions)
            .count(),
        1
    );
}

async fn settle(session: &SubagentSession, id: &str) {
    tokio::time::timeout(Duration::from_secs(10), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(id)
            .await
            .unwrap();
    })
    .await
    .unwrap();
}

fn tools_for(
    fixture: &Fixture,
    address: std::net::SocketAddr,
    capacity: usize,
) -> (
    SubagentTools<ToolRegistry>,
    Arc<SubagentSession>,
    ConversationCatalog,
) {
    let (settings, snapshot, repository, catalog, session, _) = fixture.setup(address, capacity);
    let tools = SubagentTools::new(
        ToolRegistry::new(repository),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    (tools, session, catalog)
}

async fn seed(fixture: &Fixture) -> (String, tokio::net::TcpListener, std::path::PathBuf) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (tools, session, catalog) = tools_for(fixture, listener.local_addr().unwrap(), 1);
    let (_, spawned) = call(
        tools,
        "spawn_agent",
        json!({
            "task_name":"reader", "message":"original investigation", "fork_turns":"none"
        }),
    )
    .await;
    let id = success(&spawned)["agent_id"].as_str().unwrap().to_owned();
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let request = http_request(&mut stream).await;
    assert!(
        request["messages"]
            .to_string()
            .contains("original investigation")
    );
    http_answer(stream, json!({"content":"original finding"}), "stop").await;
    settle(&session, &id).await;
    session.shutdown().await;
    let path = catalog
        .workspace_dir()
        .join("subagents")
        .join(format!("{id}.jsonl"));
    (id, listener, path)
}

#[tokio::test]
async fn recovered_child_is_discovered_without_execution_then_explicitly_continued_and_closed() {
    let fixture = Fixture::new();
    let (id, listener, path) = seed(&fixture).await;
    let before = std::fs::read(&path).unwrap();
    let old_sessions = sessions(&before);
    let (tools, session, _) = tools_for(&fixture, listener.local_addr().unwrap(), 1);
    let (tools, listed) = call(tools, "list_agents", json!({})).await;
    let listed = success(&listed);
    assert_eq!(listed["agents"].as_array().unwrap().len(), 1);
    assert_eq!(listed["agents"][0]["agent_id"], id);
    assert_eq!(listed["agents"][0]["state"], "Unloaded");
    let (tools, sent) = call(
        tools,
        "send_message",
        json!({"target":id,"message":"information only"}),
    )
    .await;
    assert!(sent.is_error());
    assert!(sent.content().contains("SubagentUnloaded"));
    let (tools, interrupted) = call(tools, "interrupt_agent", json!({"target":id})).await;
    assert_eq!(success(&interrupted)["interrupt_requested"], false);
    assert!(session.children.lock().await.list().is_empty());
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "discovery and idle controls are read-only"
    );
    assert!(
        tokio::time::timeout(Duration::from_millis(30), listener.accept())
            .await
            .is_err()
    );

    let (tools, continued) = call(
        tools,
        "followup_task",
        json!({"target":"reader","message":"new explicit requirement"}),
    )
    .await;
    success(&continued);
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let request = http_request(&mut stream).await;
    let messages = request["messages"].to_string();
    assert!(messages.contains("original investigation"));
    assert!(messages.contains("original finding"));
    assert_eq!(messages.matches("new explicit requirement").count(), 1);
    assert!(!messages.contains("information only"));
    http_answer(stream, json!({"content":"continued finding"}), "stop").await;
    settle(&session, &id).await;
    let (_, closed) = call(tools, "close_agent", json!({"target":id})).await;
    assert_eq!(success(&closed)["closed"], true);
    session.shutdown().await;
    let after = std::fs::read(&path).unwrap();
    let new_sessions = sessions(&after);
    assert_eq!(
        new_sessions.difference(&old_sessions).count(),
        1,
        "same Thread gets exactly one new Session"
    );
    let rows = String::from_utf8(after).unwrap();
    let records: Vec<Value> = rows
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(records.iter().all(|row| row["thread_id"] == id));
    let continued_input = records
        .iter()
        .find(|row| {
            row["event"] == "collaboration_message"
                && row["message"]["content"] == "new explicit requirement"
        })
        .unwrap();
    assert_eq!(continued_input["message"]["source"]["thread_id"], "parent");
    assert_eq!(
        continued_input["message"]["source"]["session_id"],
        "parent-session"
    );
    assert!(!old_sessions.contains(continued_input["session_id"].as_str().unwrap()));
    assert_eq!(
        rows.matches("new explicit requirement").count(),
        1,
        "new requirement is persisted once"
    );
    assert!(rows.contains("continued finding"));

    let (tools, reopened, _) = tools_for(&fixture, listener.local_addr().unwrap(), 1);
    let (tools, listed) = call(tools, "list_agents", json!({})).await;
    assert!(success(&listed)["agents"].as_array().unwrap().is_empty());
    let (_, rejected) = call(
        tools,
        "followup_task",
        json!({"target":id,"message":"must not revive"}),
    )
    .await;
    assert!(rejected.is_error());
    assert!(rejected.content().contains("SubagentClosed"));
    assert!(reopened.children.lock().await.list().is_empty());
    reopened.shutdown().await;
}

fn sessions(bytes: &[u8]) -> std::collections::BTreeSet<String> {
    String::from_utf8_lossy(bytes)
        .lines()
        .filter_map(|line| {
            let row: Value = serde_json::from_str(line).unwrap();
            row["session_id"].as_str().map(str::to_owned)
        })
        .collect()
}

#[tokio::test]
async fn zero_capacity_rejects_recovery_without_modifying_history_and_unloaded_close_is_durable() {
    let fixture = Fixture::new();
    let (id, listener, path) = seed(&fixture).await;
    let before = std::fs::read(&path).unwrap();
    let (tools, session, _) = tools_for(&fixture, listener.local_addr().unwrap(), 0);
    let (tools, rejected) = call(
        tools,
        "followup_task",
        json!({"target":id,"message":"cannot start"}),
    )
    .await;
    assert!(rejected.is_error());
    assert!(rejected.content().contains("SubagentCapacityReached"));
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert!(session.children.lock().await.list().is_empty());
    let (_, closed) = call(tools, "close_agent", json!({"target":id})).await;
    assert_eq!(success(&closed)["closed"], true);
    assert_eq!(
        std::fs::read(&path).unwrap(),
        before,
        "unloaded close does not reopen the Thread log"
    );
    session.shutdown().await;
    let (tools, reopened, _) = tools_for(&fixture, listener.local_addr().unwrap(), 1);
    let (_, rejected) = call(
        tools,
        "followup_task",
        json!({"target":id,"message":"must remain closed"}),
    )
    .await;
    assert!(rejected.is_error());
    assert!(rejected.content().contains("SubagentClosed"));
    assert!(reopened.children.lock().await.list().is_empty());
    reopened.shutdown().await;
}

#[tokio::test]
async fn recovered_child_uses_current_configuration_for_its_saved_profile() {
    let fixture = Fixture::new();
    let (id, listener, path) = seed(&fixture).await;
    let before = std::fs::read(&path).unwrap();
    let address = listener.local_addr().unwrap();
    let (_, _, repository, catalog, unused, shared_tools) = fixture.setup(address, 1);
    unused.shutdown().await;
    let mut document: Value =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    document["models"]["services"]["strata"]["base_url"] = json!(format!("http://{address}/v1"));
    document["models"]["profiles"]["strata"]["model"] = json!("different-model");
    let settings = AppConfig::parse(&document.to_string()).unwrap();
    let snapshot = ModelSnapshot::prepare(settings.resolve_model(Some("strata")).unwrap()).unwrap();
    let factory = SessionFactory::new(repository.clone(), settings.clone(), shared_tools, false);
    let session = SubagentSession::new("parent".into(), factory, catalog);
    let tools = SubagentTools::new(
        ToolRegistry::new(repository),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (_, resumed) = call(
        tools,
        "followup_task",
        json!({"target":id,"message":"use current configuration"}),
    )
    .await;
    assert!(!resumed.is_error(), "{}", resumed.content());
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    let request = http_request(&mut stream).await;
    assert_eq!(request["model"], "different-model");
    http_answer(stream, json!({"content":"updated model"}), "stop").await;
    settle(&session, &id).await;
    assert!(std::fs::read(&path).unwrap().starts_with(&before));
    session.shutdown().await;
}
