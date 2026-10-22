use super::tests::{Fixture, http_answer, http_request};
use super::*;
use codebase_agent::{
    Agent, AgentLimits, HistoryEntry, ModelResponse, ProviderCallId, ToolCallIntent,
};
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
    let (tools, full) = call(
        tools,
        "parent",
        "spawn_agent",
        json!({"task_name":"replacement","message":"inspect"}),
    )
    .await;
    assert!(full.is_error());
    assert!(full.content().contains("SubagentCapacityReached"));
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
    assert!(old.content().contains("UnknownSubagent"));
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
