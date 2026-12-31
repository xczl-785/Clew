//! Application adapters; collaboration ownership lives outside a parent Turn.
use crate::app_config::AppConfig;
use crate::model_runtime::{ModelSnapshot, SessionFactory};
use clew::collaboration_input::{
    CollaborationInbox, CollaborationKind, CollaborationMessage, CollaborationSource,
};
use clew::project_instructions::{
    FrozenGlobalInstructions, InstructionLoadError, InstructionProvenance, InstructionSnapshot,
};
use clew::subagent_context::{ForkHistory, SubagentOrigin};
use clew::subagents::SubagentRuntime;
use clew::{
    ConversationCatalog, ModelCompactor, ProductionModel, RepositoryBinding, SessionIdentity,
    ToolCallContext, ToolConcurrency, ToolExecutionKind, ToolExecutor, ToolFuture, ToolJob,
    ToolRegistry, ToolResult, ToolSpec, TurnCancellation, TurnInput, TurnInputHandle,
};
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

mod dispatch;
mod model_selection;
mod recovery;
#[cfg(test)]
use dispatch::wait;
use dispatch::{failed, instruction_truncation_metadata};
#[cfg(test)]
use model_selection::{
    ListModelsArguments, REASONING_EFFORTS, SpawnArguments, list_models, reasoning_policy,
    resolve_subagent_model, resolve_subagent_profile,
};
pub(crate) mod view;
use clew::subagent_catalog::{SubagentCatalog, SubagentRecordState};
use recovery::{ChildTarget, ensure_restorable};

type Children = SubagentRuntime<ProductionModel, ChildTools, ModelCompactor<ProductionModel>>;

#[derive(Default)]
pub(crate) struct CollaborationOwner {
    session: Option<Arc<SubagentSession>>,
}
impl CollaborationOwner {
    pub fn view(&self, parent: &str) -> Option<view::CollaborationView> {
        self.session
            .as_ref()
            .filter(|session| session.parent() == parent)
            .map(|session| view::CollaborationView::new(session.clone()))
    }
    pub fn approval_broker(&self, parent: &str) -> Option<clew::approvals::ApprovalBroker> {
        self.session
            .as_ref()
            .filter(|session| session.parent() == parent)
            .and_then(|session| session.factory.lock().unwrap().parent_approval_broker())
    }
    /// Rebuilt parent sessions cannot leave children running with older, broader grants.
    pub async fn retain_permissions(
        &mut self,
        permissions: Option<&clew::permissions::EffectivePermissions>,
    ) {
        let changed = self.session.as_ref().is_some_and(|session| {
            session.factory.lock().unwrap().parent_permissions() != permissions
        });
        if changed {
            self.shutdown().await;
        }
    }
    /// Called after a successful transition, not when a candidate is merely attempted.
    pub async fn retain_parent(&mut self, parent: Option<&str>) {
        if self
            .session
            .as_ref()
            .is_some_and(|session| Some(session.parent()) != parent)
        {
            self.shutdown().await;
        }
    }
    pub fn attach(
        &mut self,
        parent: &str,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
    ) -> Arc<SubagentSession> {
        if let Some(session) = &self.session {
            assert_eq!(
                session.parent(),
                parent,
                "previous parent must be drained before attaching"
            );
            // Active child Tasks keep their frozen rules. The same group-scoped
            // global source is used by the rebuilt factory and existing children
            // when they prepare their next Task.
            *session.factory.lock().unwrap() = factory.clone();
            return session.clone();
        }
        let session = SubagentSession::new(parent.to_owned(), factory.clone(), catalog.clone());
        self.session = Some(session.clone());
        session
    }
    pub async fn shutdown(&mut self) {
        if let Some(session) = self.session.take() {
            session.shutdown().await;
        }
    }
}

/// One application-owned group per parent Thread, including across model rebuilds.
pub(crate) struct SubagentSession {
    parent: String,
    factory: Mutex<SessionFactory>,
    catalog: ConversationCatalog,
    children: tokio::sync::Mutex<Children>,
    inbox: CollaborationInbox,
    closed: AtomicBool,
    view_details: Mutex<std::collections::BTreeMap<String, view::ChildDetails>>,
}
impl SubagentSession {
    pub fn new(parent: String, factory: SessionFactory, catalog: ConversationCatalog) -> Arc<Self> {
        let children = factory.subagent_runtime_for::<ChildTools>(&parent);
        let inbox = children.parent_inbox();
        Arc::new(Self {
            parent,
            factory: Mutex::new(factory),
            catalog,
            children: tokio::sync::Mutex::new(children),
            inbox,
            closed: AtomicBool::new(false),
            view_details: Mutex::new(std::collections::BTreeMap::new()),
        })
    }
    pub fn parent(&self) -> &str {
        &self.parent
    }
    pub fn inbox(&self) -> CollaborationInbox {
        self.inbox.clone()
    }
    pub async fn shutdown(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.inbox.close();
        self.children.lock().await.shutdown().await;
    }
}

pub(crate) struct SubagentTools<T> {
    repository_tools: T,
    session: Arc<SubagentSession>,
    model: ModelSnapshot,
    settings: AppConfig,
    accounts_root: std::path::PathBuf,
    desktop_display: Option<clew::desktop_display::DesktopDisplay>,
    peer_threads: Option<crate::peer_threads::PeerThreadControl>,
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
            desktop_display: None,
            peer_threads: None,
        }
    }
    pub fn with_desktop_display(
        mut self,
        display: Option<clew::desktop_display::DesktopDisplay>,
    ) -> Self {
        self.desktop_display = display;
        self
    }

    pub fn with_peer_threads(
        mut self,
        peer_threads: Option<crate::peer_threads::PeerThreadControl>,
    ) -> Self {
        self.peer_threads = peer_threads;
        self
    }
}

