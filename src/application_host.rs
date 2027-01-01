//! In-process application composition. No terminal or presentation dependency.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clew::i18n::{LocaleSnapshot, messages};
use clew::local_data_root::LocalDataRoot;
use clew::project_instructions::GlobalInstructionSource;
use clew::{ConversationCatalog, RepositoryBinding, ToolExecutionRuntime};

use crate::{app_config, model_management, model_runtime, subagent_tools};

pub(crate) struct StartupSession<'a> {
    startup_settings: app_config::AppConfig,
    pub repository_root: String,
    pub application_root: &'a LocalDataRoot,
    pub catalog: ConversationCatalog,
    pub tool_runtime: ToolExecutionRuntime,
    pub factory: model_runtime::SessionFactory,
    pub management: Arc<Mutex<model_management::ModelManagement>>,
    pub runtime: model_runtime::ModelRuntime,
    pub desktop_display: Option<clew::desktop_display::DesktopDisplay>,
    pub peer_threads: Option<crate::peer_threads::PeerThreadControl>,
    pending_model_memory: bool,
}

impl<'a> StartupSession<'a> {
    pub fn open(
        repository: RepositoryBinding,
        resume_path: Option<PathBuf>,
        resume_id: Option<&str>,
        explicit_profile: bool,
        debug_compact: bool,
        management: model_management::ModelManagement,
        selected_model: Option<app_config::ResolvedModel>,
        data_root: Option<&'a LocalDataRoot>,
        locale: &LocaleSnapshot,
    ) -> Result<Self, crate::ApplicationFailure> {
        let startup_settings = management
            .config()
            .unwrap_or_else(|_| app_config::AppConfig::parse("{}").expect("default tool settings"));
        let repository_root = repository.root().display().to_string();
        let application_root =
            data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
        let catalog = ConversationCatalog::with_data_root(application_root, repository.clone())
            .map_err(|error| {
                if error == clew::ConversationCatalogError::StateInsideRepository {
                    locale.format(&messages::cli_workspace_contains_data())
                } else {
                    locale.format(&messages::cli_catalog_failed(format!("{error:?}")))
                }
            })?;
        let tool_runtime = startup_settings.execution_runtime();
        let skill_environment = skill_environment(data_root, &management.view().path)?;
        let factory = model_runtime::SessionFactory::new(
            repository,
            startup_settings.clone(),
            tool_runtime.clone(),
            debug_compact,
        )
        .with_global_instruction_source(GlobalInstructionSource::Directory(
            application_root.path().to_owned(),
        ))
        .with_skill_environment(skill_environment);
        let management = std::sync::Arc::new(std::sync::Mutex::new(management));
        let mut runtime = model_runtime::ModelRuntime::new(selected_model);
        if let Some(path) = resume_path {
            let result = if explicit_profile {
                runtime.switch_thread_with_explicit_profile(&factory, path)
            } else {
                runtime.switch_thread_with_failure(&factory, path)
            };
            result.map_err(|error| match error {
                model_runtime::ThreadSwitchFailure::ThreadAlreadyActive(message) => {
                    crate::ApplicationFailure::ResumeWriterActive(locale.text(&message))
                }
                model_runtime::ThreadSwitchFailure::Other(message) => locale.text(&message).into(),
            })?;
            if runtime.thread_id.as_deref() != resume_id {
                return Err(locale
                    .format(&messages::cli_thread_recovery("thread identity changed"))
                    .into());
            }
        }
        Ok(Self {
            startup_settings,
            repository_root,
            application_root,
            catalog,
            tool_runtime,
            factory,
            management,
            runtime,
            desktop_display: None,
            peer_threads: None,
            pending_model_memory: resume_id.is_some() && explicit_profile,
        })
    }
    /// Daily working selection, shared by TUI and desktop. Only a prepared
    /// selection is remembered; it never updates the configured startup default.
    pub(crate) fn apply_model_choice(
        &mut self,
        choice: &model_management::ModelChoice,
    ) -> Result<(), model_runtime::ModelSelectionError> {
        let candidate = self.management.lock().unwrap().resolve_choice(choice);
        self.choose_model_candidate(candidate, choice.new_thread)
    }

    pub(crate) fn choose_model_candidate(
        &mut self,
        candidate: Result<app_config::ResolvedModel, clew::i18n::Text>,
        new_thread: bool,
    ) -> Result<(), model_runtime::ModelSelectionError> {
        if new_thread {
            self.runtime.choose_new_conversation(candidate)?;
        } else {
            self.runtime.choose(&self.factory, candidate)?;
        }
        if self.runtime.thread_path.is_some() {
            self.pending_model_memory = true;
        } else {
            self.remember_working_model();
        }
        Ok(())
    }

