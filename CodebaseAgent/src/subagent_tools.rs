//! Application adapter for the shared child runtime. No UI or alternate Agent loop.
use crate::app_config::AppConfig;
use crate::model_runtime::{ModelSnapshot, SessionFactory};
use codebase_agent::subagent_context::{ForkHistory, SubagentOrigin};
use codebase_agent::subagents::SubagentRuntime;
use codebase_agent::{
    ConversationCatalog, ModelCompactor, ProductionModel, RepositoryBinding, SessionIdentity,
    ToolCallContext, ToolConcurrency, ToolExecutor, ToolJob, ToolRegistry, ToolResult, ToolSpec,
    TurnCancellation, TurnInput,
};
use serde::Deserialize;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Children = SubagentRuntime<ProductionModel, ToolRegistry, ModelCompactor<ProductionModel>>;

/// Owned by the application for one parent Thread, not by a parent Turn.
pub(crate) struct SubagentSession {
    parent: String,
    factory: Mutex<SessionFactory>,
    catalog: ConversationCatalog,
    children: tokio::sync::Mutex<Children>,
    closed: AtomicBool,
}

impl SubagentSession {
    pub fn new(parent: String, factory: SessionFactory, catalog: ConversationCatalog) -> Arc<Self> {
        let children = factory.subagent_runtime(&parent);
        Arc::new(Self {
            parent,
            factory: Mutex::new(factory),
            catalog,
            children: tokio::sync::Mutex::new(children),
            closed: AtomicBool::new(false),
        })
    }

    /// The composition root must await this before switching parent sessions.
    pub async fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.children.lock().await.shutdown().await;
    }
}

pub(crate) struct SubagentTools<T> {
    repository_tools: T,
    session: Arc<SubagentSession>,
    model: ModelSnapshot,
    settings: AppConfig,
    accounts_root: std::path::PathBuf,
    executor: tokio::runtime::Handle,
}

