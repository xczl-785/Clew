use super::tests::{Fixture, http_answer, http_request};
use super::*;
use clew::{Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, ToolCallIntent};
use serde_json::Value;
use std::time::Duration;

async fn call<T: ToolExecutor>(
    tools: T,
    parent: &str,
    name: &str,
    arguments: Value,
) -> (T, ToolResult) {
    let model = support::ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("control"),
            name,
            arguments.to_string(),
        )),
        ModelResponse::final_text("control complete"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new(parent, format!("{parent}-session")).unwrap(),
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
    assert_eq!(outputs.len(), 1, "one terminal output per control call");
    let output = outputs[0];
    let result = if output.is_error() {
        ToolResult::failure(output.content())
    } else {
        ToolResult::success(output.content())
    };
    (tools, result)
}

fn success(result: &ToolResult) -> Value {
    assert!(!result.is_error(), "{}", result.content());
    serde_json::from_str(result.content()).unwrap()
}

#[tokio::test]
async fn model_tools_interrupt_resume_and_close_a_real_child_then_reuse_capacity() {
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, catalog, session, _) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    let (started, observed) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        let request = http_request(&mut first).await;
        assert!(
            request["messages"]
                .to_string()
                .contains("original question")
        );
        started.send(()).unwrap();
        // Keep the first request unanswered. Only interrupt can end this Turn.
        let (mut second, _) = listener.accept().await.unwrap();
        let next = http_request(&mut second).await;
        assert!(next["messages"].to_string().contains("revised requirement"));
        assert!(next["messages"].to_string().contains("original question"));
        http_answer(second, json!({"content":"revised finding"}), "stop").await;
        drop(first);
    });
    let tools = SubagentTools::new(
        ToolRegistry::new(repository),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (tools, spawned) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"reader","message":"original question","fork_turns":"none"}),
    )
    .await;
    let id = success(&spawned)["agent_id"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(10), observed)
        .await
        .unwrap()
        .unwrap();
    let (tools, interrupted) = call(
        tools,
        "parent",
        "interrupt_agent",
        json!({"target":"reader"}),
    )
    .await;
    let interrupted = success(&interrupted);
    assert_eq!(interrupted["agent_id"], id);
    assert_eq!(interrupted["interrupt_requested"], true);
    let (tools, followup) = call(
        tools,
        "parent",
        "followup_task",
        json!({"target":id,"message":"revised requirement"}),
    )
    .await;
    success(&followup);
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(&id)
            .await
            .unwrap();
    })
    .await
    .unwrap();
    let (tools, idle) = call(tools, "parent", "interrupt_agent", json!({"target":id})).await;
    assert_eq!(success(&idle)["interrupt_requested"], false);
    // An idle ordinary message is retained, without starting execution.
    // It pins the resident until it is consumed or the user closes the child.
    let (tools, kept) = call(
        tools,
        "parent",
        "send_message",
        json!({"target":id,"message":"unconsumed ordinary context"}),
    )
    .await;
    assert_eq!(success(&kept)["accepted"], true);
    let (tools, full) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"replacement","message":"inspect"}),
    )
    .await;
    assert!(full.is_error());
    assert!(full.content().contains("SubagentResidentsPinned"));
    let (tools, closed) = call(tools, "parent", "close_agent", json!({"target":id})).await;
    assert_eq!(success(&closed)["closed"], true);
    assert!(session.children.lock().await.list().is_empty());
    assert!(
        catalog
            .workspace_dir()
            .join("subagents")
            .join(format!("{id}.jsonl"))
            .is_file()
    );
    let (tools, old) = call(
        tools,
        "parent",
        "followup_task",
        json!({"target":id,"message":"too late"}),
    )
    .await;
    assert!(old.is_error());
    assert!(old.content().contains("SubagentClosed"));
    let (_, replacement) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"reader","message":"fresh identity"}),
    )
    .await;
    assert_ne!(success(&replacement)["agent_id"], id);
    session.shutdown().await;
}