    fn remember_working_model(&self) {
        if let Some(snapshot) = self.runtime.snapshot() {
            self.management.lock().unwrap().remember_selection(snapshot);
        }
    }

    pub async fn attach(
        &mut self,
        mut prepared: model_runtime::PreparedSession,
        collaboration: &mut subagent_tools::CollaborationOwner,
        locale: &LocaleSnapshot,
    ) -> Result<PresentedSession, String> {
        let remember = std::mem::take(&mut self.pending_model_memory);
        collaboration
            .retain_permissions(prepared.permissions.as_ref())
            .await;
        if let Some(broker) = collaboration.approval_broker(&prepared.thread_id) {
            prepared = self
                .factory
                .reuse_approval_broker(
                    prepared,
                    broker,
                    &self.runtime.snapshot().expect("prepared model").config,
                )
                .map_err(|error| locale.text(&error.message()))?;
        }
        let turn_model = prepared.turn_model.clone();
        // Reuse the root factory's authorized application source and exact
        // repository permission baseline. Spawn inherits the active parent's
        // frozen first-Task guidance; later Tasks reread the trusted source
        // without needing to wait for a new parent Task.
        let child_factory = self
            .factory
            .clone()
            .with_parent_permissions(prepared.permissions.clone())
            .with_parent_instruction_discovery(prepared.instruction_discovery.clone())
            .with_parent_approval_broker(prepared.agent.approval_broker())
            .with_cache_root_thread_id(prepared.thread_id.clone());
        let session = collaboration.attach(&prepared.thread_id, &child_factory, &self.catalog);
        let inbox = session.inbox();
        let (settings, accounts_root) = {
            let management = self.management.lock().unwrap();
            (
                management
                    .config()
                    .unwrap_or_else(|_| self.startup_settings.clone()),
                management.accounts_root(),
            )
        };
        let snapshot = self
            .runtime
            .snapshot()
            .expect("prepared session has a frozen model")
            .clone();
        let title_config = snapshot.config.clone();
        if remember {
            prepared
                .agent
                .persist_working_model_selection(snapshot.saved_identity())
                .map_err(|error| format!("thread working model could not be saved: {error:?}"))?;
        }
        let agent = prepared
            .agent
            .map_tool_executor(|tools| {
                subagent_tools::SubagentTools::new(
                    tools,
                    session,
                    snapshot,
                    settings,
                    accounts_root,
                )
                .with_desktop_display(self.desktop_display.clone())
                .with_peer_threads(self.peer_threads.clone())
            })
            .with_collaboration_inbox(inbox);
        if remember {
            self.remember_working_model();
        }
        Ok(PresentedSession {
            agent,
            turn_model,
            title_config,
            thread_id: prepared.thread_id,
            session_id: prepared.session_id,
            recovery_events: prepared.recovery_events,
            instruction_notice: prepared.instruction_notice,
        })
    }
}

pub(crate) struct PresentedSession {
    pub agent: clew::Agent<
        clew::ProductionModel,
        subagent_tools::SubagentTools<clew::ToolRegistry>,
        clew::ModelCompactor<clew::ProductionModel>,
    >,
    pub turn_model: crate::turn_model::TurnModelState,
    pub title_config: clew::ProductionModelConfig,
    pub thread_id: String,
    pub session_id: String,
    pub recovery_events: Vec<clew::ThreadRecoveryEvent>,
    pub instruction_notice: Option<clew::i18n::Text>,
}

pub(crate) async fn shutdown(
    tool_runtime: &ToolExecutionRuntime,
    collaboration: &mut subagent_tools::CollaborationOwner,
) {
    tool_runtime.request_shutdown();
    collaboration.shutdown().await;
    if !tool_runtime.shutdown_and_wait(Duration::from_secs(5)).await {
        tracing::warn!(
            event = "tool_shutdown_unconfirmed",
            count = tool_runtime.snapshot().running
        );
    }
}

fn skill_environment(
    data_root: Option<&LocalDataRoot>,
    config_path: &Path,
) -> Result<model_runtime::SkillEnvironment, String> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE");
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME");
    Ok(model_runtime::SkillEnvironment {
        application: data_root
            .cloned()
            .ok_or_else(|| "application data directory unavailable".to_owned())?,
        home: home
            .map(PathBuf::from)
            .ok_or_else(|| "user home directory unavailable".to_owned())?,
        discovery_directory: std::env::current_dir().map_err(|error| error.to_string())?,
        config_path: config_path.to_owned(),
    })
}