impl<T> SubagentTools<T> {
    pub fn new(
        repository_tools: T,
        session: Arc<SubagentSession>,
        model: ModelSnapshot,
        settings: AppConfig,
        accounts_root: std::path::PathBuf,
    ) -> Self {
        Self {
            repository_tools,
            session,
            model,
            settings,
            accounts_root,
            executor: tokio::runtime::Handle::current(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SpawnArguments {
    task_name: String,
    message: String,
    #[serde(default)]
    fork_turns: ForkHistory,
    model_profile: Option<String>,
}

fn failed(code: &str) -> ToolResult {
    ToolResult::failure(json!({"error":{"code":code}}).to_string())
}

impl<T: ToolExecutor> ToolExecutor for SubagentTools<T> {
    fn specifications(&self) -> Vec<ToolSpec> {
        let mut specifications = self.repository_tools.specifications();
        specifications.push(ToolSpec::new(
            "spawn_agent",
            "Create a direct child to investigate a part of this read-only repository. Creation returns after initial input is recorded, without waiting for the child's answer. Inherited history is filtered ancestor background. model_profile selects an existing configured model and its reasoning policy.",
            json!({"type":"object","properties":{
                "task_name":{"type":"string"},"message":{"type":"string"},
                "fork_turns":{"type":"string","enum":["none","all"],"default":"all"},
                "model_profile":{"type":"string"}
            },"required":["task_name","message"],"additionalProperties":false}),
        ).with_concurrency(ToolConcurrency::Shared));
        specifications
    }

    fn repository_binding(&self) -> Option<&RepositoryBinding> {
        self.repository_tools.repository_binding()
    }

    fn prepare(&mut self, name: &str, arguments: &str) -> ToolJob {
        if name == "spawn_agent" {
            return Box::new(|_| failed("MissingParentContext"));
        }
        self.repository_tools.prepare(name, arguments)
    }

    fn prepare_in_context(
        &mut self,
        name: &str,
        arguments: &str,
        context: ToolCallContext<'_>,
    ) -> ToolJob {
        if name != "spawn_agent" {
            return self
                .repository_tools
                .prepare_in_context(name, arguments, context);
        }
        if context.identity.thread_id().as_str() != self.session.parent {
            return Box::new(|_| failed("ParentIdentityMismatch"));
        }
        let Ok(args) = serde_json::from_str::<SpawnArguments>(arguments) else {
            return Box::new(|_| failed("InvalidArguments"));
        };
        if args.message.trim().is_empty() || args.task_name.trim().is_empty() {
            return Box::new(|_| failed("InvalidArguments"));
        }
        let Ok(origin) = SubagentOrigin::from_history(
            &self.session.parent,
            &args.task_name,
            args.fork_turns,
            context.history,
        ) else {
            return Box::new(|_| failed("InvalidInheritedContext"));
        };
        let session = self.session.clone();
        let model = self.model.clone();
        let settings = self.settings.clone();
        let accounts_root = self.accounts_root.clone();
        let executor = self.executor.clone();
        Box::new(move |cancellation: TurnCancellation| {
            if session.closed.load(Ordering::SeqCst) {
                return failed("SubagentSessionClosed");
            }
            if cancellation.is_cancelled() {
                return failed("CreationCancelled");
            }
            let model = match args.model_profile.as_deref() {
                None => model,
                Some(profile) => match settings
                    .resolve_model(Some(profile))
                    .map(|model| model.with_accounts_root(accounts_root))
                    .and_then(ModelSnapshot::prepare)
                {
                    Ok(model) => model,
                    Err(_) => return failed("InvalidSubagentModel"),
                },
            };
            // ToolJobs run on the existing supervised worker threads. This bridge
            // waits only for creation acceptance, never for child model/tool work.
            executor.block_on(async move {
                let mut children = tokio::select! {
                    biased;
                    _ = cancellation.cancelled() => return failed("CreationCancelled"),
                    children = session.children.lock() => children,
                };
                if cancellation.is_cancelled() {
                    return failed("CreationCancelled");
                }
                if session.closed.load(Ordering::SeqCst) {
                    return failed("SubagentSessionClosed");
                }
                let identity = SessionIdentity::new(
                    crate::new_runtime_id("child"),
                    crate::new_runtime_id("session"),
                )
                .expect("generated identity");
                let input = TurnInput::new(crate::new_runtime_id("input"), args.message)
                    .expect("validated nonempty input");
                let result = children
                    .create(args.task_name, identity, input, |identity| {
                        session
                            .factory
                            .lock()
                            .unwrap()
                            .prepare_subagent(&session.catalog, identity, &model, origin)
                            .map(|prepared| prepared.agent)
                            .map_err(|error| error.to_string())
                    })
                    .await;
                // Once accepted, caller cancellation cannot roll back child facts.
                match result {
                    Ok(child) => ToolResult::success(
                        json!({"agent_id":child.thread_id,"task_name":child.name}).to_string(),
                    ),
                    Err(error) => {
                        use codebase_agent::subagents::SubagentCreationError::*;
                        failed(match error {
                            CapacityReached => "SubagentCapacityReached",
                            InvalidName => "InvalidArguments",
                            DuplicateIdentity | DuplicateName => "DuplicateSubagent",
                            _ => "SubagentCreationFailed",
                        })
                    }
                }
            })
        })
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
mod tests {
    use super::*;
    use codebase_agent::{
        Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelResponse, ProviderCallId,
        ToolCallIntent,
    };
    use std::time::Duration;

    struct Fixture(std::path::PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(crate::new_runtime_id("subagent-tools-test"));
            std::fs::create_dir_all(path.join("repo")).unwrap();
            Self(path)
        }
        fn setup(
            &self,
            address: std::net::SocketAddr,
            maximum: usize,
        ) -> (
            AppConfig,
            ModelSnapshot,
            RepositoryBinding,
            ConversationCatalog,
            Arc<SubagentSession>,
            codebase_agent::ToolExecutionRuntime,
        ) {
            let repository = RepositoryBinding::new(self.0.join("repo")).unwrap();
            let catalog =
                ConversationCatalog::at(self.0.join("state"), repository.clone()).unwrap();
            let mut document: serde_json::Value =
                serde_json::from_str(include_str!("../config.example.json")).unwrap();
            document["subagents"] = json!({"max_agents":maximum});
            document["models"]["services"]["strata"]["base_url"] =
                json!(format!("http://{address}/v1"));
            let settings = AppConfig::parse(&document.to_string()).unwrap();
            let snapshot =
                ModelSnapshot::prepare(settings.resolve_model(Some("strata")).unwrap()).unwrap();
            let shared_tools = settings.execution_runtime();
            let factory = SessionFactory::new(
                repository.clone(),
                settings.clone(),
                shared_tools.clone(),
                false,
            );
            let session = SubagentSession::new("parent".into(), factory, catalog.clone());
            (
                settings,
                snapshot,
                repository,
                catalog,
                session,
                shared_tools,
            )
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[tokio::test]
    async fn spawn_tool_returns_one_output_while_real_child_request_is_gated() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fixture = Fixture::new();
        let (settings, snapshot, repository, catalog, session, shared_tools) =
            fixture.setup(listener.local_addr().unwrap(), 2);
        let (accepted, received) = tokio::sync::oneshot::channel();
        let (release, gate) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            accepted.send(()).unwrap();
            let _ = gate.await;
            drop(stream);
        });
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings.clone(),
            fixture.0.join("accounts"),
        );
        assert_eq!(tools.concurrency("spawn_agent"), ToolConcurrency::Shared);
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("spawn-1"),
                "spawn_agent",
                r#"{"task_name":"reader","message":"inspect missing file"}"#,
            )),
            ModelResponse::final_text("parent can continue"),
        ]);
        let mut parent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("parent", "parent-session").unwrap(),
        )
        .with_tool_execution_runtime(shared_tools);
        let answer = tokio::time::timeout(
            Duration::from_secs(10),
            parent.run_turn("parent private context"),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(answer.content(), "parent can continue");
        tokio::time::timeout(Duration::from_secs(10), received)
            .await
            .unwrap()
            .unwrap();
        let (model, _, history) = parent.into_parts();
        assert_eq!(model.received_requests().len(), 2);
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect();
        assert_eq!(outputs.len(), 1);
        assert!(!outputs[0].is_error(), "{}", outputs[0].content());
        let output: serde_json::Value = serde_json::from_str(outputs[0].content()).unwrap();
        let child_id = output["agent_id"].as_str().unwrap();
        assert!(
            catalog.list().unwrap().is_empty(),
            "children must not appear as user sessions"
        );
        assert_eq!(session.children.lock().await.list().len(), 1);
        tokio::time::timeout(Duration::from_secs(10), session.shutdown())
            .await
            .unwrap();
        assert!(session.children.lock().await.list().is_empty());
        release.send(()).unwrap();
        server.await.unwrap();
        let path = catalog
            .workspace_dir()
            .join("subagents")
            .join(format!("{child_id}.jsonl"));
        let child = JsonlThreadStore::open(path).unwrap();
        let origin = child.subagent_origin().unwrap();
        assert_eq!(origin.parent_thread_id(), "parent");
        assert_eq!(origin.fork_history(), ForkHistory::All);
        assert!(
            origin
                .background()
                .iter()
                .any(|message| message.content() == "parent private context")
        );
        assert!(child.restored_history().entries().iter().any(|entry| matches!(entry, HistoryEntry::UserMessage(text) if text == "inspect missing file")));
    }

    #[tokio::test]
    async fn disabled_creation_and_invalid_profile_are_tool_failures_without_child_files() {
        let fixture = Fixture::new();
        let (settings, snapshot, repository, catalog, session, shared_tools) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 0);
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("a"),
                "spawn_agent",
                r#"{"task_name":"reader","message":"inspect"}"#,
            )),
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("b"),
                "spawn_agent",
                r#"{"task_name":"reader","message":"inspect","model_profile":"does-not-exist"}"#,
            )),
            ModelResponse::final_text("handled"),
        ]);
        let mut parent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("parent", "session").unwrap(),
        )
        .with_tool_execution_runtime(shared_tools);
        parent.run_turn("question").await.unwrap();
        let (_, _, history) = parent.into_parts();
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .collect();
        assert!(outputs[0].content().contains("SubagentCapacityReached"));
        assert!(outputs[1].content().contains("InvalidSubagentModel"));
        assert!(outputs.iter().all(|output| output.is_error()));
        assert!(session.children.lock().await.list().is_empty());
        assert!(!catalog.workspace_dir().join("subagents").exists());
    }

    #[tokio::test]
    async fn queued_tool_cannot_revive_a_closed_collaboration_session() {
        let fixture = Fixture::new();
        let (settings, snapshot, repository, catalog, session, shared_tools) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        // A parent/tool can retain the session Arc after application shutdown.
        session.shutdown().await;
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("late"),
                "spawn_agent",
                r#"{"task_name":"late","message":"inspect"}"#,
            )),
            ModelResponse::final_text("closed"),
        ]);
        let mut parent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 100_000).unwrap(),
            SessionIdentity::new("parent", "session").unwrap(),
        )
        .with_tool_execution_runtime(shared_tools);
        parent.run_turn("late request").await.unwrap();
        let (_, _, history) = parent.into_parts();
        assert!(history.entries().iter().any(|entry| matches!(entry, HistoryEntry::FunctionCallOutput(output) if output.is_error() && output.content().contains("SubagentSessionClosed"))));
        assert!(session.children.lock().await.list().is_empty());
        assert!(!catalog.workspace_dir().join("subagents").exists());
    }
}