#[tokio::test]
async fn lifecycle_tools_reject_invalid_targets_arguments_and_foreign_parent() {
    let fixture = Fixture::new();
    let (settings, snapshot, repository, _, session, _) =
        fixture.setup("127.0.0.1:9".parse().unwrap(), 1);
    let mut tools = SubagentTools::new(
        ToolRegistry::new(repository),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    for name in ["interrupt_agent", "close_agent"] {
        for (parent, arguments, expected) in [
            ("parent", json!({"target":"missing"}), "UnknownSubagent"),
            ("parent", json!({}), "InvalidArguments"),
            (
                "parent",
                json!({"target":"missing","message":"extra"}),
                "InvalidArguments",
            ),
            (
                "foreign",
                json!({"target":"missing"}),
                "ParentIdentityMismatch",
            ),
        ] {
            let (returned, result) = call(tools, parent, name, arguments).await;
            tools = returned;
            assert!(result.is_error(), "{name}: {}", result.content());
            assert!(
                result.content().contains(expected),
                "{name}: {}",
                result.content()
            );
        }
    }
    session.shutdown().await;
    for name in ["interrupt_agent", "close_agent"] {
        let (returned, result) = call(tools, "parent", name, json!({"target":"missing"})).await;
        tools = returned;
        assert!(result.is_error());
        assert!(result.content().contains("SubagentSessionClosed"));
    }
}

#[tokio::test]
async fn child_cannot_call_parent_lifecycle_tools_even_with_its_own_identity() {
    let fixture = Fixture::new();
    let mut tools = ChildTools {
        repository_tools: ToolRegistry::new(
            RepositoryBinding::new(fixture.0.join("repo")).unwrap(),
        ),
        identity: SessionIdentity::new("child", "child-session").unwrap(),
        parent: "parent".into(),
        parent_inbox: CollaborationInbox::default(),
        inbox: CollaborationInbox::default(),
    };
    for name in ["interrupt_agent", "close_agent"] {
        assert!(
            !tools
                .specifications()
                .iter()
                .any(|spec| spec.name() == name)
        );
        let (returned, result) = call(tools, "child", name, json!({"target":"parent"})).await;
        tools = returned;
        assert!(result.is_error(), "child unexpectedly managed parent");
    }
}

/// Deterministically cancel the parent after close has sealed child admission,
/// but before its async join can complete. This models a dropped tool waiter.
struct CancelAfterCloseAdmission<T> {
    inner: T,
    admitted: Arc<AtomicBool>,
    session: Arc<SubagentSession>,
}
impl<T: ToolExecutor> ToolExecutor for CancelAfterCloseAdmission<T> {
    fn specifications(&self) -> Vec<ToolSpec> {
        self.inner.specifications()
    }
    fn repository_binding(&self) -> Option<&RepositoryBinding> {
        self.inner.repository_binding()
    }
    fn prepare(&mut self, name: &str, arguments: &str) -> ToolJob {
        self.inner.prepare(name, arguments)
    }
    fn prepare_coordination(
        &mut self,
        name: &str,
        arguments: &str,
        context: ToolCallContext<'_>,
        cancellation: TurnCancellation,
    ) -> ToolFuture {
        let mut future =
            self.inner
                .prepare_coordination(name, arguments, context, cancellation.clone());
        if name != "close_agent" {
            return future;
        }
        let admitted = self.admitted.clone();
        let session = self.session.clone();
        Box::pin(async move {
            futures::future::poll_fn(move |cx| {
                if !admitted.swap(true, Ordering::SeqCst) {
                    assert!(
                        future.as_mut().poll(cx).is_pending(),
                        "gated child's close must join asynchronously"
                    );
                    assert!(
                        session.children.try_lock().is_ok(),
                        "close must release group lock before joining child"
                    );
                    cancellation.cancel();
                }
                std::task::Poll::Pending
            })
            .await
        })
    }
}

#[tokio::test]
async fn cancelling_parent_after_close_admission_does_not_reopen_or_detach_child() {
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, _, session, _) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    let tools = SubagentTools::new(
        ToolRegistry::new(repository),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (tools, created) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"reader","message":"inspect"}),
    )
    .await;
    let id = success(&created)["agent_id"].as_str().unwrap().to_owned();
    let (mut stream, _) = tokio::time::timeout(Duration::from_secs(10), listener.accept())
        .await
        .unwrap()
        .unwrap();
    http_request(&mut stream).await;
    let admitted = Arc::new(AtomicBool::new(false));
    let tools = CancelAfterCloseAdmission {
        inner: tools,
        admitted: admitted.clone(),
        session: session.clone(),
    };
    let model =
        support::ScriptedModel::from_responses([ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("close"),
            "close_agent",
            json!({"target":id}).to_string(),
        ))]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "cancel-close-session").unwrap(),
    );
    let result = tokio::time::timeout(Duration::from_secs(10), agent.run_turn("close child"))
        .await
        .unwrap();
    assert!(result.is_err());
    assert!(admitted.load(Ordering::SeqCst));
    let (_, tools, history) = agent.into_parts();
    assert_eq!(
        history
            .entries()
            .iter()
            .filter(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(_)))
            .count(),
        1
    );
    let (tools, late) = call(
        tools.inner,
        "parent",
        "followup_task",
        json!({"target":id,"message":"must not reopen"}),
    )
    .await;
    assert!(late.is_error(), "closing must reject new work");
    // The owner still owns cleanup after its first waiter disappears. Observe
    // completion, then a fresh create must reap the closed resident slot.
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            if !session
                .children
                .lock()
                .await
                .list()
                .iter()
                .any(|child| child.thread_id == id)
            {
                break;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let (_, replacement) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"reader","message":"replacement after cancelled waiter"}),
    )
    .await;
    assert_ne!(success(&replacement)["agent_id"], id);
    session.shutdown().await;
}