pub(crate) mod content_channel;

use clew::{
    Agent, CompactionOutcome, Compactor, FinalAnswer, Model, ToolExecutor, TurnCancellation,
    TurnError, TurnInput, TurnInputHandle,
};

pub(crate) enum TurnCompletion {
    Regular(Result<FinalAnswer, TurnError>),
    Compact(Result<CompactionOutcome, TurnError>),
}
pub(crate) enum TurnRequest {
    Question(String),
    Steered(TurnInput),
    CommandCompletion,
    CollaborationResult,
    PeerThread(
        clew::collaboration_input::PeerThreadInput,
        crate::peer_thread_journal::TargetTurn,
    ),
    Edit(clew::EditRequest),
    Compact,
}

/// A single in-process session. The only borrower that can drive a turn is
/// the port's returned future; dropping it does not synthesize cancellation.
pub(crate) struct SessionPort<M, T, C> {
    _approval_scope: ApprovalSessionGuard,
    agent: Agent<M, T, C>,
    observations: content_channel::ObservationReceiver,
    initial_projection_open: bool,
    turn_model: Option<crate::turn_model::TurnModelState>,
    active_cancel: Arc<Mutex<Option<TurnCancellation>>>,
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> SessionPort<M, T, C> {
    pub(crate) fn new(agent: Agent<M, T, C>) -> Self {
        Self::with_startup_notice(agent, None)
    }

    pub(crate) fn with_startup_notice(agent: Agent<M, T, C>, notice: Option<String>) -> Self {
        let (mut observer, observations) = content_channel::observation_channel();
        if let Some(message) = notice {
            use clew::RunObserver;
            let _ = observer.observe(&clew::RunObservation::SessionNotice { message });
        }
        if let Some(hooks) = agent.hook_manager() {
            let sink = observer.hook_sink();
            hooks.with_notice_observer(sink.clone());
            if let Some(message) = hooks.pending_notice() {
                sink(clew::hooks::HookNotice {
                    event: "Trust".into(),
                    message,
                });
            }
        }
        Self {
            _approval_scope: ApprovalSessionGuard(agent.approval_session()),
            agent: agent.with_run_observer(observer),
            observations,
            initial_projection_open: true,
            turn_model: None,
            active_cancel: Arc::default(),
        }
    }

    pub(crate) fn with_turn_model(mut self, turn_model: crate::turn_model::TurnModelState) -> Self {
        self.turn_model = Some(turn_model);
        self
    }

    pub(crate) fn turn_model(&self) -> Option<crate::turn_model::TurnModelState> {
        self.turn_model.clone()
    }

    /// New receiver and initial view belong to the same session generation.
    /// Before the first turn is polled this receiver has published no facts;
    /// committed history belongs to the snapshot, later facts to the stream.
    /// This is a one-shot handoff, not a reconnect API.
    pub(crate) fn take_initial_view(&mut self) -> Option<clew::RestoredSessionView> {
        std::mem::take(&mut self.initial_projection_open)
            .then(|| self.agent.restored_session_view())
    }

    pub(crate) fn observations(&mut self) -> &mut content_channel::ObservationReceiver {
        &mut self.observations
    }

    pub(crate) fn thread_read_handle(&self) -> Option<clew::ThreadReadHandle> {
        self.agent.thread_read_handle()
    }

    pub(crate) fn approvals(&self) -> Option<ApprovalPort> {
        self.agent.approval_broker().map(ApprovalPort)
    }

    pub(crate) fn tool_image_capability(&self) -> Arc<dyn Fn() -> bool + Send + Sync> {
        match self.turn_model.clone() {
            Some(state) => {
                Arc::new(move || state.snapshot.lock().unwrap().config.supports_tool_images())
            }
            None => {
                let supported = self.agent.supports_tool_images();
                Arc::new(move || supported)
            }
        }
    }

    pub(crate) fn supports_user_images(&self) -> bool {
        self.agent.supports_user_images()
    }

    pub(crate) fn skills_session(&self) -> Option<clew::skills::SkillsSession> {
        self.agent.skills_session()
    }

    pub(crate) fn tool_execution_runtime(&self) -> ToolExecutionRuntime {
        self.agent.tool_execution_runtime()
    }

    pub(crate) fn effective_permissions_snapshot(
        &self,
    ) -> Option<clew::permissions::EffectivePermissions> {
        self.agent.effective_permissions_snapshot()
    }

    pub(crate) fn mcp_published_tools_view(
        &self,
    ) -> Option<std::sync::Arc<dyn Fn() -> Vec<String> + Send + Sync>> {
        self.agent.mcp_published_tools_view()
    }

    pub(crate) fn mcp_published_tools(&self) -> Vec<String> {
        self.agent.mcp_published_tools()
    }

    pub(crate) fn mcp_runtime_view(&self) -> Option<clew::mcp::McpRuntimeView> {
        self.agent.mcp_runtime_view()
    }

    pub(crate) fn shutdown_tool_catalog(&self) -> Option<futures::future::BoxFuture<'static, ()>> {
        self.agent.shutdown_tool_catalog()
    }

