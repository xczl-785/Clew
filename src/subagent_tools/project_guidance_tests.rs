//! Real parent and child Agents and the actual spawn/wait/follow-up tools.
//! An unauthenticated loopback Chat peer controls the disk edit boundary.
use super::tests::{Fixture, http_answer, http_request};
use super::*;
use codebase_agent::project_instructions::GlobalInstructionSource;
use codebase_agent::{Agent, AgentLimits, HistoryEntry, JsonlThreadStore};
use serde_json::Value;
use std::time::Duration;
use tokio::net::{TcpListener, TcpStream};

const GLOBAL_A: &str = "STAGE2_GLOBAL_A_FROZEN_73AD";
const GLOBAL_B: &str = "STAGE2_GLOBAL_B_CURRENT_719D";
const PROJECT: &str = "STAGE2_CHILD_REPOSITORY_GUIDANCE_409C";
const BLOCKED: &str = "STAGE2_READ_DENIED_CONTENT_51D0";
const PARENT_TASK: &str = "Parent single synthetic Task.";
const CHILD_FIRST: &str = "Child initial synthetic Task.";
const CHILD_FIRST_DONE: &str = "The child finished its initial fixture task.";
const CHILD_FOLLOW: &str = "Child synthetic follow-up Task.";
const CHILD_FOLLOW_DONE: &str = "The child finished its follow-up fixture task.";
const CHILD_NAME: &str = "scoped-guidance-child";
const DENIED_CALL: &str = "fixture-child-denied-read";

fn messages(request: &Value) -> &[Value] {
    request["messages"].as_array().expect("real Chat messages")
}

fn matching_items<'a>(request: &'a Value, marker: &str) -> Vec<(usize, &'a Value)> {
    messages(request)
        .iter()
        .enumerate()
        .filter(|(_, item)| item.to_string().contains(marker))
        .collect()
}

fn assert_user_guidance(request: &Value, marker: &str) -> usize {
    let matching = matching_items(request, marker);
    assert_eq!(matching.len(), 1, "exactly one current {marker} item");
    assert_eq!(matching[0].1["role"], "user", "guidance is not a grant");
    matching[0].0
}

fn has_tool(request: &Value, name: &str) -> bool {
    request["tools"]
        .as_array()
        .is_some_and(|tools| tools.iter().any(|tool| tool["function"]["name"] == name))
}

async fn tool(stream: TcpStream, call_id: &str, name: &str, arguments: Value) {
    http_answer(
        stream,
        json!({
            "tool_calls": [{
                "index":0, "id":call_id, "type":"function",
                "function":{"name":name,"arguments":arguments.to_string()}
            }]
        }),
        "tool_calls",
    )
    .await;
}