#[tokio::test]
async fn running_capacity_releases_after_finish_and_keeps_same_child_restorable() {
    let f = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repo, _catalog, session, _) =
        f.setup(listener.local_addr().unwrap(), 1);
    let (a_started, a_seen) = tokio::sync::oneshot::channel();
    let (unblock_a, wait_a) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut a, _) = listener.accept().await.unwrap();
        let request = http_request(&mut a).await;
        assert!(request["messages"].to_string().contains("A_ONLY_RESEARCH"));
        a_started.send(()).unwrap();
        wait_a.await.unwrap();
        http_answer(a, json!({"content":"A_RESEARCH_COMPLETE"}), "stop").await;
        let (mut b, _) = listener.accept().await.unwrap();
        let request = http_request(&mut b).await;
        assert!(request["messages"].to_string().contains("B_EXECUTES"));
        http_answer(b, json!({"content":"B_DONE"}), "stop").await;
        let (mut restored, _) = listener.accept().await.unwrap();
        let request = http_request(&mut restored).await;
        let raw = request["messages"].to_string();
        assert!(raw.contains("A_NEW_IMPLEMENTATION_SCOPE") && raw.contains("A_RESEARCH_COMPLETE"));
        http_answer(restored, json!({"content":"A_SECOND_DONE"}), "stop").await;
    });
    let tools = SubagentTools::new(
        ToolRegistry::new(repo),
        session.clone(),
        snapshot,
        settings,
        f.0.join("accounts"),
    );
    let (tools,a) = call(tools,"parent","spawn_agent",json!({"task_name":"research","message":"A_ONLY_RESEARCH: inspect; do not edit this first task."})).await;
    let a = success(&a)["agent_id"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(10), a_seen)
        .await
        .unwrap()
        .unwrap();
    let (tools, running_full) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"another","message":"B_EXECUTES"}),
    )
    .await;
    assert!(running_full.is_error());
    assert!(running_full.content().contains("SubagentCapacityReached"));
    // A full parent inbox rejects the terminal notice, but the host must retain
    // the actual delivery failure once this child is no longer resident.
    for n in 0..128 {
        session
            .inbox()
            .send(CollaborationMessage {
                id: format!("fill-parent-{n}"),
                source: CollaborationSource {
                    thread_id: "fixture".into(),
                    session_id: "fixture-session".into(),
                    turn_id: None,
                },
                kind: CollaborationKind::Message,
                content: "fill without triggering".into(),
                trigger_ids: vec![],
            })
            .unwrap();
    }
    unblock_a.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(10), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(&a)
            .await
            .unwrap();
    })
    .await
    .unwrap();
    let (tools, b) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"another","message":"B_EXECUTES"}),
    )
    .await;
    assert!(
        !b.is_error(),
        "finished research cannot occupy the execution seat: {}",
        b.content()
    );
    let b = success(&b)["agent_id"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(10), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(&b)
            .await
            .unwrap();
    })
    .await
    .unwrap();
    assert!(session.children.lock().await.read_handle(&a).is_none());
    let (tools, listing) = call(tools, "parent", "list_agents", json!({})).await;
    let listing = success(&listing);
    let agents = listing["agents"].as_array().unwrap();
    assert!(agents.iter().any(|row| row["agent_id"] == a
        && row["state"] == "Unloaded"
        && row["loaded"] == false
        && row["last_notification_delivered"] == false));

    let (tools, info) = call(
        tools,
        "parent",
        "send_message",
        json!({"target":a,"message":"A_INFO_NOT_A_TRIGGER"}),
    )
    .await;
    assert!(
        info.content().contains("SubagentUnloaded"),
        "{}",
        info.content()
    );
    let (_, next) = call(
        tools,
        "parent",
        "followup_task",
        json!({"target":a,"message":"A_NEW_IMPLEMENTATION_SCOPE: now implement."}),
    )
    .await;
    assert_eq!(success(&next)["accepted"], true);
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    tokio::time::timeout(Duration::from_secs(10), session.shutdown())
        .await
        .unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn idle_child_command_and_undelivered_completion_pin_residency_until_read_back() {
    let f = Fixture::new();
    let repo = f.0.join("repo");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, binding, _, session, runtime) =
        f.setup(listener.local_addr().unwrap(), 1);
    let server = tokio::spawn(async move {
        let receive = || async {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = http_request(&mut stream).await;
            (stream, request)
        };
        let tool = |id: &str, name: &str, arguments: Value| {
            json!({"tool_calls":[{
                "index":0,"id":id,"type":"function",
                "function":{"name":name,"arguments":arguments.to_string()}
            }]})
        };
        let (stream, first) = receive().await;
        assert!(
            first["messages"]
                .to_string()
                .contains("LAUNCH_COMMAND_ONCE")
        );
        let command = "while [ ! -f go.flag ]; do /bin/sleep .03; done; printf 'retained-child-output'; printf 'complete' > command-finished.txt";
        http_answer(
            stream,
            tool(
                "start-background",
                "run_command",
                json!({"command":command,"timeout":8,"yield_time_ms":50,"completion":"notify"}),
            ),
            "tool_calls",
        )
        .await;
        let (stream, after_yield) = receive().await;
        let mut outputs = after_yield["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|msg| msg["role"] == "tool");
        let result: Value =
            serde_json::from_str(outputs.next().unwrap()["content"].as_str().unwrap()).unwrap();
        assert_eq!(result["status"], "running");
        let process = result["process_id"].as_str().unwrap().to_owned();
        http_answer(
            stream,
            json!({"content":"child finished its turn while the command is still owned"}),
            "stop",
        )
        .await;
        let (stream, later) = receive().await;
        let wire = later["messages"].to_string();
        assert!(wire.contains("READ_BACK_COMPLETION"));
        assert!(
            wire.contains("<host-command-completions>") && wire.contains(&process),
            "{wire}"
        );
        http_answer(
            stream,
            tool(
                "collect-background",
                "poll_command",
                json!({"process_id":process,"yield_time_ms":1}),
            ),
            "tool_calls",
        )
        .await;
        let (stream, read_back) = receive().await;
        let returned = read_back["messages"]
            .as_array()
            .unwrap()
            .iter()
            .find(|msg| msg["tool_call_id"] == "collect-background")
            .unwrap();
        let value: Value = serde_json::from_str(returned["content"].as_str().unwrap()).unwrap();
        assert_eq!(value["resources_reclaimed"], true);
        assert_eq!(value["stdout"], "retained-child-output");
        http_answer(
            stream,
            json!({"content":"child saw completion and drained output"}),
            "stop",
        )
        .await;
        let (stream, b) = receive().await;
        assert!(b["messages"].to_string().contains("B_AFTER_RECLAIM"));
        http_answer(stream, json!({"content":"B final"}), "stop").await;
        let (stream, cold) = receive().await;
        assert!(cold["messages"].to_string().contains("A_COLD_CONTINUATION"));
        assert!(
            cold["messages"]
                .to_string()
                .contains("child saw completion and drained output")
        );
        http_answer(stream, json!({"content":"same A finished cold"}), "stop").await;
    });
    let tools = SubagentTools::new(
        ToolRegistry::new(binding),
        session.clone(),
        snapshot,
        settings,
        f.0.join("accounts"),
    );
    let (tools, a) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"a-command","message":"LAUNCH_COMMAND_ONCE"}),
    )
    .await;
    let a = success(&a)["agent_id"].as_str().unwrap().to_owned();
    let idle = |id: String| {
        let session = session.clone();
        async move {
            tokio::time::timeout(Duration::from_secs(10), async {
                session
                    .children
                    .lock()
                    .await
                    .wait_for_turn(&id)
                    .await
                    .unwrap()
            })
            .await
            .unwrap();
        }
    };
    idle(a.clone()).await;
    assert!(!repo.join("command-finished.txt").exists());
    let (tools, busy_command) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"b","message":"B_AFTER_RECLAIM"}),
    )
    .await;
    assert!(
        busy_command.content().contains("SubagentResidentsPinned"),
        "{}",
        busy_command.content()
    );
    assert!(session.children.lock().await.read_handle(&a).is_some());
    std::fs::write(repo.join("go.flag"), "run").unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        while runtime.snapshot().running != 0 || !repo.join("command-finished.txt").exists() {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await
    .unwrap();
    let (tools, not_consumed) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"b","message":"B_AFTER_RECLAIM"}),
    )
    .await;
    assert!(
        not_consumed.content().contains("SubagentResidentsPinned"),
        "{}",
        not_consumed.content()
    );
    let (tools, followed) = call(
        tools,
        "parent",
        "followup_task",
        json!({"target":a,"message":"READ_BACK_COMPLETION"}),
    )
    .await;
    assert_eq!(success(&followed)["delivery"], "admitted");
    idle(a.clone()).await;
    let (tools, b) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"b","message":"B_AFTER_RECLAIM"}),
    )
    .await;
    let b = success(&b)["agent_id"].as_str().unwrap().to_owned();
    idle(b).await;
    assert!(session.children.lock().await.read_handle(&a).is_none());
    let (_, cold) = call(
        tools,
        "parent",
        "followup_task",
        json!({"target":a,"message":"A_COLD_CONTINUATION"}),
    )
    .await;
    assert_eq!(success(&cold)["agent_id"], a);
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    idle(a).await;
    session.shutdown().await;
    assert_eq!(runtime.snapshot().running, 0);
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn followup_replaces_task_scope_but_not_real_child_permissions() {
    let f = Fixture::new();
    let workspace = f.0.join("repo");
    std::fs::create_dir(workspace.join(".git")).unwrap();
    std::fs::write(workspace.join(".git/protected.txt"), "unchanged\n").unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repo, catalog, session, _) =
        f.setup(listener.local_addr().unwrap(), 1);
    let (sampled, observed) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut a, _) = listener.accept().await.unwrap();
        let first = http_request(&mut a).await;
        assert!(
            first["messages"]
                .to_string()
                .contains("READ_ONLY_ON_FIRST_ASSIGNMENT")
        );
        http_answer(
            a,
            json!({"content":"initial inspection is done; no writes"}),
            "stop",
        )
        .await;
        let (mut a, _) = listener.accept().await.unwrap();
        let new = http_request(&mut a).await;
        let inputs = new["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|m| m["content"].as_str())
            .collect::<Vec<_>>();
        assert!(
            inputs
                .iter()
                .any(|s| s.contains("READ_ONLY_ON_FIRST_ASSIGNMENT"))
        );
        let (header, payload) = inputs
            .iter()
            .find_map(|s| {
                s.split_once('\n')
                    .filter(|(_, body)| body.contains("WRITE_NOW_THIS_ASSIGNMENT"))
            })
            .unwrap();
        assert!(
            header.contains("earlier task-only scope is historical")
                && header.contains("No change to actual permissions")
        );
        let trigger: CollaborationMessage = serde_json::from_str(payload).unwrap();
        assert_eq!(trigger.kind, CollaborationKind::Trigger);
        assert_eq!(trigger.source.thread_id, "parent");
        sampled.send(trigger.id).unwrap();
        let command = "printf 'wrote-once\n' >> allowed.txt; if printf 'tampered\n' > .git/protected.txt; then exit 19; fi; printf 'host-denied-protected'";
        http_answer(a, json!({"tool_calls":[{"index":0,"id":"write-in-followup","type":"function",
            "function":{"name":"run_command","arguments":json!({"command":command,"timeout":4,"yield_time_ms":1000}).to_string()}}]}), "tool_calls").await;
        let (mut a, _) = listener.accept().await.unwrap();
        let result = http_request(&mut a).await;
        let output: Value = serde_json::from_str(
            result["messages"]
                .as_array()
                .unwrap()
                .iter()
                .find(|m| m["tool_call_id"] == "write-in-followup")
                .unwrap()["content"]
                .as_str()
                .unwrap(),
        )
        .unwrap();
        assert_eq!(output["exit_code"], 0, "{output}");
        assert_eq!(output["stdout"], "host-denied-protected");
        http_answer(
            a,
            json!({"content":"new assignment done; protected path was denied"}),
            "stop",
        )
        .await;
    });
    let tools = SubagentTools::new(
        ToolRegistry::new(repo),
        session.clone(),
        snapshot,
        settings,
        f.0.join("accounts"),
    );
    let (tools, created) = call(tools,"parent","spawn_agent",json!({"task_name":"researcher","message":"READ_ONLY_ON_FIRST_ASSIGNMENT: investigate only, no writes for this task."})).await;
    let created = success(&created);
    let child = created["agent_id"].as_str().unwrap().to_owned();
    assert_eq!(created["delivery"], "recorded");
    let initial_id = created["trigger_id"].as_str().unwrap();
    let idle = || async {
        tokio::time::timeout(Duration::from_secs(10), async {
            session
                .children
                .lock()
                .await
                .wait_for_turn(&child)
                .await
                .unwrap()
        })
        .await
        .unwrap()
    };
    idle().await;
    assert!(!workspace.join("allowed.txt").exists());
    let (tools, sent) = call(
        tools,
        "parent",
        "send_message",
        json!({"target":child,"message":"INFORMATION_ONLY"}),
    )
    .await;
    assert_eq!(success(&sent)["accepted"], true);
    assert!(
        session
            .children
            .lock()
            .await
            .list()
            .iter()
            .all(|i| i.state == clew::subagents::SubagentState::Idle)
    );
    let (_, followed) = call(tools,"parent","followup_task",json!({"target":child,"message":"WRITE_NOW_THIS_ASSIGNMENT: implement and report actual host denial separately."})).await;
    let followed = success(&followed);
    assert_eq!(followed["agent_id"], child);
    assert_eq!(followed["delivery"], "admitted");
    let id = followed["trigger_id"].as_str().unwrap();
    assert_eq!(
        id,
        tokio::time::timeout(Duration::from_secs(10), observed)
            .await
            .unwrap()
            .unwrap()
    );
    tokio::time::timeout(Duration::from_secs(10), server)
        .await
        .unwrap()
        .unwrap();
    idle().await;
    let raw = catalog
        .workspace_dir()
        .join("subagents")
        .join(format!("{child}.jsonl"));
    let records: Vec<Value> = std::fs::read_to_string(raw)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(
        records
            .iter()
            .any(|row| row["event"] == "collaboration_message" && row.to_string().contains(id)),
        "followup must persist its same trigger ID"
    );
    struct ReadResults(Arc<Mutex<Vec<CollaborationMessage>>>);
    impl clew::Model for ReadResults {
        async fn sample(
            &mut self,
            request: clew::ModelRequest,
        ) -> Result<ModelResponse, clew::ModelError> {
            self.0
                .lock()
                .unwrap()
                .extend(request.history().iter().filter_map(|entry| match entry {
                    HistoryEntry::Collaboration(message) => Some(message.clone()),
                    _ => None,
                }));
            Ok(ModelResponse::final_text("received child facts"))
        }
    }
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let mut parent = Agent::new(
        ReadResults(recorded.clone()),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "parent-observer").unwrap(),
    )
    .with_collaboration_inbox(session.inbox());
    parent
        .run_turn("Read the already received child outcomes")
        .await
        .unwrap();
    let messages = std::mem::take(&mut *recorded.lock().unwrap());
    for (expected_turn, trigger) in [(1, initial_id), (2, id)] {
        let result = messages
            .iter()
            .find(|msg| {
                msg.kind == CollaborationKind::Result && msg.source.turn_id == Some(expected_turn)
            })
            .unwrap();
        assert_eq!(result.source.thread_id, child);
        assert_eq!(result.trigger_ids, [trigger]);
        let receipt: Value = serde_json::from_str(&result.content).unwrap();
        assert_eq!(receipt["recorded_trigger_ids"], json!([trigger]));
        assert_eq!(receipt["sampled_trigger_ids"], json!([trigger]));
    }
    assert_eq!(
        std::fs::read_to_string(workspace.join("allowed.txt")).unwrap(),
        "wrote-once\n"
    );
    assert_eq!(
        std::fs::read_to_string(workspace.join(".git/protected.txt")).unwrap(),
        "unchanged\n"
    );
    session.shutdown().await;
}