    pub(crate) fn next_peer_turn_id(&self) -> u64 {
        self.agent.next_peer_turn_id()
    }

    pub(crate) fn command_session_id(&self) -> &str {
        self.agent.command_session_id()
    }

    pub(crate) fn command_activity_handle(
        &self,
    ) -> Option<clew::command_activity::CommandActivityHandle> {
        self.agent.command_activity_handle()
    }

    pub(crate) fn reconcile_command_activity(&mut self) -> Result<(), TurnError> {
        self.agent.reconcile_command_activity()
    }

    pub(crate) fn has_command_followup(&mut self) -> bool {
        self.agent.has_command_followup()
    }

    pub(crate) fn collaboration_activity_handle(
        &self,
    ) -> Option<clew::collaboration_input::CollaborationInbox> {
        self.agent.collaboration_inbox()
    }

    pub(crate) fn collaboration_result_offer(&self) -> Option<String> {
        if self.agent.is_unavailable() {
            return None;
        }
        self.agent.collaboration_inbox()?.result_wake_offer()
    }

    pub(crate) fn has_collaboration_followup(&self) -> bool {
        self.collaboration_result_offer().is_some()
    }

    pub(crate) fn claim_collaboration_followup(
        &self,
        expected: Option<&str>,
    ) -> Option<TurnRequest> {
        if self.agent.is_unavailable() {
            return None;
        }
        self.agent
            .collaboration_inbox()?
            .claim_result_wake(expected)
            .then_some(TurnRequest::CollaborationResult)
    }

    pub(crate) fn cancel_route(&self) -> EscapePort {
        EscapePort::new(self.active_cancel.clone(), self.approvals())
    }

    pub(crate) fn start(
        &mut self,
        request: TurnRequest,
    ) -> (
        impl std::future::Future<Output = TurnCompletion> + use<'_, M, T, C>,
        &mut content_channel::ObservationReceiver,
        SteerPort,
        RunningStatus,
    ) {
        self.initial_projection_open = false;
        let cancellation = TurnCancellation::new();
        *self.active_cancel.lock().unwrap() = Some(cancellation.clone());
        let input = SteerPort(self.agent.turn_input_handle());
        let agent = &mut self.agent;
        let route = self.active_cancel.clone();
        let token = cancellation.clone();
        let clear_route = ActiveRouteGuard(route);
        let future = async move {
            let _clear_route = clear_route;
            match request {
                TurnRequest::Question(question) => TurnCompletion::Regular(
                    agent.run_turn_with_cancellation(question, &token).await,
                ),
                TurnRequest::Steered(input) => {
                    TurnCompletion::Regular(agent.run_turn_with_steering(input, &token).await)
                }
                TurnRequest::CommandCompletion => {
                    TurnCompletion::Regular(agent.run_command_completion_turn(&token).await)
                }
                TurnRequest::CollaborationResult => {
                    TurnCompletion::Regular(agent.run_collaboration_turn(&token).await)
                }
                TurnRequest::PeerThread(input, _) => {
                    TurnCompletion::Regular(agent.run_peer_thread_turn(input, &token).await)
                }
                TurnRequest::Edit(request) => {
                    TurnCompletion::Regular(agent.run_edited_turn(request, &token).await)
                }
                TurnRequest::Compact => TurnCompletion::Compact(agent.run_compaction(&token).await),
            }
        };
        (
            future,
            &mut self.observations,
            input,
            RunningStatus(cancellation),
        )
    }
}
pub(crate) struct ApprovalSessionGuard(Option<clew::approvals::ApprovalSession>);
impl Drop for ApprovalSessionGuard {
    fn drop(&mut self) {
        if let Some(session) = &self.0 {
            session.close();
        }
    }
}

struct ActiveRouteGuard(Arc<Mutex<Option<TurnCancellation>>>);

impl Drop for ActiveRouteGuard {
    fn drop(&mut self) {
        *self.0.lock().unwrap() = None;
    }
}