/// Child tools never own the group: no Arc cycle and no recursive spawning.
pub(crate) struct ChildTools {
    repository_tools: ToolRegistry,
    identity: SessionIdentity,
    parent: String,
    parent_inbox: CollaborationInbox,
    inbox: CollaborationInbox,
}

impl Drop for ChildTools {
    fn drop(&mut self) {
        if let Some(session) = self.repository_tools.approval_session() {
            session.close();
        }
    }
}

#[cfg(test)]
#[path = "../tests/support/mod.rs"]
mod support;

#[cfg(test)]
mod lifecycle_tests;

#[cfg(test)]
mod project_guidance_tests;
#[cfg(test)]
mod recovery_tests;

#[cfg(all(test, windows))]
mod native_coding_tests;

#[cfg(all(test, target_os = "macos"))]
mod macos_coding_tests;

#[cfg(test)]
mod coding_tests;
#[cfg(test)]
mod worktree_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use clew::{
        Agent, AgentLimits, HistoryEntry, JsonlThreadStore, ModelResponse, ProviderCallId,
        ToolCallIntent,
    };
    use std::time::Duration;

    pub(super) struct Fixture(pub(super) std::path::PathBuf);
    impl Fixture {
        pub(super) fn new() -> Self {
            let path = std::env::temp_dir().join(crate::new_runtime_id("subagent-tools-test"));
            std::fs::create_dir_all(path.join("repo")).unwrap();
            Self(path)
        }
        pub(super) fn setup(
            &self,
            address: std::net::SocketAddr,
            maximum: usize,
        ) -> (
            AppConfig,
            ModelSnapshot,
            RepositoryBinding,
            ConversationCatalog,
            Arc<SubagentSession>,
            clew::ToolExecutionRuntime,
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

    #[test]
    fn project_rules_survive_parent_and_child_tool_wrappers() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("repo/AGENTS.md"), "CURRENT_PROJECT_RULE").unwrap();
        let (settings, snapshot, repository, _, session, _) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 1);
        let mut parent = SubagentTools::new(
            ToolRegistry::new(repository.clone())
                .with_project_instructions()
                .unwrap(),
            session,
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        let mut child = ChildTools {
            repository_tools: ToolRegistry::new(repository)
                .with_project_instructions()
                .unwrap(),
            identity: SessionIdentity::new("child", "child-session").unwrap(),
            parent: "parent".to_owned(),
            parent_inbox: CollaborationInbox::default(),
            inbox: CollaborationInbox::default(),
        };
        assert_eq!(
            parent.project_instructions().unwrap().documents[0].content,
            "CURRENT_PROJECT_RULE"
        );
        assert_eq!(
            child.project_instructions().unwrap().documents[0].content,
            "CURRENT_PROJECT_RULE"
        );
        assert!(
            !parent
                .permission_context()
                .unwrap()
                .contains("CURRENT_PROJECT_RULE")
        );
        assert!(
            !child
                .permission_context()
                .unwrap()
                .contains("CURRENT_PROJECT_RULE")
        );

        let path = std::fs::canonicalize(fixture.0.join("repo/AGENTS.md")).unwrap();
        std::fs::write(&path, "REVISED_PROJECT_RULE").unwrap();
        parent.refresh_project_instructions().unwrap();
        child.refresh_project_instructions().unwrap();
        assert_eq!(
            parent.project_instructions().unwrap().documents[0].content,
            "REVISED_PROJECT_RULE"
        );
        assert_eq!(
            child.project_instructions().unwrap().documents[0].content,
            "REVISED_PROJECT_RULE"
        );
        assert_eq!(parent.project_instruction_provenance()[0].target, path);
        assert_eq!(child.project_instruction_provenance()[0].target, path);
    }

    #[test]
    fn children_refresh_the_authorized_global_source_without_waiting_for_parent() {
        use clew::project_instructions::GlobalInstructionSource;
        let fixture = Fixture::new();
        let (settings, snapshot, repository, catalog, _, runtime) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        drop(catalog.create("parent").unwrap());
        let application = fixture.0.join("application");
        std::fs::create_dir(&application).unwrap();
        let path = application.join("AGENTS.md");
        std::fs::write(&path, "GLOBAL_V1").unwrap();
        let permissions = settings
            .permissions()
            .resolve(repository.root(), &[])
            .unwrap();
        let factory = SessionFactory::new(repository, settings, runtime, false)
            .with_global_instruction_source(GlobalInstructionSource::Directory(application))
            .with_parent_permissions(Some(permissions));
        let mut owner = CollaborationOwner::default();
        let original = owner.attach("parent", &factory, &catalog);
        let child_tools = |session: &SubagentSession, name: &str| {
            let origin =
                SubagentOrigin::from_history("parent", name, ForkHistory::None, &[]).unwrap();
            let prepared = session
                .factory
                .lock()
                .unwrap()
                .prepare_subagent(
                    &catalog,
                    SessionIdentity::new(name, "session").unwrap(),
                    &snapshot,
                    origin,
                )
                .unwrap();
            prepared.agent.into_parts().1
        };
        let mut before = child_tools(&original, "before");
        std::fs::write(path, "GLOBAL_V2").unwrap();
        // A running Task has its previous body. Only the next Task refreshes.
        assert_eq!(
            before.project_instructions().unwrap().documents[0].content,
            "GLOBAL_V1"
        );
        before.refresh_project_instructions().unwrap();
        assert_eq!(
            before.project_instructions().unwrap().documents[0].content,
            "GLOBAL_V2"
        );
        let retained = owner.attach("parent", &factory, &catalog);
        let after = child_tools(&retained, "after");
        assert!(Arc::ptr_eq(&original, &retained));
        assert_eq!(
            after.project_instructions().unwrap().documents[0].content,
            "GLOBAL_V2"
        );
        drop(before);
        let reopened = retained
            .factory
            .lock()
            .unwrap()
            .reopen_subagent(
                &catalog,
                "parent",
                SessionIdentity::new("before", "reopened").unwrap(),
                &snapshot,
            )
            .unwrap()
            .agent
            .into_parts()
            .1;
        assert_eq!(
            reopened.project_instructions().unwrap().documents[0].content,
            "GLOBAL_V2"
        );
    }

    fn incoming(id: &str) -> CollaborationMessage {
        CollaborationMessage {
            id: id.into(),
            source: CollaborationSource {
                thread_id: "child".into(),
                session_id: "child-session".into(),
                turn_id: Some(1),
            },
            kind: CollaborationKind::Message,
            content: "a finding".into(),
            trigger_ids: vec![],
        }
    }
    #[tokio::test(start_paused = true)]
    async fn wait_reports_existing_activity_and_timeout_without_consuming_mail() {
        let inbox = CollaborationInbox::default();
        inbox.send(incoming("before-subscribe")).unwrap();
        let result = wait(
            inbox.clone(),
            TurnInputHandle::default(),
            "{}",
            TurnCancellation::new(),
        )
        .await;
        assert!(result.content().contains("mailbox"));
        assert!(inbox.has_pending());
        let result = wait(
            CollaborationInbox::default(),
            TurnInputHandle::default(),
            r#"{"timeout_ms":1}"#,
            TurnCancellation::new(),
        )
        .await;
        let result: serde_json::Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(result["reason"], "timeout");
        assert_eq!(result["timeout_ms"], 10000);
        assert!(
            wait(
                inbox,
                TurnInputHandle::default(),
                r#"{"timeout_ms":3600001}"#,
                TurnCancellation::new()
            )
            .await
            .is_error()
        );
    }
    #[tokio::test]
    async fn wait_registration_cannot_miss_a_mailbox_message() {
        let inbox = CollaborationInbox::default();
        let waiting = wait(
            inbox.clone(),
            TurnInputHandle::default(),
            "{}",
            TurnCancellation::new(),
        );
        tokio::pin!(waiting);
        assert!(futures::poll!(&mut waiting).is_pending());
        inbox.send(incoming("during-wait")).unwrap();
        assert!(waiting.await.content().contains("mailbox"));
    }
    struct WaitObserved(Arc<tokio::sync::Notify>);
    impl clew::RunObserver for WaitObserved {
        fn observe(
            &mut self,
            event: &clew::RunObservation,
        ) -> Result<(), clew::ObservationDeliveryError> {
            if matches!(event,clew::RunObservation::ToolInvocation{tool_name,..} if tool_name=="wait_agent")
            {
                self.0.notify_one();
            }
            Ok(())
        }
    }
    #[tokio::test]
    async fn accepted_user_steer_ends_parent_wait_and_is_in_next_request() {
        let fixture = Fixture::new();
        let (settings, snapshot, repository, _, session, _) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 1);
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("wait"),
                "wait_agent",
                "{}",
            )),
            ModelResponse::final_text("updated answer"),
        ]);
        let waiting = Arc::new(tokio::sync::Notify::new());
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 100000).unwrap(),
            SessionIdentity::new("parent", "session").unwrap(),
        )
        .with_collaboration_inbox(session.inbox())
        .with_run_observer(WaitObserved(waiting.clone()));
        let input = agent.turn_input_handle();
        let worker = tokio::spawn(async move {
            agent
                .run_turn_with_steering(
                    TurnInput::new("initial", "investigate").unwrap(),
                    &TurnCancellation::new(),
                )
                .await
                .unwrap();
            agent.into_parts()
        });
        waiting.notified().await;
        input
            .steer(
                input.active_turn_id().unwrap(),
                TurnInput::new("steer", "narrow the scope").unwrap(),
            )
            .unwrap();
        let (model, _, history) = tokio::time::timeout(Duration::from_secs(5), worker)
            .await
            .unwrap()
            .unwrap();
        assert!(
            format!("{:?}", model.received_requests()[1].history()).contains("narrow the scope")
        );
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| {
                if let HistoryEntry::FunctionCallOutput(output) = entry {
                    Some(output)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(outputs.len(), 1);
        assert!(outputs[0].content().contains("input"));
        session.shutdown().await;
    }
    #[tokio::test]
    async fn child_tools_allow_parent_messages_but_not_recursion_or_sibling_targets() {
        let fixture = Fixture::new();
        let parent = CollaborationInbox::default();
        let identity = SessionIdentity::new("child", "session").unwrap();
        let tools = ChildTools {
            repository_tools: ToolRegistry::new(
                RepositoryBinding::new(fixture.0.join("repo")).unwrap(),
            ),
            identity: identity.clone(),
            parent: "parent-thread".into(),
            parent_inbox: parent.clone(),
            inbox: CollaborationInbox::default(),
        };
        let names: Vec<_> = tools
            .specifications()
            .iter()
            .map(|s| s.name().to_owned())
            .collect();
        assert!(!names.iter().any(|n| {
            [
                "spawn_agent",
                "followup_task",
                "list_agents",
                "interrupt_agent",
                "close_agent",
            ]
            .contains(&n.as_str())
        }));
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("denied"),
                "send_message",
                r#"{"target":"sibling","message":"work"}"#,
            )),
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("accepted"),
                "send_message",
                r#"{"target":"parent","message":"finding"}"#,
            )),
            ModelResponse::final_text("done"),
        ]);
        let mut agent =
            Agent::with_tool_executor(model, tools, AgentLimits::new(1, 100000).unwrap(), identity);
        agent.run_turn("inspect").await.unwrap();
        let (_, _, history) = agent.into_parts();
        let outputs: Vec<_> = history
            .entries()
            .iter()
            .filter_map(|entry| {
                if let HistoryEntry::FunctionCallOutput(output) = entry {
                    Some(output)
                } else {
                    None
                }
            })
            .collect();
        assert!(outputs[0].is_error());
        assert!(!outputs[1].is_error());
        assert!(parent.has_pending());
    }
    #[tokio::test]
    async fn owner_keeps_same_parent_and_drains_only_after_committed_switch() {
        let fixture = Fixture::new();
        let (settings, _, repository, catalog, unused, shared) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 1);
        unused.shutdown().await;
        let factory = SessionFactory::new(repository, settings, shared, false);
        let mut owner = CollaborationOwner::default();
        let first = owner.attach("parent", &factory, &catalog);
        first.inbox().send(incoming("pending-result")).unwrap();
        owner.retain_parent(Some("parent")).await;
        let second = owner.attach("parent", &factory, &catalog);
        assert!(Arc::ptr_eq(&first, &second));
        assert!(second.inbox().has_pending());
        owner.retain_parent(Some("next-parent")).await;
        assert!(first.closed.load(Ordering::SeqCst));
        assert!(first.inbox().send(incoming("late-result")).is_err());
        let next = owner.attach("next-parent", &factory, &catalog);
        assert!(!next.inbox().has_pending());
        owner.shutdown().await;
        assert!(next.closed.load(Ordering::SeqCst));
    }
    #[tokio::test]
    async fn model_runtime_transitions_preserve_or_close_the_group_by_committed_thread() {
        let fixture = Fixture::new();
        let (settings, snapshot, repository, catalog, unused, shared) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 1);
        unused.shutdown().await;
        let factory = SessionFactory::new(repository, settings, shared, false);
        let mut runtime = crate::model_runtime::ModelRuntime::new(Some(snapshot.model.clone()));
        runtime.start_question(&factory, &catalog).unwrap();
        drop(runtime.take_prepared());
        let mut owner = CollaborationOwner::default();
        let parent = owner.attach(runtime.thread_id.as_deref().unwrap(), &factory, &catalog);
        parent.inbox().send(incoming("preserved")).unwrap();
        assert!(
            runtime
                .choose(&factory, Err("invalid candidate".into()))
                .is_err()
        );
        drop(runtime.take_prepared());
        owner.retain_parent(runtime.thread_id.as_deref()).await;
        assert!(!parent.closed.load(Ordering::SeqCst));
        runtime
            .choose(&factory, Ok(snapshot.model.clone()))
            .unwrap();
        drop(runtime.take_prepared());
        owner.retain_parent(runtime.thread_id.as_deref()).await;
        assert!(Arc::ptr_eq(
            &parent,
            &owner.attach(runtime.thread_id.as_deref().unwrap(), &factory, &catalog)
        ));
        assert!(
            runtime
                .switch_thread(&factory, fixture.0.join("missing.jsonl"))
                .is_err()
        );
        drop(runtime.take_prepared());
        owner.retain_parent(runtime.thread_id.as_deref()).await;
        assert!(!parent.closed.load(Ordering::SeqCst));
        assert!(parent.inbox().has_pending());
        let other = catalog.create("other").unwrap();
        let other_path = other.path().to_path_buf();
        drop(other);
        assert!(
            !runtime
                .delete_conversation(&factory, &catalog, &other_path)
                .unwrap()
                .0
        );
        drop(runtime.take_prepared());
        owner.retain_parent(runtime.thread_id.as_deref()).await;
        assert!(!parent.closed.load(Ordering::SeqCst));
        let current = runtime.thread_path.clone().unwrap();
        assert!(
            runtime
                .delete_conversation(&factory, &catalog, &current)
                .unwrap()
                .0
        );
        owner.retain_parent(runtime.thread_id.as_deref()).await;
        assert!(parent.closed.load(Ordering::SeqCst));
        runtime.choose_new_conversation(Ok(snapshot.model)).unwrap();
        runtime.start_question(&factory, &catalog).unwrap();
        drop(runtime.take_prepared());
        let next = owner.attach(runtime.thread_id.as_deref().unwrap(), &factory, &catalog);
        runtime.new_conversation();
        owner.retain_parent(runtime.thread_id.as_deref()).await;
        assert!(next.closed.load(Ordering::SeqCst));
    }
    pub(super) async fn http_request(stream: &mut tokio::net::TcpStream) -> serde_json::Value {
        use tokio::io::AsyncReadExt;
        let mut data = Vec::new();
        let mut buffer = [0; 4096];
        loop {
            let n = stream.read(&mut buffer).await.unwrap();
            assert!(n > 0);
            data.extend_from_slice(&buffer[..n]);
            if let Some(end) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                let headers = String::from_utf8_lossy(&data[..end]);
                let size: usize = headers
                    .lines()
                    .find_map(|line| {
                        line.split_once(':')
                            .filter(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                            .map(|(_, value)| value.trim().parse().unwrap())
                    })
                    .unwrap();
                if data.len() >= end + 4 + size {
                    return serde_json::from_slice(&data[end + 4..end + 4 + size]).unwrap();
                }
            }
        }
    }
    pub(super) async fn http_answer(
        mut stream: tokio::net::TcpStream,
        delta: serde_json::Value,
        finish: &str,
    ) {
        use tokio::io::AsyncWriteExt;
        let body = format!(
            "data: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
            json!({"choices":[{"index":0,"delta":delta,"finish_reason":null}]}),
            json!({"choices":[{"index":0,"delta":{},"finish_reason":finish}]})
        );
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(response.as_bytes()).await.unwrap();
    }
    #[tokio::test]
    async fn production_child_reads_with_capacity_one_and_parent_integrates_result_after_wait() {
        let fixture = Fixture::new();
        std::fs::write(fixture.0.join("repo/evidence.txt"), "durable evidence").unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (settings, snapshot, repository, catalog, unused, _) =
            fixture.setup(listener.local_addr().unwrap(), 1);
        unused.shutdown().await;
        // Both parent and children share precisely one real worker slot.
        let shared = clew::ToolExecutionRuntime::new(1);
        let factory =
            SessionFactory::new(repository.clone(), settings.clone(), shared.clone(), false);
        let session = SubagentSession::new("parent".into(), factory, catalog.clone());
        let waiting = Arc::new(tokio::sync::Notify::new());
        let release = waiting.clone();
        let server = tokio::spawn(async move {
            let (mut first, _) = listener.accept().await.unwrap();
            let first_request = http_request(&mut first).await;
            let tools = first_request["tools"].to_string();
            assert!(tools.contains("send_message"));
            assert!(!tools.contains("spawn_agent"));
            http_answer(first,json!({"tool_calls":[{"index":0,"id":"read","type":"function","function":{"name":"read_file","arguments":r#"{"path":"evidence.txt","start_line":1,"end_line":1}"#}}]}),"tool_calls").await;
            let (mut second, _) = listener.accept().await.unwrap();
            let request = http_request(&mut second).await;
            assert!(request["messages"].to_string().contains("durable evidence"));
            release.notified().await;
            http_answer(
                second,
                json!({"content":"child verified durable evidence"}),
                "stop",
            )
            .await;
        });
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("spawn"),
                "spawn_agent",
                r#"{"task_name":"reader","message":"inspect evidence","fork_turns":"none"}"#,
            )),
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("wait"),
                "wait_agent",
                "{}",
            )),
            ModelResponse::final_text("integrated answer"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1000000).unwrap(),
            SessionIdentity::new("parent", "session").unwrap(),
        )
        .with_tool_execution_runtime(shared.clone())
        .with_collaboration_inbox(session.inbox())
        .with_run_observer(WaitObserved(waiting));
        tokio::time::timeout(
            Duration::from_secs(10),
            agent.run_turn_with_steering(
                TurnInput::new("initial", "delegate and integrate").unwrap(),
                &TurnCancellation::new(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        server.await.unwrap();
        let (model, _, history) = agent.into_parts();
        assert!(
            format!("{:?}", model.received_requests()[2].history())
                .contains("child verified durable evidence")
        );
        assert_eq!(
            history
                .entries()
                .iter()
                .filter(|e| matches!(e, HistoryEntry::FunctionCallOutput(_)))
                .count(),
            2
        );
        assert_eq!(session.children.lock().await.list().len(), 1);
        assert!(catalog.list().unwrap().is_empty());
        session.shutdown().await;
    }
    #[tokio::test]
    async fn explicit_anthropic_child_selection_samples_and_persists_the_actual_protocol() {
        use tokio::io::AsyncWriteExt;
        let fixture = Fixture::new();
        let repository = RepositoryBinding::new(fixture.0.join("repo")).unwrap();
        let catalog = ConversationCatalog::at(fixture.0.join("state"), repository.clone()).unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let mut config: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        config["models"]["services"]["fixture-anthropic"] = json!({
            "base_url":format!("http://{address}/relay/v1"), "auth":{"type":"none"}
        });
        let mut child = config["models"]["profiles"]["strata"].clone();
        child["model"] = json!("fixture-claude");
        child["service"] = json!("fixture-anthropic");
        child["protocol"] = json!("anthropic_messages");
        child["reasoning"] = json!({"mode":"service_default"});
        config["models"]["profiles"]["fixture-child"] = child;
        let settings = AppConfig::parse(&config.to_string()).unwrap();
        let parent =
            ModelSnapshot::prepare(settings.resolve_model(Some("strata")).unwrap()).unwrap();
        let shared = settings.execution_runtime();
        let factory =
            SessionFactory::new(repository.clone(), settings.clone(), shared.clone(), false);
        let session = SubagentSession::new("parent".into(), factory, catalog.clone());
        let waiting = Arc::new(tokio::sync::Notify::new());
        let release = waiting.clone();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let request = http_request(&mut stream).await;
            assert_eq!(request["model"], "fixture-claude");
            assert!(
                request["messages"]
                    .to_string()
                    .contains("inspect Anthropic fixture")
            );
            assert!(
                request["tools"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|tool| tool["name"] == "send_message")
            );
            assert!(request.get("additional_tools").is_none());
            release.notified().await;
            let body = [
                json!({"type":"message_start","message":{"id":"child-fixture","type":"message","role":"assistant","content":[],"stop_reason":null,"usage":{"input_tokens":2,"output_tokens":0}}}),
                json!({"type":"content_block_start","index":0,"content_block":{"type":"text","text":"native child result"}}),
                json!({"type":"content_block_stop","index":0}),
                json!({"type":"message_delta","delta":{"stop_reason":"end_turn"},"usage":{"output_tokens":3}}),
                json!({"type":"message_stop"}),
            ].into_iter().map(|value| format!("data: {value}\n\n")).collect::<String>();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(response.as_bytes()).await.unwrap();
        });
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            parent,
            settings,
            fixture.0.join("accounts"),
        );
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("fixture-spawn"),
                "spawn_agent",
                r#"{"task_name":"native-reader","message":"inspect Anthropic fixture","model_profile":"fixture-child","fork_turns":"none"}"#,
            )),
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("wait"),
                "wait_agent",
                "{}",
            )),
            ModelResponse::final_text("integrated"),
        ]);
        let mut agent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new("parent", "session").unwrap(),
        )
        .with_tool_execution_runtime(shared)
        .with_collaboration_inbox(session.inbox())
        .with_run_observer(WaitObserved(waiting));
        tokio::time::timeout(
            Duration::from_secs(10),
            agent.run_turn_with_steering(
                TurnInput::new("initial", "delegate and integrate").unwrap(),
                &TurnCancellation::new(),
            ),
        )
        .await
        .unwrap()
        .unwrap();
        tokio::time::timeout(Duration::from_secs(5), server)
            .await
            .unwrap()
            .unwrap();
        let (model, _, _) = agent.into_parts();
        assert!(
            format!("{:?}", model.received_requests()[2].history()).contains("native child result")
        );
        let entries = clew::subagent_catalog::SubagentCatalog::new(&catalog)
            .list("parent")
            .unwrap();
        assert_eq!(entries.len(), 1);
        let identity = entries[0].model.as_ref().unwrap();
        assert_eq!(identity.profile_name, "fixture-child");
        assert_eq!(identity.protocol, clew::ModelProtocol::AnthropicMessages);
        session.shutdown().await;
    }

    fn model_selection_document() -> serde_json::Value {
        let mut document: serde_json::Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let profile = document["models"]["profiles"]["strata-responses"].clone();
        document["models"]["profiles"] = json!({"first":profile.clone(),"second":profile});
        document["models"]["profiles"]["first"]["model"] = json!("vendor/Alpha-Model");
        document["models"]["profiles"]["first"]["display_name"] = json!("Friendly Model");
        document["models"]["profiles"]["second"]["service"] = json!("deepseek");
        document["models"]["profiles"]["second"]["model"] = json!("Beta-Model");
        document["models"]["profiles"]["second"]["display_name"] = json!("Other Name");
        document["models"]["services"]["strata"]["display_name"] = json!("Local Service");
        document["models"]["default_profile"] = json!("first");
        document
    }

    fn model_error(error: ToolResult) -> serde_json::Value {
        assert!(error.is_error());
        serde_json::from_str::<serde_json::Value>(error.content()).unwrap()["error"].clone()
    }

    #[test]
    fn model_selection_accepts_normalized_names_slashes_and_qualified_services() {
        let settings = AppConfig::parse(&model_selection_document().to_string()).unwrap();
        for selection in [
            "first",
            "FRIENDLY-model",
            "vendor/alpha model",
            "strata/vendor/Alpha-Model",
            "LOCAL-service/Friendly-Model",
        ] {
            assert_eq!(
                resolve_subagent_profile(&settings, selection).unwrap(),
                "first"
            );
        }
        assert_eq!(
            resolve_subagent_profile(&settings, "beta model").unwrap(),
            "second"
        );
        // Stable IDs are not case-folded or normalized.
        assert_eq!(
            model_error(resolve_subagent_profile(&settings, "FIRST").unwrap_err())["code"],
            "InvalidSubagentModel"
        );
    }

    #[test]
    fn model_selection_prioritizes_exact_ids_and_deduplicates_alias_matches() {
        let mut document = model_selection_document();
        document["models"]["profiles"]["second"]["display_name"] = json!("first");
        document["models"]["profiles"]["first"]["display_name"] = json!("vendor/Alpha-Model");
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        assert_eq!(
            resolve_subagent_profile(&settings, "first").unwrap(),
            "first"
        );
        assert_eq!(
            resolve_subagent_profile(&settings, "VENDOR/ALPHA MODEL").unwrap(),
            "first"
        );
        // A complete model name can simultaneously match a service-qualified alias.
        document["models"]["profiles"]["first"]["model"] = json!("strata/strata");
        document["models"]["profiles"]["first"]["display_name"] = json!("strata");
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        assert_eq!(
            resolve_subagent_profile(&settings, "strata/strata").unwrap(),
            "first"
        );
    }

    #[test]
    fn model_selection_rejects_cross_service_and_cross_syntax_ambiguity() {
        let mut document = model_selection_document();
        document["models"]["profiles"]["second"]["display_name"] = json!("Friendly-Model");
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        let error = model_error(resolve_subagent_profile(&settings, "friendly model").unwrap_err());
        assert_eq!(error["code"], "AmbiguousSubagentModel");
        assert_eq!(error["candidates"].as_array().unwrap().len(), 2);
        assert_eq!(error["candidates"][0]["profile_id"], "first");
        assert_eq!(error["candidates"][1]["service_id"], "deepseek");
        assert_eq!(error["truncated"], false);
        assert_eq!(
            resolve_subagent_profile(&settings, "local service/friendly model").unwrap(),
            "first"
        );
        document["models"]["profiles"]["second"]["model"] = json!("strata/Friendly Model");
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        assert_eq!(
            model_error(resolve_subagent_profile(&settings, "strata/Friendly Model").unwrap_err())
                ["code"],
            "AmbiguousSubagentModel"
        );
    }

    #[test]
    fn model_errors_bound_candidates_and_offer_non_binding_hints() {
        let mut document = model_selection_document();
        let profile = document["models"]["profiles"]["first"].clone();
        for index in 0..25 {
            document["models"]["profiles"][format!("copy-{index:02}")] = profile.clone();
        }
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        for (selection, expected_code, limit) in [
            ("friendly model", "AmbiguousSubagentModel", 20),
            ("friendly", "InvalidSubagentModel", 10),
        ] {
            let error = model_error(resolve_subagent_profile(&settings, selection).unwrap_err());
            assert_eq!(error["code"], expected_code);
            assert_eq!(error["candidates"].as_array().unwrap().len(), limit);
            assert_eq!(error["truncated"], true);
        }
        let error = model_error(resolve_subagent_profile(&settings, "missing-name").unwrap_err());
        assert_eq!(error["candidates"], json!([]));
        assert_eq!(error["truncated"], false);
    }

    #[test]
    fn explicit_reasoning_overrides_profile_and_parent_and_validates_the_service() {
        let document = model_selection_document();
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        let parent = settings.resolve_model(Some("first")).unwrap();
        for effort in REASONING_EFFORTS {
            for selection in [None, Some("Friendly Model")] {
                let args: SpawnArguments = serde_json::from_value(json!({"task_name":"test","message":"inspect","model_profile":selection,"reasoning_effort":effort})).unwrap();
                let resolved =
                    resolve_subagent_model(&settings, &settings, &parent, &args).unwrap();
                assert_eq!(resolved.reasoning, reasoning_policy(effort).unwrap());
                assert_eq!(resolved.configured_reasoning, clew::ReasoningPolicy::Off);
            }
        }
        // Undeclared custom Chat cannot enable reasoning; no details escape.
        let mut chat = document.clone();
        chat["models"]["profiles"]["first"]["protocol"] = json!("chat_completions");
        let chat = AppConfig::parse(&chat.to_string()).unwrap();
        for effort in ["enabled", "max", "not-an-effort"] {
            let args: SpawnArguments = serde_json::from_value(
                json!({"task_name":"test","message":"inspect","reasoning_effort":effort}),
            )
            .unwrap();
            assert_eq!(
                model_error(
                    resolve_subagent_model(&chat, &settings, &parent, &args)
                        .err()
                        .unwrap()
                ),
                json!({"code":"InvalidSubagentReasoning"})
            );
        }
        // A declared Chat dialect still rejects unsupported intensity values.
        let mut declared = document.clone();
        declared["models"]["profiles"]["first"]["protocol"] = json!("chat_completions");
        declared["models"]["services"]["strata"]["reasoning"] =
            json!({"dialect":"deepseek","supported_levels":["high"]});
        let declared = AppConfig::parse(&declared.to_string()).unwrap();
        let args: SpawnArguments = serde_json::from_value(
            json!({"task_name":"test","message":"inspect","reasoning_effort":"medium"}),
        )
        .unwrap();
        assert_eq!(
            model_error(
                resolve_subagent_model(&declared, &settings, &parent, &args)
                    .err()
                    .unwrap()
            )["code"],
            "InvalidSubagentReasoning"
        );
    }

    #[test]
    fn omitted_reasoning_preserves_inheritance_and_file_policy_refresh() {
        let document = model_selection_document();
        let old = AppConfig::parse(&document.to_string()).unwrap();
        let mut parent = old.resolve_model(Some("first")).unwrap();
        parent.reasoning = clew::ReasoningPolicy::Enabled {
            effort: Some("high".into()),
        };
        let mut args: SpawnArguments =
            serde_json::from_value(json!({"task_name":"test","message":"inspect"})).unwrap();
        assert_eq!(
            resolve_subagent_model(&old, &old, &parent, &args)
                .unwrap()
                .reasoning,
            parent.reasoning
        );
        let mut document = document;
        document["models"]["profiles"]["first"]["reasoning"] = json!({"mode":"service_default"});
        let current = AppConfig::parse(&document.to_string()).unwrap();
        assert_eq!(
            resolve_subagent_model(&current, &old, &parent, &args)
                .unwrap()
                .reasoning,
            clew::ReasoningPolicy::ServiceDefault
        );
        args.model_profile = Some("first".into());
        assert_eq!(
            resolve_subagent_model(&old, &old, &parent, &args)
                .unwrap()
                .reasoning,
            clew::ReasoningPolicy::Off
        );
    }

    #[test]
    fn list_models_filters_all_public_fields_and_never_projects_connection_details() {
        let mut document = model_selection_document();
        document["models"]["services"]["strata"]["base_url"] =
            json!("https://secret-host.invalid/private");
        document["models"]["services"]["strata"]["auth"] =
            json!({"type":"bearer_env","variable":"SECRET_KEY_ENV"});
        document["models"]["services"]["strata"]["visible"] = json!(false);
        document["models"]["profiles"]["first"]["visible"] = json!(false);
        document["models"]["profiles"]["first"]["reasoning"] =
            json!({"mode":"enabled","effort":"max"});
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        for query in ["FIRST", "strata", "LOCAL SERVICE", "ALPHA", "FRIENDLY"] {
            let result = list_models(
                &settings,
                ListModelsArguments {
                    query: Some(query.into()),
                    limit: None,
                },
            );
            assert!(!result.is_error());
            let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
            assert_eq!(value["total_matches"], 1);
            assert_eq!(value["models"][0]["profile_id"], "first");
            assert_eq!(
                value["models"][0]["default_reasoning"],
                json!({"mode":"enabled","effort":"max"})
            );
            assert_eq!(value["models"][0].as_object().unwrap().len(), 6);
            for secret in [
                "secret-host",
                "private",
                "SECRET_KEY_ENV",
                "base_url",
                "auth",
                "extra_body",
            ] {
                assert!(!result.content().contains(secret));
            }
        }
        let result = list_models(
            &settings,
            ListModelsArguments {
                query: None,
                limit: Some(1),
            },
        );
        let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(value["total_matches"], 2);
        assert_eq!(value["truncated"], true);
        let result = list_models(
            &settings,
            ListModelsArguments {
                query: Some("unknown".into()),
                limit: None,
            },
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(result.content()).unwrap(),
            json!({"models":[],"total_matches":0,"truncated":false})
        );
        let result = list_models(
            &settings,
            ListModelsArguments {
                query: Some("second".into()),
                limit: None,
            },
        );
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(result.content()).unwrap()["models"][0]["service_name"],
            "deepseek"
        );
    }

    #[test]
    fn model_lists_have_entry_and_byte_limits_and_strict_arguments() {
        let mut document = model_selection_document();
        let profile = document["models"]["profiles"]["first"].clone();
        for index in 0..110 {
            document["models"]["profiles"][format!("copy-{index:03}")] = profile.clone();
        }
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        for (limit, count) in [(None, 30), (Some(1000), 100), (Some(0), 0)] {
            let result = list_models(&settings, ListModelsArguments { query: None, limit });
            let value: serde_json::Value = serde_json::from_str(result.content()).unwrap();
            assert_eq!(value["models"].as_array().unwrap().len(), count);
            assert_eq!(value["total_matches"], 112);
            assert_eq!(value["truncated"], true);
        }
        document["models"]["profiles"]["copy-000"]["display_name"] = json!("x".repeat(40 * 1024));
        let settings = AppConfig::parse(&document.to_string()).unwrap();
        let result = list_models(
            &settings,
            ListModelsArguments {
                query: None,
                limit: None,
            },
        );
        assert!(result.content().len() < 33 * 1024);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(result.content()).unwrap()["truncated"],
            true
        );
        for args in [
            r#"{"limit":-1}"#,
            r#"{"limit":1.5}"#,
            r#"{"query":false}"#,
            r#"{"url":"private"}"#,
        ] {
            assert!(serde_json::from_str::<ListModelsArguments>(args).is_err());
        }
    }

    #[tokio::test]
    async fn list_models_runs_through_the_parent_tool_dispatch() {
        let fixture = Fixture::new();
        let (settings, snapshot, repository, _, session, _) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("models"),
                "list_models",
                r#"{"query":"STRATA","limit":1}"#,
            )),
            ModelResponse::final_text("listed"),
        ]);
        let mut parent = Agent::with_tool_executor(
            model,
            tools,
            AgentLimits::new(1, 1_000_000).unwrap(),
            SessionIdentity::new("parent", "session").unwrap(),
        );
        parent.run_turn("list configured models").await.unwrap();
        let (_, _, history) = parent.into_parts();
        let output = history
            .entries()
            .iter()
            .find_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some(output),
                _ => None,
            })
            .unwrap();
        assert!(!output.is_error(), "{}", output.content());
        let value: serde_json::Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["models"][0]["profile_id"], "strata");
        assert_eq!(value["total_matches"], 2);
        assert_eq!(value["truncated"], true);
        session.shutdown().await;
    }

    #[tokio::test]
    async fn parent_exposes_collaboration_tools_and_model_discovery() {
        let fixture = Fixture::new();
        let (settings, snapshot, repository, _, session, _) =
            fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let tools = SubagentTools::new(
            ToolRegistry::new(repository),
            session.clone(),
            snapshot,
            settings,
            fixture.0.join("accounts"),
        );
        let names: Vec<_> = tools
            .specifications()
            .into_iter()
            .map(|s| s.name().to_owned())
            .collect();
        for name in [
            "spawn_agent",
            "list_models",
            "send_message",
            "followup_task",
            "list_agents",
            "wait_agent",
            "interrupt_agent",
            "close_agent",
        ] {
            assert!(names.iter().any(|n| n == name), "missing {name}");
        }
        session.shutdown().await;
    }

    #[tokio::test]
    async fn omitted_fork_turns_send_no_ancestor_background() {
        assert_spawn_background(None, ForkHistory::None).await;
    }

    #[tokio::test]
    async fn explicit_none_sends_no_ancestor_background() {
        assert_spawn_background(Some("none"), ForkHistory::None).await;
    }

    #[tokio::test]
    async fn explicit_all_sends_filtered_ancestor_background() {
        assert_spawn_background(Some("all"), ForkHistory::All).await;
    }

    async fn assert_spawn_background(fork_turns: Option<&str>, expected: ForkHistory) {
        const PARENT: &str = "parent private context";
        const ASSIGNMENT: &str = "inspect missing file";
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let fixture = Fixture::new();
        let (settings, snapshot, repository, catalog, session, shared_tools) =
            fixture.setup(listener.local_addr().unwrap(), 2);
        let (accepted, received) = tokio::sync::oneshot::channel();
        let (release, gate) = tokio::sync::oneshot::channel();
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            accepted.send(http_request(&mut stream).await).unwrap();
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
        let mut spawn = json!({"task_name":"reader","message":ASSIGNMENT});
        if let Some(fork_turns) = fork_turns {
            spawn["fork_turns"] = json!(fork_turns);
        }
        let model = support::ScriptedModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("spawn-1"),
                "spawn_agent",
                spawn.to_string(),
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
        let answer = tokio::time::timeout(Duration::from_secs(10), parent.run_turn(PARENT))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(answer.content(), "parent can continue");
        let child_request = tokio::time::timeout(Duration::from_secs(10), received)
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
        let include_background = expected == ForkHistory::All;
        let request_messages = child_request["messages"].as_array().unwrap();
        let wire_assignment = request_messages
            .iter()
            .find_map(|message| {
                if message["role"] != "user" {
                    return None;
                }
                let (label, data) = message["content"].as_str()?.split_once('\n')?;
                if !label.contains("not a human user instruction") {
                    return None;
                }
                serde_json::from_str::<CollaborationMessage>(data)
                    .ok()
                    .filter(|message| message.kind == CollaborationKind::InitialTask)
            })
            .expect("authenticated initial assignment on the native Chat wire");
        assert_eq!(wire_assignment.content, ASSIGNMENT);
        assert_eq!(wire_assignment.source.thread_id, "parent");
        assert_eq!(
            child_request.to_string().contains(PARENT),
            include_background,
            "unexpected ancestor background for fork_turns={fork_turns:?}"
        );
        if include_background {
            assert!(request_messages.iter().any(|message| {
                message["role"] == "user"
                    && message["content"].as_str().is_some_and(|content| {
                        content.contains(PARENT)
                            && content.contains("Inherited ancestor background")
                    })
            }));
        }
        assert_eq!(origin.fork_history(), expected);
        let stored_background: Vec<_> = origin
            .background()
            .iter()
            .map(|item| item.content())
            .collect();
        assert_eq!(
            stored_background,
            if include_background {
                &[PARENT][..]
            } else {
                &[]
            }
        );
        assert!(
            child.restored_history().entries().iter().any(
                |entry| matches!(entry, HistoryEntry::Collaboration(message) if message.kind == CollaborationKind::InitialTask && message.content == ASSIGNMENT)
            )
        );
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