#[tokio::test]
async fn busy_followups_reuse_one_running_turn_and_correlate_both_triggers() {
    let f = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, binding, catalog, session, _) =
        f.setup(listener.local_addr().unwrap(), 1);
    let (running, ready) = tokio::sync::oneshot::channel();
    let (finish_first, finish_requested) = tokio::sync::oneshot::channel();
    let server = tokio::spawn(async move {
        let (mut first, _) = listener.accept().await.unwrap();
        let wire = http_request(&mut first).await;
        assert!(
            wire["messages"]
                .to_string()
                .contains("ORIGINAL_BUSY_ASSIGNMENT")
        );
        running.send(()).unwrap();
        finish_requested.await.unwrap();
        assert!(
            tokio::time::timeout(Duration::from_millis(30), listener.accept())
                .await
                .is_err(),
            "busy followups must not perform a concurrent sample"
        );
        http_answer(
            first,
            json!({"content":"interim answer from first sample"}),
            "stop",
        )
        .await;
        let (mut next, _) = listener.accept().await.unwrap();
        let wire = http_request(&mut next).await;
        let messages = wire["messages"].as_array().unwrap();
        let triggers = messages
            .iter()
            .filter_map(|m| {
                let (_header, body) = m["content"].as_str()?.split_once('\n')?;
                serde_json::from_str::<CollaborationMessage>(body).ok()
            })
            .filter(|m| m.kind == CollaborationKind::Trigger)
            .collect::<Vec<_>>();
        assert_eq!(
            triggers
                .iter()
                .map(|m| m.content.as_str())
                .collect::<Vec<_>>(),
            ["BUSY_FOLLOWUP_A", "BUSY_FOLLOWUP_B"]
        );
        http_answer(
            next,
            json!({"content":"only this combined terminal result"}),
            "stop",
        )
        .await;
        triggers.into_iter().map(|m| m.id).collect::<Vec<_>>()
    });
    let tools = SubagentTools::new(
        ToolRegistry::new(binding),
        session.clone(),
        snapshot,
        settings,
        f.0.join("accounts"),
    );
    let (tools, spawn) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"busy","message":"ORIGINAL_BUSY_ASSIGNMENT"}),
    )
    .await;
    let spawn = success(&spawn);
    let id = spawn["agent_id"].as_str().unwrap().to_owned();
    tokio::time::timeout(Duration::from_secs(10), ready)
        .await
        .unwrap()
        .unwrap();
    let mut tools = tools;
    let mut ids = Vec::new();
    for message in ["BUSY_FOLLOWUP_A", "BUSY_FOLLOWUP_B"] {
        let (after, followed) = call(
            tools,
            "parent",
            "followup_task",
            json!({"target":id,"message":message}),
        )
        .await;
        tools = after;
        let followed = success(&followed);
        assert_eq!(followed["agent_id"], id);
        assert_eq!(followed["delivery"], "admitted");
        ids.push(followed["trigger_id"].as_str().unwrap().to_owned());
    }
    finish_first.send(()).unwrap();
    assert_eq!(
        ids,
        tokio::time::timeout(Duration::from_secs(10), server)
            .await
            .unwrap()
            .unwrap()
    );
    tokio::time::timeout(Duration::from_secs(10), async {
        session
            .children
            .lock()
            .await
            .wait_for_turn(&id)
            .await
            .unwrap()
    })
    .await
    .unwrap();
    let path = catalog
        .workspace_dir()
        .join("subagents")
        .join(format!("{id}.jsonl"));
    let records = std::fs::read_to_string(path).unwrap();
    assert_eq!(records.matches("\"event\":\"turn_started\"").count(), 1);
    assert_eq!(records.matches("\"event\":\"turn_completed\"").count(), 1);
    for id in ids {
        assert_eq!(records.matches(&id).count(), 1);
    }
    drop(tools);
    session.shutdown().await;
}