pub(crate) struct RunningStatus(TurnCancellation);
impl RunningStatus {
    pub(crate) fn cancel_on_close(&self) {
        self.0.cancel();
    }
    pub(crate) fn is_cancelled(&self) -> bool {
        self.0.is_cancelled()
    }
    pub(crate) fn was_hook_aborted(&self) -> bool {
        self.0.was_hook_aborted()
    }
}

pub(crate) struct SteerPort(TurnInputHandle);
impl SteerPort {
    pub(crate) fn active_turn_id(&self) -> Option<clew::TurnId> {
        self.0.active_turn_id()
    }
    pub(crate) fn steer(
        &self,
        target: clew::TurnId,
        input: TurnInput,
    ) -> Result<clew::TurnId, clew::SteerError> {
        self.0.steer(target, input)
    }
}
#[cfg(test)]
impl From<TurnInputHandle> for SteerPort {
    fn from(handle: TurnInputHandle) -> Self {
        Self(handle)
    }
}

use clew::approvals::{ApprovalBroker, ApprovalError, ApprovalMode, ApprovalRequest, Decision};

#[derive(Clone)]
pub(crate) struct ApprovalPort(ApprovalBroker);
impl ApprovalPort {
    pub(crate) fn policy_snapshot(&self) -> Option<clew::execpolicy::PolicySnapshot> {
        self.0.policy_snapshot()
    }
    pub(crate) fn read_policy_file(
        &self,
        name: &str,
    ) -> Result<clew::execpolicy::PolicyFile, String> {
        self.0.read_policy_file(name)
    }
    pub(crate) fn save_policy_file(
        &self,
        name: &str,
        revision: &str,
        content: &str,
    ) -> Result<(), String> {
        self.0.save_policy_file(name, revision, content)
    }
    pub(crate) fn set_rule_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        self.0.set_rule_enabled(id, enabled)
    }
    pub(crate) fn remove_rule(&self, id: &str) -> Result<(), String> {
        self.0.remove_rule(id)
    }
    pub(crate) fn respond_persistent(
        &self,
        request: &ApprovalRequest,
    ) -> Result<(), ApprovalError> {
        if !self.0.pending().iter().any(|current| current == request) {
            return Err(ApprovalError::UnknownRequest);
        }
        self.0.respond_persistent(request.request_id)
    }
    pub(crate) fn pending(&self) -> Vec<ApprovalRequest> {
        self.0.pending()
    }
    pub(crate) fn mode_snapshot(&self) -> (ApprovalMode, u64) {
        self.0.mode_snapshot()
    }
    pub(crate) fn mode_status(&self) -> (ApprovalMode, u64, bool) {
        self.0.mode_status()
    }
    pub(crate) fn set_mode_at_version(
        &self,
        mode: ApprovalMode,
        version: u64,
    ) -> Result<(ApprovalMode, u64, bool), &'static str> {
        self.0.set_mode_at_version(mode, version)
    }
    pub(crate) fn set_mode(&self, mode: ApprovalMode) -> Result<(), String> {
        self.0.set_mode(mode)
    }
    pub(crate) fn has_reviewer(&self) -> bool {
        self.0.has_reviewer()
    }
    pub(crate) fn respond(
        &self,
        request: &ApprovalRequest,
        decision: Decision,
    ) -> Result<(), ApprovalError> {
        // One broker per current application scope; request IDs are never reused
        // within it. The broker rechecks cancellation and mode under its own lock.
        if !self.0.pending().iter().any(|current| current == request) {
            return Err(ApprovalError::UnknownRequest);
        }
        self.0.respond(request.request_id, decision)
    }
}
#[cfg(test)]
impl From<ApprovalBroker> for ApprovalPort {
    fn from(broker: ApprovalBroker) -> Self {
        Self(broker)
    }
}

pub(crate) struct EscapePort {
    active: Arc<Mutex<Option<TurnCancellation>>>,
    approvals: Option<ApprovalPort>,
}
impl EscapePort {
    pub(crate) fn new(
        active: Arc<Mutex<Option<TurnCancellation>>>,
        approvals: Option<ApprovalPort>,
    ) -> Self {
        Self { active, approvals }
    }
    pub(crate) fn interrupt_if_no_ask(&self) -> bool {
        if !self.approvals.as_ref().is_some_and(|approvals| {
            approvals
                .pending()
                .iter()
                .any(|request| request.mode == ApprovalMode::Ask)
        }) && let Some(cancellation) = self.active.lock().unwrap().as_ref()
        {
            cancellation.cancel();
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests;
