use codebase_agent::{
    Agent, AgentLimits, CompactionError, Compactor, HistoryEntry, JsonlThreadStore, ModelRequest,
    ModelResponse, ProviderCallId, RepositoryBinding, SessionIdentity, ToolCallIntent,
    ToolExecutor, ToolJob, ToolResult,
};

mod support;
use support::ScriptedModel;

struct Case(std::path::PathBuf);
impl Case {
    fn new() -> Self {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "world-state-lifecycle-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn store(&self) -> JsonlThreadStore {
        std::fs::create_dir_all(self.0.join("repository")).unwrap();
        let repository = RepositoryBinding::new(self.0.join("repository")).unwrap();
        JsonlThreadStore::create(self.0.join("thread.jsonl"), "world", &repository).unwrap()
    }
}
impl Drop for Case {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}
struct Host(&'static str);
impl ToolExecutor for Host {
    fn permission_context(&self) -> Option<String> {
        Some(self.0.to_owned())
    }
    fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
        Box::new(|_| ToolResult::success("large output ".repeat(500)))
    }
}
struct Summary;
impl Compactor for Summary {
    async fn compact(&mut self, request: &ModelRequest) -> Result<String, CompactionError> {
        assert!(
            request
                .history()
                .iter()
                .any(|e| matches!(e, HistoryEntry::WorldState(_)))
        );
        assert_eq!(
            request.instructions(),
            include_str!("../src/prompts/coding.md")
        );
        Ok("The tool completed its inspection.".into())
    }
}
fn states(history: &[HistoryEntry]) -> Vec<&codebase_agent::world_state::WorldStateUpdate> {
    history
        .iter()
        .filter_map(|e| match e {
            HistoryEntry::WorldState(u) => Some(u),
            _ => None,
        })
        .collect()
}

#[test]
fn equal_rule_counts_do_not_hide_changed_permission_paths_or_network_policy() {
    use codebase_agent::permissions::{NetworkPermission, PermissionSettings};
    let case = Case::new();
    for directory in ["repo", "a", "b"] {
        std::fs::create_dir_all(case.0.join(directory)).unwrap();
    }
    let repository = RepositoryBinding::new(case.0.join("repo")).unwrap();
    let source = |name: &str, network| {
        let settings = PermissionSettings {
            readonly: vec![case.0.join(name)],
            network,
            include_temp: false,
            ..PermissionSettings::default()
        };
        let permissions = settings.resolve(repository.root(), &[]).unwrap();
        let summary = permissions.summary();
        let registry = codebase_agent::ToolRegistry::new(repository.clone())
            .with_permissions(permissions)
            .unwrap();
        (summary, registry.world_state())
    };
    let (summary_a, first) = source("a", NetworkPermission::Deny);
    let (summary_b, second) = source("b", NetworkPermission::Deny);
    assert_eq!(
        summary_a, summary_b,
        "old summaries expose only rule counts"
    );
    let update = second.update_from(Some(&first)).unwrap();
    assert_eq!(
        update.changed,
        vec![codebase_agent::world_state::WorldStateSectionId::Permissions]
    );
    let (_, allowed) = source("b", NetworkPermission::Allow);
    let update = allowed.update_from(Some(&second)).unwrap();
    assert!(update.render().contains("network allowed"));
}

#[tokio::test]
async fn cancellation_after_preparation_does_not_accept_or_send_host_state() {
    struct CancellingHost(codebase_agent::TurnCancellation);
    impl ToolExecutor for CancellingHost {
        fn permission_context(&self) -> Option<String> {
            self.0.cancel();
            Some("CANCELLED_CANDIDATE".into())
        }
        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            panic!("no tools")
        }
    }
    let token = codebase_agent::TurnCancellation::new();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("must not run"),
        CancellingHost(token.clone()),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("cancel", "session").unwrap(),
    );
    assert!(matches!(
        agent.run_turn_with_cancellation("question", &token).await,
        Err(codebase_agent::TurnError::Cancelled)
    ));
    let (model, _, history) = agent.into_parts();
    assert!(model.received_requests().is_empty());
    assert!(states(history.entries()).is_empty());
}

