//! In-process application composition. No terminal or presentation dependency.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use codebase_agent::i18n::{LocaleSnapshot, messages};
use codebase_agent::local_data_root::LocalDataRoot;
use codebase_agent::project_instructions::GlobalInstructionSource;
use codebase_agent::{ConversationCatalog, RepositoryBinding, ToolExecutionRuntime};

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
}

impl<'a> StartupSession<'a> {
    pub fn open(
        repository: RepositoryBinding,
        resume_path: Option<PathBuf>,
        resume_id: Option<&str>,
        debug_compact: bool,
        management: model_management::ModelManagement,
        selected_model: Option<app_config::ResolvedModel>,
        data_root: Option<&'a LocalDataRoot>,
        locale: &LocaleSnapshot,
    ) -> Result<Self, String> {
        let startup_settings = management
            .config()
            .unwrap_or_else(|_| app_config::AppConfig::parse("{}").expect("default tool settings"));
        let repository_root = repository.root().display().to_string();
        let application_root =
            data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
        let catalog = ConversationCatalog::with_data_root(application_root, repository.clone())
            .map_err(|error| {
                if error == codebase_agent::ConversationCatalogError::StateInsideRepository {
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
            runtime
                .switch_thread(&factory, path)
                .map_err(|error| locale.text(&error))?;
            if runtime.thread_id.as_deref() != resume_id {
                return Err(
                    locale.format(&messages::cli_thread_recovery("thread identity changed"))
                );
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
        })
    }
    pub async fn attach(
        &self,
        mut prepared: model_runtime::PreparedSession,
        collaboration: &mut subagent_tools::CollaborationOwner,
        locale: &LocaleSnapshot,
    ) -> Result<PresentedSession, String> {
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
        let child_factory = self
            .factory
            .clone()
            .with_parent_permissions(prepared.permissions.clone())
            .with_parent_instruction_discovery(prepared.instruction_discovery.clone())
            .with_parent_approval_broker(prepared.agent.approval_broker())
            .with_cache_root_thread_id(prepared.thread_id.clone())
            .with_global_instruction_source(GlobalInstructionSource::Inherited(
                prepared.global_instructions.clone(),
            ));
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
            })
            .with_collaboration_inbox(inbox);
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
    pub agent: codebase_agent::Agent<
        codebase_agent::ProductionModel,
        subagent_tools::SubagentTools<codebase_agent::ToolRegistry>,
        codebase_agent::ModelCompactor<codebase_agent::ProductionModel>,
    >,
    pub turn_model: crate::turn_model::TurnModelState,
    pub title_config: codebase_agent::ProductionModelConfig,
    pub thread_id: String,
    pub session_id: String,
    pub recovery_events: Vec<codebase_agent::ThreadRecoveryEvent>,
    pub instruction_notice: Option<codebase_agent::i18n::Text>,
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

use codebase_agent::{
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
    Compact,
}

/// A single in-process session. The only borrower that can drive a turn is
/// the port's returned future; dropping it does not synthesize cancellation.
pub(crate) struct SessionPort<M, T, C> {
    agent: Agent<M, T, C>,
    pub(crate) observations: content_channel::ObservationReceiver,
    active_cancel: Arc<Mutex<Option<TurnCancellation>>>,
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> SessionPort<M, T, C> {
    pub(crate) fn new(agent: Agent<M, T, C>) -> Self {
        let (observer, observations) = content_channel::observation_channel();
        Self {
            agent: agent.with_run_observer(observer),
            observations,
            active_cancel: Arc::default(),
        }
    }

    pub(crate) fn restored_session_view(&self) -> codebase_agent::RestoredSessionView {
        self.agent.restored_session_view()
    }

    pub(crate) fn approval_broker(&self) -> Option<codebase_agent::approvals::ApprovalBroker> {
        self.agent.approval_broker()
    }

    pub(crate) fn approval_scope(&self) -> ApprovalSessionGuard {
        ApprovalSessionGuard(self.agent.approval_session())
    }

    pub(crate) fn skills_session(&self) -> Option<codebase_agent::skills::SkillsSession> {
        self.agent.skills_session()
    }

    pub(crate) fn tool_execution_runtime(&self) -> ToolExecutionRuntime {
        self.agent.tool_execution_runtime()
    }

    pub(crate) fn effective_permissions_snapshot(
        &self,
    ) -> Option<codebase_agent::permissions::EffectivePermissions> {
        self.agent.effective_permissions_snapshot()
    }

    pub(crate) fn cancel_route(&self) -> Arc<Mutex<Option<TurnCancellation>>> {
        self.active_cancel.clone()
    }

    pub(crate) fn start(
        &mut self,
        request: TurnRequest,
    ) -> (
        impl std::future::Future<Output = TurnCompletion> + use<'_, M, T, C>,
        &mut content_channel::ObservationReceiver,
        TurnInputHandle,
        TurnCancellation,
    ) {
        let cancellation = TurnCancellation::new();
        *self.active_cancel.lock().unwrap() = Some(cancellation.clone());
        let input = self.agent.turn_input_handle();
        let agent = &mut self.agent;
        let route = self.active_cancel.clone();
        let token = cancellation.clone();
        let future = async move {
            let result = match request {
                TurnRequest::Question(question) => TurnCompletion::Regular(
                    agent.run_turn_with_cancellation(question, &token).await,
                ),
                TurnRequest::Steered(input) => {
                    TurnCompletion::Regular(agent.run_turn_with_steering(input, &token).await)
                }
                TurnRequest::Compact => TurnCompletion::Compact(agent.run_compaction(&token).await),
            };
            *route.lock().unwrap() = None;
            result
        };
        (future, &mut self.observations, input, cancellation)
    }
}
pub(crate) struct ApprovalSessionGuard(Option<codebase_agent::approvals::ApprovalSession>);
impl Drop for ApprovalSessionGuard {
    fn drop(&mut self) {
        if let Some(session) = &self.0 {
            session.close();
        }
    }
}