#[tokio::test]
async fn spawned_child_starts_with_parent_frozen_global_then_refreshes_for_real_followup() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, catalog, unused, shared) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    unused.shutdown().await;

    let app_root = fixture.0.join("synthetic-cba-home");
    std::fs::create_dir(&app_root).unwrap();
    let globals = app_root.join("AGENTS.md");
    std::fs::write(&globals, GLOBAL_A).unwrap();
    std::fs::create_dir(repository.root().join(".git")).unwrap();
    std::fs::write(repository.root().join("AGENTS.md"), PROJECT).unwrap();
    let inaccessible = repository.root().join("blocked.txt");
    std::fs::write(&inaccessible, BLOCKED).unwrap();

    let mut policy = settings.permissions().clone();
    policy.denied.push(inaccessible);
    let permissions = policy.resolve(repository.root(), &[]).unwrap();
    let source = GlobalInstructionSource::Directory(app_root);
    let factory = SessionFactory::new(repository.clone(), settings.clone(), shared.clone(), false)
        .with_global_instruction_source(source.clone())
        .with_parent_permissions(Some(permissions.clone()));
    let session = SubagentSession::new("parent".into(), factory, catalog.clone());
    let registry = ToolRegistry::new(repository)
        .with_permissions(permissions)
        .unwrap()
        .with_global_instruction_source(source)
        .unwrap();
    let tools = SubagentTools::new(
        registry,
        session.clone(),
        snapshot.clone(),
        settings,
        fixture.0.join("accounts"),
    );
    let mut parent = Agent::with_tool_executor(
        ProductionModel::new_fixed_target(snapshot.config.clone()),
        tools,
        AgentLimits::new(2, 1024 * 1024).unwrap(),
        SessionIdentity::new("parent", "parent-guidance-fixture-session").unwrap(),
    )
    .with_tool_execution_runtime(shared)
    .with_collaboration_inbox(session.inbox())
    .with_thread_store(catalog.create("parent").unwrap())
    .unwrap();

    let serve = async {
        let mut parent_requests = 0;
        let mut child_requests = 0;
        // Four parent tool calls + its answer; one child request for its
        // first Task and two for the follow-up (the second sees the denial).
        for _ in 0..8 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = http_request(&mut stream).await;
            if has_tool(&request, "spawn_agent") {
                parent_requests += 1;
                assert_user_guidance(&request, GLOBAL_A);
                assert_user_guidance(&request, PROJECT);
                assert!(matching_items(&request, GLOBAL_B).is_empty());
                match parent_requests {
                    1 => {
                        let spawn = request["tools"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .find(|tool| tool["function"]["name"] == "spawn_agent")
                            .unwrap();
                        let fork = &spawn["function"]["parameters"]["properties"]["fork_turns"];
                        assert_eq!(fork["default"], "none");
                        assert_eq!(fork["enum"], json!(["none", "all"]));
                        assert!(!matching_items(&request, PARENT_TASK).is_empty());
                        // A is already observable on the actual wire. Only
                        // then edit the authorized source before delivering
                        // the real model-produced spawn call.
                        std::fs::write(&globals, GLOBAL_B).unwrap();
                        tool(
                            stream,
                            "fixture-spawn",
                            "spawn_agent",
                            json!({"task_name":CHILD_NAME,"message":CHILD_FIRST}),
                        )
                        .await;
                    }
                    2 => tool(stream, "fixture-wait-first", "wait_agent", json!({})).await,
                    3 => {
                        assert!(
                            !matching_items(&request, CHILD_FIRST_DONE).is_empty(),
                            "follow-up must not be steering into the initial child Task"
                        );
                        tool(
                            stream,
                            "fixture-follow",
                            "followup_task",
                            json!({"target":CHILD_NAME,"message":CHILD_FOLLOW}),
                        )
                        .await;
                    }
                    4 => tool(stream, "fixture-wait-follow", "wait_agent", json!({})).await,
                    5 => {
                        assert!(!matching_items(&request, CHILD_FOLLOW_DONE).is_empty());
                        http_answer(
                            stream,
                            json!({"content":"Parent fixture complete."}),
                            "stop",
                        )
                        .await;
                    }
                    _ => panic!("unexpected parent sample"),
                }
            } else {
                child_requests += 1;
                assert!(has_tool(&request, "read_file"));
                assert!(!has_tool(&request, "followup_task"));
                assert!(
                    matching_items(&request, PARENT_TASK).is_empty(),
                    "omitting fork_turns does not import the parent's chat"
                );
                assert!(matching_items(&request, BLOCKED).is_empty());
                match child_requests {
                    1 => {
                        let a = assert_user_guidance(&request, GLOBAL_A);
                        assert_eq!(a, assert_user_guidance(&request, PROJECT));
                        assert!(matching_items(&request, GLOBAL_B).is_empty());
                        assert!(!matching_items(&request, CHILD_FIRST).is_empty());
                        http_answer(stream, json!({"content":CHILD_FIRST_DONE}), "stop").await;
                    }
                    2 | 3 => {
                        let b = assert_user_guidance(&request, GLOBAL_B);
                        assert!(messages(&request)[b].to_string().contains(PROJECT));
                        for (a, obsolete) in matching_items(&request, GLOBAL_A) {
                            assert_eq!(obsolete["role"], "user");
                            assert!(a < b, "no retained A can supersede current B");
                        }
                        assert!(!matching_items(&request, CHILD_FOLLOW).is_empty());
                        if child_requests == 2 {
                            tool(
                                stream,
                                DENIED_CALL,
                                "read_file",
                                json!({"path":"blocked.txt","start_line":1,"end_line":1}),
                            )
                            .await;
                        } else {
                            let denied = messages(&request)
                                .iter()
                                .find(|item| {
                                    item["role"] == "tool" && item["tool_call_id"] == DENIED_CALL
                                })
                                .expect("the genuine child read tool returned an outcome");
                            assert!(
                                denied["content"]
                                    .to_string()
                                    .to_ascii_lowercase()
                                    .contains("denied")
                            );
                            http_answer(stream, json!({"content":CHILD_FOLLOW_DONE}), "stop").await;
                        }
                    }
                    _ => panic!("unexpected child sample"),
                }
            }
        }
        (parent_requests, child_requests)
    };
    let cancellation = TurnCancellation::new();
    let (outcome, counts) = tokio::time::timeout(Duration::from_secs(20), async {
        tokio::join!(
            parent.run_turn_with_steering(
                TurnInput::new("guidance-parent-fixture-input", PARENT_TASK).unwrap(),
                &cancellation
            ),
            serve
        )
    })
    .await
    .expect("parent, tools, and child fixture finish without external requests");
    assert_eq!(counts, (5, 3));
    assert_eq!(outcome.unwrap().content(), "Parent fixture complete.");

    let (_, _, history) = parent.into_parts();
    let outputs: Vec<_> = history
        .entries()
        .iter()
        .filter_map(|entry| match entry {
            HistoryEntry::FunctionCallOutput(output) => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(outputs.len(), 4);
    assert!(outputs.iter().all(|output| !output.is_error()));
    let spawned: Value = serde_json::from_str(outputs[0].content()).unwrap();
    let child_id = spawned["agent_id"].as_str().expect("actual spawn receipt");
    let followup: Value = serde_json::from_str(outputs[2].content()).unwrap();
    assert_eq!(followup["accepted"], true);
    session.shutdown().await;
    let child_log = catalog
        .workspace_dir()
        .join("subagents")
        .join(format!("{child_id}.jsonl"));
    assert!(JsonlThreadStore::open(&child_log).is_ok());
    let stored = std::fs::read_to_string(child_log).unwrap();
    assert!(stored.contains(CHILD_FIRST_DONE) && stored.contains(CHILD_FOLLOW_DONE));
    let started_turns: Vec<_> = stored
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|record| record["event"] == "turn_started")
        .map(|record| record["turn_id"].as_u64().unwrap())
        .collect();
    assert_eq!(started_turns.len(), 2);
    assert_ne!(
        started_turns[0], started_turns[1],
        "follow-up is a new child Task"
    );
    for marker in [GLOBAL_A, GLOBAL_B, PROJECT, BLOCKED] {
        assert!(
            !stored.contains(marker),
            "child Thread retains no rule bodies"
        );
    }
}