#[tokio::test]
async fn automatic_compaction_rebuilds_state_before_the_first_post_compaction_sample_and_reopen() {
    let case = Case::new();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("call"),
                "inspect",
                "{}",
            )),
            ModelResponse::final_text("done"),
        ]),
        Host("CURRENT_HOST"),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("world", "first").unwrap(),
    )
    .with_auto_compactor(Summary, 1)
    .unwrap()
    .with_thread_store(case.store())
    .unwrap();
    agent.run_turn("inspect").await.unwrap();
    let (model, _, history, _) = agent.into_components();
    assert_eq!(model.received_requests().len(), 2);
    let post = model.received_requests()[1].history();
    assert!(matches!(
        post.first(),
        Some(HistoryEntry::CompactionSummary(_))
    ));
    assert_eq!(states(post).len(), 1);
    assert_eq!(states(post)[0], &states(post)[0].snapshot.full_update());
    assert!(states(post)[0].render().contains("CURRENT_HOST"));
    let reopened = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    assert_eq!(reopened.restored_history().entries(), history.entries());
    drop(reopened);
    let mut restored = Agent::with_tool_executor(
        ScriptedModel::respond_with("continued"),
        Host("CURRENT_HOST"),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("world", "second").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap())
    .unwrap();
    restored.run_turn("continue").await.unwrap();
    assert_eq!(
        states(restored.into_parts().0.received_requests()[0].history()).len(),
        1
    );
}

#[tokio::test]
async fn administrative_compaction_preserves_state_and_reopen_appends_current_session_changes() {
    let case = Case::new();
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("done"),
        Host("OLD_PERMISSION"),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("world", "first").unwrap(),
    )
    .with_thread_store(case.store())
    .unwrap();
    agent.run_turn("inspect").await.unwrap();
    drop(agent);
    let mut store = JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap();
    store.compact("Summary of prior work").unwrap();
    let prefix = store.restored_history().entries().to_vec();
    assert_eq!(states(&prefix).len(), 1);
    drop(store);
    let mut restored = Agent::with_tool_executor(
        ScriptedModel::respond_with("continued"),
        Host("NEW_PERMISSION"),
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("world", "second").unwrap(),
    )
    .with_thread_store(JsonlThreadStore::open(case.0.join("thread.jsonl")).unwrap())
    .unwrap();
    restored.run_turn("continue").await.unwrap();
    let (model, _, _) = restored.into_parts();
    let request = &model.received_requests()[0];
    assert!(request.history().starts_with(&prefix));
    assert_eq!(states(request.history()).len(), 2);
    assert!(
        states(request.history())[1]
            .render()
            .contains("NEW_PERMISSION")
    );
    assert!(!request.instructions().contains("PERMISSION"));
}

#[tokio::test]
async fn cancelled_first_preparation_does_not_freeze_next_turn_tool_prefix() {
    use codebase_agent::{ToolSpec, TurnCancellation, TurnError};
    use std::sync::{Arc, Mutex};

    struct MutableToolCatalog {
        definition: Arc<Mutex<&'static str>>,
        cancel_once: Mutex<Option<TurnCancellation>>,
    }

    impl ToolExecutor for MutableToolCatalog {
        fn specifications(&self) -> Vec<ToolSpec> {
            vec![ToolSpec::new(
                "local_inspect",
                *self.definition.lock().unwrap(),
                serde_json::json!({"type": "object", "properties": {}}),
            )]
        }

        fn mcp_runtime_view(&self) -> Option<codebase_agent::mcp::McpRuntimeView> {
            Some(Arc::new(|| codebase_agent::mcp::McpRuntimeStatus::Ready))
        }

        fn permission_context(&self) -> Option<String> {
            // The legacy prefix has been selected, but sampling is not yet admitted.
            if let Some(cancel) = self.cancel_once.lock().unwrap().take() {
                cancel.cancel();
            }
            Some("synthetic permissions".to_owned())
        }

        fn prepare(&mut self, _: &str, _: &str) -> ToolJob {
            panic!("no tools may execute")
        }
    }

    let cancelled = TurnCancellation::new();
    let definition = Arc::new(Mutex::new("obsolete declaration"));
    let mut agent = Agent::with_tool_executor(
        ScriptedModel::respond_with("second turn"),
        MutableToolCatalog {
            definition: definition.clone(),
            cancel_once: Mutex::new(Some(cancelled.clone())),
        },
        AgentLimits::new(1, 1_000_000).unwrap(),
        SessionIdentity::new("prefix-scope", "runtime").unwrap(),
    );
    assert!(matches!(
        agent.run_turn_with_cancellation("first", &cancelled).await,
        Err(TurnError::Cancelled)
    ));

    *definition.lock().unwrap() = "current declaration";
    agent.run_turn("second").await.unwrap();
    let (model, _, history) = agent.into_parts();
    assert_eq!(model.received_requests().len(), 1);
    assert_eq!(states(history.entries()).len(), 1);
    assert_eq!(
        model.received_requests()[0].tools()[0].description(),
        "current declaration",
        "an unadmitted turn cannot set the declared prefix of a future request"
    );
}