#[path = "../../tests/fixtures/mcp/http.rs"]
mod mcp_http;

#[tokio::test]
async fn managed_child_mcp_uses_parent_policy_rechecks_revocation_and_closes_connection() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    use mcp_http::{Reply, Server};
    let peer = Server::listen(|req| {
        if req.method == "DELETE" {return Reply::status("204 No Content","")}
        if req.method == "GET" {return Reply::status("405 Method Not Allowed","")}
        let rpc=|result:Value| Reply::json(json!({"jsonrpc":"2.0","id":req.body["id"],"result":result}));
        match req.body["method"].as_str().unwrap() {
            "initialize"=>rpc(json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"demo","version":"1"}})).with_header("Mcp-Session-Id","child-fixture"),
            "notifications/initialized"=>Reply::status("202 Accepted",""),
            "tools/list"=>rpc(json!({"tools":[{"name":"lookup","inputSchema":{"type":"object"}},{"name":"unselected","inputSchema":{"type":"object"}}]})),
            "tools/call"=>rpc(json!({"content":[{"type":"text","text":"verified-child-result"}]})),
            _=>panic!("unexpected MCP request")
        }
    }).await;
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, catalog, unused, shared) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    unused.shutdown().await;
    let path = fixture.0.join("config.json");
    let mut config: Value =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    config["models"]["services"]["strata"]["base_url"] =
        json!(format!("http://{}/v1", listener.local_addr().unwrap()));
    config["subagents"] = json!({"max_agents":1});
    config["mcp"] = json!({"servers":{"fixture":{"enabled":true,"transport":"streamable_http","url":peer.url("/mcp"),"enabled_tools":["lookup"]}}});
    std::fs::write(&path, config.to_string()).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let factory = SessionFactory::new(repository.clone(), settings.clone(), shared, false)
        .with_skill_environment(crate::model_runtime::SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(fixture.0.join("app")),
            home: fixture.0.join("home"),
            discovery_directory: repository.root().to_owned(),
            config_path: path.clone(),
        })
        .with_parent_permissions(Some(
            settings
                .permissions()
                .resolve(repository.root(), &[])
                .unwrap(),
        ))
        .with_parent_approval_broker(Some(broker.clone()));
    let session = SubagentSession::new("parent".into(), factory, catalog);
    let tools = SubagentTools::new(
        ToolRegistry::new(repository),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let (_tools, spawned) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"reader","message":"inspect","fork_turns":"none"}),
    )
    .await;
    let id = success(&spawned)["agent_id"].as_str().unwrap().to_owned();
    let run = async {
        for n in 0..2 {
            let (mut socket, _) = tokio::time::timeout(Duration::from_secs(6), listener.accept())
                .await
                .expect("child model request")
                .unwrap();
            let request = http_request(&mut socket).await;
            let messages = request["messages"].as_array().unwrap();
            let visible = mcp_http::published_mcp_catalog(messages);
            assert_eq!(
                visible.keys().map(String::as_str).collect::<Vec<_>>(),
                ["mcp__fixture__lookup"]
            );
            if n == 1 {
                assert!(
                    messages
                        .last()
                        .unwrap()
                        .to_string()
                        .contains("verified-child-result")
                );
            }
            let args = json!({"tool":"mcp__fixture__lookup","arguments":{}});
            http_answer(socket,json!({"tool_calls":[{"index":0,"id":format!("lookup-{n}"),"type":"function","function":{"name":"call_mcp_tool","arguments":args.to_string()}}]}),"tool_calls").await;
            let pending = tokio::time::timeout(Duration::from_secs(4), async {
                loop {
                    if let Some(pending) = broker.pending().pop() {
                        break pending;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("child approval request");
            assert_eq!(pending.identity.thread_id, id);
            if n == 1 {
                config["mcp"]["servers"]["fixture"]["enabled"] = json!(false);
                std::fs::write(&path, config.to_string()).unwrap();
            }
            broker
                .respond(pending.request_id, Decision::Approved)
                .unwrap();
        }
        let (mut socket, _) = listener.accept().await.unwrap();
        let request = http_request(&mut socket).await;
        let output = request["messages"].as_array().unwrap().last().unwrap();
        assert_eq!(output["role"], "tool");
        assert!(!output.to_string().contains("verified-child-result"));
        http_answer(socket, json!({"content":"done"}), "stop").await;
        session
            .children
            .lock()
            .await
            .wait_for_turn(&id)
            .await
            .unwrap();
        session.shutdown().await;
    };
    tokio::time::timeout(Duration::from_secs(15), run)
        .await
        .unwrap();
    let traffic = peer.requests();
    assert_eq!(
        traffic
            .iter()
            .filter(|r| r.body["method"] == "tools/call")
            .count(),
        1
    );
    assert_eq!(traffic.iter().filter(|r| r.method == "DELETE").count(), 1);
}

#[tokio::test]
async fn managed_child_searches_its_own_scope_without_inheriting_parent_loaded_tools() {
    use clew::approvals::{ApprovalBroker, ApprovalMode, Decision};
    use mcp_http::{Reply, Server};
    let names = |side: &str, special: &str| {
        std::iter::once(special.to_owned())
            .chain((0..25).map(|i| format!("{side}_other_{i}")))
            .collect::<Vec<_>>()
    };
    let parent_names = names("parent", "parent_only");
    let child_names = names("child", "child_lookup");
    let peer = Server::listen({
        let parent_names = parent_names.clone();
        let child_names = child_names.clone();
        move |req| {
            if req.method == "DELETE" {
                return Reply::status("204 No Content", "");
            }
            if req.method == "GET" {
                return Reply::status("405 Method Not Allowed", "");
            }
            let parent = req.path == "/parent";
            let names = if parent { &parent_names } else { &child_names };
            let rpc = |result: Value| Reply::json(json!({"jsonrpc":"2.0","id":req.body["id"],"result":result}));
            match req.body["method"].as_str().unwrap() {
                "initialize" => rpc(json!({"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"scoped-fixture","version":"1"}}))
                    .with_header("Mcp-Session-Id", if parent { "parent-search-session" } else { "child-search-session" }),
                "notifications/initialized" => Reply::status("202 Accepted", ""),
                "tools/list" => rpc(json!({"tools":names.iter().map(|name| json!({"name":name,"inputSchema":{"type":"object"}})).collect::<Vec<_>>()})),
                "tools/call" => {
                    assert!(!parent, "search must not call any parent MCP tool");
                    assert_eq!(req.body["params"]["name"], "child_lookup");
                    rpc(json!({"content":[{"type":"text","text":"child fixture result"}]}))
                }
                _ => panic!("unexpected MCP request"),
            }
        }
    })
    .await;
    let fixture = Fixture::new();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (settings, snapshot, repository, catalog, unused, shared) =
        fixture.setup(listener.local_addr().unwrap(), 1);
    unused.shutdown().await;
    let path = fixture.0.join("config.json");
    let mut config: Value =
        serde_json::from_str(include_str!("../../config.example.json")).unwrap();
    config["models"]["services"]["strata"]["base_url"] =
        json!(format!("http://{}/v1", listener.local_addr().unwrap()));
    config["subagents"] = json!({"max_agents":1});
    config["mcp"] = json!({"servers":{"child_fixture":{"enabled":true,"transport":"streamable_http","url":peer.url("/child"),"enabled_tools":child_names}}});
    std::fs::write(&path, config.to_string()).unwrap();
    let parent_config = serde_json::from_value(json!({"servers":{"parent_fixture":{"enabled":true,"transport":"streamable_http","url":peer.url("/parent"),"enabled_tools":parent_names}}})).unwrap();
    let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
    let permissions = settings
        .permissions()
        .resolve(repository.root(), &[])
        .unwrap();
    let factory = SessionFactory::new(repository.clone(), settings.clone(), shared, false)
        .with_skill_environment(crate::model_runtime::SkillEnvironment {
            application: clew::local_data_root::LocalDataRoot::new(fixture.0.join("app")),
            home: fixture.0.join("home"),
            discovery_directory: repository.root().to_owned(),
            config_path: path,
        })
        .with_parent_permissions(Some(permissions.clone()))
        .with_parent_approval_broker(Some(broker.clone()));
    let session = SubagentSession::new("parent".into(), factory, catalog);
    let tools = SubagentTools::new(
        ToolRegistry::new(repository)
            .with_permissions(permissions)
            .unwrap()
            .with_approvals(broker.session("parent", "parent-search"))
            .with_mcp_config(parent_config)
            .unwrap(),
        session.clone(),
        snapshot,
        settings,
        fixture.0.join("accounts"),
    );
    let model = support::ScriptedModel::from_responses([
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("parent-search"),
            "tool_search",
            json!({"query":"parent_only"}).to_string(),
        )),
        ModelResponse::tool_call(ToolCallIntent::new(
            ProviderCallId::new("parent-spawn"),
            "spawn_agent",
            json!({"task_name":"reader","message":"Inspect your tool scope.","fork_turns":"all"})
                .to_string(),
        )),
        ModelResponse::final_text("delegated"),
    ]);
    let mut agent = Agent::with_tool_executor(
        model,
        tools,
        AgentLimits::new(2, 1_000_000).unwrap(),
        SessionIdentity::new("parent", "parent-search").unwrap(),
    );
    tokio::time::timeout(
        Duration::from_secs(10),
        agent.run_turn("Find a fixture and delegate."),
    )
    .await
    .unwrap()
    .unwrap();
    let (_, tools, history) = agent.into_parts();
    let outputs: Vec<Value> = history
        .entries()
        .iter()
        .filter_map(|entry| {
            let HistoryEntry::FunctionCallOutput(output) = entry else {
                return None;
            };
            assert!(!output.is_error(), "{}", output.content());
            Some(serde_json::from_str(output.content()).unwrap())
        })
        .collect();
    assert_eq!(
        outputs[0]["matches"][0]["tool"],
        "mcp__parent_fixture__parent_only"
    );
    assert_eq!(outputs[0]["matches"][0]["state"], "loaded");
    let id = outputs[1]["agent_id"].as_str().unwrap().to_owned();
    let run = async {
        for step in 0..3 {
            let (mut socket, _) = listener.accept().await.unwrap();
            let request = http_request(&mut socket).await;
            let rendered = request.to_string();
            assert!(!rendered.contains("parent_fixture"));
            assert!(!rendered.contains("parent_only"));
            let messages = request["messages"].as_array().unwrap();
            let visible = mcp_http::published_mcp_catalog(messages);
            if step == 0 {
                assert!(rendered.contains("child_fixture"));
                assert!(!rendered.contains("child_other_"));
                assert!(visible.is_empty(), "{visible:?}");
                http_answer(socket, json!({"tool_calls":[{"index":0,"id":"child-search","type":"function",
                    "function":{"name":"tool_search","arguments":"{\"query\":\"child_lookup\"}"}}]}), "tool_calls").await;
            } else if step == 1 {
                assert!(visible.contains_key("mcp__child_fixture__child_lookup"));
                assert!(visible.len() <= 5);
                assert!(
                    visible
                        .keys()
                        .all(|name| name.starts_with("mcp__child_fixture__"))
                );
                let result: Value = serde_json::from_str(
                    messages
                        .iter()
                        .rev()
                        .find(|message| message["role"] == "tool")
                        .unwrap()["content"]
                        .as_str()
                        .unwrap(),
                )
                .unwrap();
                assert_eq!(
                    result["matches"][0]["tool"],
                    "mcp__child_fixture__child_lookup"
                );
                http_answer(socket, json!({"tool_calls":[{"index":0,"id":"child-read","type":"function",
                    "function":{"name":"call_mcp_tool","arguments":"{\"tool\":\"mcp__child_fixture__child_lookup\",\"arguments\":{}}"}}]}), "tool_calls").await;
                let pending = loop {
                    if let Some(pending) = broker.pending().pop() {
                        break pending;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                };
                assert_eq!(pending.identity.thread_id, id);
                broker
                    .respond(pending.request_id, Decision::Approved)
                    .unwrap();
            } else {
                assert!(
                    messages
                        .last()
                        .unwrap()
                        .to_string()
                        .contains("child fixture result")
                );
                http_answer(socket, json!({"content":"done"}), "stop").await;
            }
        }
        session
            .children
            .lock()
            .await
            .wait_for_turn(&id)
            .await
            .unwrap();
        drop(tools);
        session.shutdown().await;
    };
    tokio::time::timeout(Duration::from_secs(15), run)
        .await
        .unwrap();
    let traffic = peer.requests();
    assert_eq!(
        traffic
            .iter()
            .filter(|req| req.body["method"] == "tools/call")
            .count(),
        1
    );
    assert_eq!(
        traffic
            .iter()
            .filter(|req| req.method == "DELETE" && req.path == "/child")
            .count(),
        1
    );
}
