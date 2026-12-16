use clew::i18n::{Text, messages};
// Concrete managed-session preparation and commit. One frozen configuration owns both clients.

use crate::app_config::{AppConfig, ResolvedModel};
use clew::{
    Agent, ConversationCatalog, JsonlThreadStore, ModelCompactor, ModelRetryPolicy,
    ProductionModel, ProductionModelConfig, RepositoryBinding, SessionIdentity,
    ThreadPermissionStore, ToolExecutionRuntime, ToolExecutor, ToolRegistry,
};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub(crate) enum SessionPreparationError {
    History(Option<clew::ModelErrorReason>),
    ThreadAlreadyActive,
    Other(Text),
}

/// Recovery diagnostics keep their existing localized rendering; startup can
/// also carry the concrete writer-lock reason to its process boundary.
pub(crate) enum ThreadSwitchFailure {
    ThreadAlreadyActive(Text),
    Other(Text),
}
impl ThreadSwitchFailure {
    pub(crate) fn into_message(self) -> Text {
        match self {
            Self::ThreadAlreadyActive(message) | Self::Other(message) => message,
        }
    }
}

/// Load the same permission inputs for a managed session and for project-only
/// file completion. Neither operation derives policy from repository config.
fn managed_permission_settings(
    repository: &RepositoryBinding,
    application: &clew::local_data_root::LocalDataRoot,
    config_path: &Path,
) -> Result<(AppConfig, Vec<PathBuf>), SessionPreparationError> {
    let store = crate::config_store::ConfigStore::new(config_path, Some(repository.root()))
        .map_err(SessionPreparationError::from)?;
    store
        .ensure_writable()
        .map_err(|_| "permission configuration must be outside the workspace".to_owned())?;
    let mut protected = vec![application.path().to_path_buf()];
    protected.extend(store.command_protected_paths());
    protected.push(crate::siwc_management::accounts_root(config_path));
    let settings = match std::fs::read_to_string(config_path) {
        Ok(text) => AppConfig::parse_text(&text)?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => AppConfig::parse_text("{}")?,
        Err(_) => return Err("permission configuration unavailable".to_owned().into()),
    };
    Ok((settings, protected))
}

fn resolve_session_permissions(
    repository: &RepositoryBinding,
    settings: &AppConfig,
    history_path: &Path,
    mut protected: Vec<PathBuf>,
) -> Result<clew::permissions::EffectivePermissions, SessionPreparationError> {
    if let Some(directory) = history_path.parent() {
        protected.push(directory.to_path_buf());
    }
    let executable =
        std::env::current_exe().map_err(|_| "application location unavailable".to_owned())?;
    if let Some(directory) = executable.parent() {
        protected.push(directory.to_path_buf());
    }
    let mut permissions = settings.permissions().clone();
    permissions.mode = clew::approvals::ApprovalMode::Ask;
    permissions
        .resolve(repository.root(), &protected)
        .map_err(|error| error.to_string().into())
}

/// Initialize a managed top-level conversation without inheriting any
/// current session override or remembered approval from its dispatch source.
/// The target policy is composed from the same installed config and protected
/// paths as an ordinary managed session; the target writer later opens it.
pub(crate) fn initialize_new_root_permission_mode(
    store: &JsonlThreadStore,
    application: &clew::local_data_root::LocalDataRoot,
    config_path: &Path,
) -> Result<(), SessionPreparationError> {
    let repository = store.repository();
    let (settings, protected) = managed_permission_settings(repository, application, config_path)?;
    resolve_session_permissions(repository, &settings, store.path(), protected)?;
    ThreadPermissionStore::create(store, settings.permissions().mode)
        .map_err(|error| format!("thread permission settings unavailable: {error:?}"))?;
    Ok(())
}

pub(crate) fn preview_file_search_source(
    repository: RepositoryBinding,
    application: &clew::local_data_root::LocalDataRoot,
    config_path: &Path,
) -> Result<clew::file_search::FileSearchSource, SessionPreparationError> {
    let (settings, protected) = managed_permission_settings(&repository, application, config_path)?;
    let permissions = resolve_session_permissions(
        &repository,
        &settings,
        &application.threads_dir().join("preview"),
        protected,
    )?;
    clew::file_search::FileSearchSource::new(repository, permissions)
        .map_err(|error| format!("{error:?}").into())
}

impl From<String> for SessionPreparationError {
    fn from(message: String) -> Self {
        Self::Other(message.into())
    }
}

impl From<Text> for SessionPreparationError {
    fn from(message: Text) -> Self {
        Self::Other(message)
    }
}
impl SessionPreparationError {
    pub fn message(&self) -> clew::i18n::Text {
        use clew::i18n::messages;
        match self {
            Self::Other(error) => error.into(),
            Self::ThreadAlreadyActive => self.to_string().into(),
            Self::History(Some(clew::ModelErrorReason::HistoryProjectionInvalid)) => {
                messages::ui_selection_history_invalid().into()
            }
            Self::History(_) => messages::ui_selection_history_replay().into(),
        }
    }
}
impl std::fmt::Display for SessionPreparationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        use clew::ModelErrorReason;
        match self {
            Self::Other(Text::Literal(message)) => f.write_str(message),
            Self::Other(Text::Message(message)) => f.write_str(message.key()),
            Self::Other(Text::Lines(_))=> f.write_str("session preparation failed"),
            Self::ThreadAlreadyActive => f.write_str("thread reopen failed: ThreadAlreadyActive"),
            Self::History(reason) => f.write_str(match reason {
                Some(ModelErrorReason::HistoryProjectionInvalid) =>
                    "当前历史无法安全构造目标请求，请检查历史完整性；原始记录未改写，也可新建对话继续",
                _ => "当前历史未通过所选接入的回放校验；请选择兼容模型，或新建对话",
            }),
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) enum ModelSelectionError {
    Rejected(SessionPreparationError),
    Restored(SessionPreparationError),
    RestoreFailed {
        candidate: SessionPreparationError,
        fallback: SessionPreparationError,
        path: PathBuf,
    },
}

impl ModelSelectionError {
    pub fn message(&self) -> clew::i18n::Message {
        use clew::i18n::messages;
        match self {
            Self::Rejected(error) => messages::ui_selection_rejected(error.message()),
            Self::Restored(error) => messages::ui_selection_restored(error.message()),
            Self::RestoreFailed {
                candidate,
                fallback,
                path,
            } => messages::ui_selection_restore_failed(
                candidate.message(),
                fallback.message(),
                path.display().to_string(),
            ),
        }
    }
}
impl std::fmt::Display for ModelSelectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rejected(error) => write!(f, "模型未切换：{error}"),
            Self::Restored(error) => write!(
                f,
                "模型未切换：{error}。已用原配置恢复原模型，原对话记录保留"
            ),
            Self::RestoreFailed {
                candidate,
                fallback,
                path,
            } => write!(
                f,
                "模型未切换：{candidate}。原配置恢复也失败：{fallback}。当前无法继续提问；原对话路径保留：{}。可重新选择模型尝试恢复，或新建对话",
                path.display()
            ),
        }
    }
}

pub(crate) type ManagedAgent =
    Agent<ProductionModel, ToolRegistry, ModelCompactor<ProductionModel>>;

#[derive(Clone)]
pub(crate) struct ModelSnapshot {
    pub model: ResolvedModel,
    pub config: ProductionModelConfig,
}

#[cfg(test)]
mod tests;

impl ModelSnapshot {
    pub fn saved_identity(&self) -> clew::subagent_catalog::SavedModelIdentity {
        clew::subagent_catalog::SavedModelIdentity {
            profile_name: self.model.profile_name.clone(),
            service_id: self.model.service_id.clone(),
            model: self.model.model.clone(),
            protocol: self.model.access_settings().1,
            reasoning: self.model.reasoning.clone(),
        }
    }
    pub fn prepare(model: ResolvedModel) -> Result<Self, Text> {
        Self::prepare_with_credentials(model, &crate::credentials::SystemCredentials)
    }
    pub fn prepare_with_credentials(
        model: ResolvedModel,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<Self, Text> {
        let config = model.model_config_with_credentials_text(credentials)?;
        // Desktop capability projection uses the same resolved evidence as the
        // connected model transport, not a later reference refresh.
        let model =
            model.with_prepared_image_input(config.image_input(), config.supports_user_images());
        Ok(Self { model, config })
    }
}

/// Resolve the exactly recorded choice, not a different profile with a similar
/// display label. No transport/credential secret is stored in the thread.
pub(crate) fn resolve_thread_working_model(
    settings: &AppConfig,
    config_path: Option<&Path>,
    choice: &clew::subagent_catalog::SavedModelIdentity,
) -> Result<ResolvedModel, Text> {
    let mut model =
        settings.resolve_model_with_reasoning_text(&choice.profile_name, &choice.reasoning)?;
    if model.service_id != choice.service_id
        || model.model != choice.model
        || model.access_settings().1 != choice.protocol
    {
        return Err(messages::runtime_thread_model_reselect().into());
    }
    if let Some(source) = config_path {
        model = model.with_config_source(source);
    }
    Ok(model)
}

pub(crate) struct PreparedSession {
    pub agent: ManagedAgent,
    pub turn_model: crate::turn_model::TurnModelState,
    pub thread_id: String,
    pub session_id: String,
    pub recovery_events: Vec<clew::ThreadRecoveryEvent>,
    pub permissions: Option<clew::permissions::EffectivePermissions>,
    pub instruction_notice: Option<Text>,
    pub instruction_discovery: clew::project_instructions::InstructionDiscovery,
}

pub(crate) fn instruction_notice(
    snapshot: Option<&clew::project_instructions::InstructionSnapshot>,
) -> Option<Text> {
    let paths = snapshot?
        .documents
        .iter()
        .filter(|document| document.truncated)
        .map(|document| document.source.display().to_string())
        .collect::<Vec<_>>();
    (!paths.is_empty())
        .then(|| messages::runtime_project_instructions_truncated(paths.join("\n")).into())
}

#[derive(Clone)]
pub(crate) struct SessionFactory {
    repository: RepositoryBinding,
    startup_settings: AppConfig,
    tool_runtime: ToolExecutionRuntime,
    debug_compact: bool,
    skill_environment: Option<SkillEnvironment>,
    inherited_permissions: Option<clew::permissions::EffectivePermissions>,
    inherited_approval_broker: Option<clew::approvals::ApprovalBroker>,
    initial_approval_mode: Option<clew::approvals::ApprovalMode>,
    global_instruction_source: clew::project_instructions::GlobalInstructionSource,
    inherited_instruction_discovery: Option<clew::project_instructions::InstructionDiscovery>,
    cache_root_thread_id: Option<String>,
    #[cfg(test)]
    faults: std::cell::RefCell<std::collections::VecDeque<BuildFault>>,
}

#[derive(Clone)]
pub(crate) struct SkillEnvironment {
    pub application: clew::local_data_root::LocalDataRoot,
    pub home: PathBuf,
    pub discovery_directory: PathBuf,
    pub config_path: PathBuf,
}

impl SkillEnvironment {
    pub fn session(
        &self,
        store: &JsonlThreadStore,
        settings: &AppConfig,
    ) -> Result<clew::skills::SkillsSession, Text> {
        let current = match std::fs::read_to_string(&self.config_path) {
            Ok(text) => Some(AppConfig::parse_text(&text)?),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(messages::skills_config_unavailable().into()),
        };
        let settings = current.as_ref().unwrap_or(settings).skills();
        let directory = store
            .skills_discovery_directory()
            .unwrap_or(store.repository().root());
        let canonical = std::fs::canonicalize(directory)
            .map_err(|_| Text::from(messages::skills_discovery_unavailable()))?;
        if canonical != directory
            || !canonical.starts_with(store.repository().root())
            || !canonical.is_dir()
        {
            return Err(messages::skills_discovery_unavailable().into());
        }
        let roots = clew::skills::discover_roots(
            store.repository(),
            directory,
            &self.home,
            &self.application,
            &settings.extra_roots,
        )
        .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
        clew::skills::SkillsSession::new(roots, settings.disabled.clone(), Default::default())
            .inspect(|session| {
                if let Err(error) = session.start_watching() {
                    tracing::warn!(event = "skills_watcher_unavailable", reason = %error);
                }
            })
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }
}

#[cfg(test)]
#[derive(Clone, Copy)]
enum BuildFault {
    Open,
    Assemble,
}

#[derive(Clone, Copy)]
enum ThreadPermissionSource {
    Create,
    Saved,
}

impl SessionFactory {
    pub(crate) fn bind_model_source(&self, model: ResolvedModel) -> ResolvedModel {
        match &self.skill_environment {
            Some(environment) => model.with_config_source(&environment.config_path),
            None => model,
        }
    }
    pub(crate) fn current_settings(&self) -> Result<AppConfig, Text> {
        match &self.skill_environment {
            Some(environment) => crate::turn_model::read_settings(&environment.config_path),
            None => Ok(self.startup_settings.clone()),
        }
    }

    pub(crate) fn bind_turn_model<T: ToolExecutor>(
        &self,
        agent: Agent<ProductionModel, T, ModelCompactor<ProductionModel>>,
        snapshot: &ModelSnapshot,
    ) -> (
        Agent<ProductionModel, T, ModelCompactor<ProductionModel>>,
        crate::turn_model::TurnModelState,
    ) {
        let Some(environment) = &self.skill_environment else {
            return (
                agent,
                crate::turn_model::TurnModelState::new(snapshot.clone()),
            );
        };
        let mut source = crate::turn_model::TurnModelSource::new(
            environment.config_path.clone(),
            snapshot,
            self.debug_compact,
        );
        if agent.owns_root_thread() {
            source = source.with_thread_choice(snapshot);
        }
        let state = source.state.clone();
        let startup = self.startup_settings.clone();
        let approval = agent.approval_session();
        let permissions = agent.effective_permissions_snapshot();
        let repository = self.repository.clone();
        let runtime = self.tool_runtime.clone();
        let model_state = state.clone();
        let mut first_turn = true;
        let agent = agent.with_turn_preparation(move || {
            let prepared = source.prepare(&startup)?;
            if (first_turn || prepared.is_some())
                && let (Some(session), Some(permissions)) = (&approval, &permissions)
            {
                let config = model_state.snapshot.lock().unwrap().config.clone();
                session.set_turn_reviewer(std::sync::Arc::new(
                    clew::approvals::model_reviewer::ModelReviewer::new(
                        config,
                        repository.clone(),
                        permissions.read_only_view(),
                        runtime.clone(),
                        96 * 1024,
                    ),
                ));
            }
            first_turn = false;
            Ok(prepared)
        });
        let current_state = state.clone();
        let current_startup = self.startup_settings.clone();
        let prior_state = state.clone();
        let prior_startup = self.startup_settings.clone();
        let prior_path = environment.config_path.clone();
        let debug_compact = self.debug_compact;
        let agent = agent.with_downshift_source(
            move || {
                let snapshot = current_state.snapshot.lock().unwrap();
                clew::SampledModelContext {
                    model: snapshot.saved_identity(),
                    input_capacity: crate::execution_limits_for_model(
                        &current_startup,
                        debug_compact,
                        &snapshot.model,
                    )
                    .input_capacity_tokens()
                    .expect("managed models have a known input capacity"),
                }
            },
            move |old, _capacity| {
                let selected = prior_state.snapshot.lock().unwrap();
                let remembered = prior_state.previous.lock().unwrap();
                crate::turn_model::resolve_downshift_source(
                    &prior_path,
                    old,
                    &selected,
                    remembered.as_ref(),
                    &prior_startup,
                    debug_compact,
                    &crate::credentials::SystemCredentials,
                )
            },
        );
        (agent, state)
    }
    pub fn new(
        repository: RepositoryBinding,
        startup_settings: AppConfig,
        tool_runtime: ToolExecutionRuntime,
        debug_compact: bool,
    ) -> Self {
        Self {
            repository,
            startup_settings,
            tool_runtime,
            debug_compact,
            skill_environment: None,
            inherited_permissions: None,
            inherited_approval_broker: None,
            initial_approval_mode: None,
            global_instruction_source: Default::default(),
            inherited_instruction_discovery: None,
            cache_root_thread_id: None,
            #[cfg(test)]
            faults: Default::default(),
        }
    }

    pub fn with_skill_environment(mut self, environment: SkillEnvironment) -> Self {
        self.skill_environment = Some(environment);
        self
    }

    pub fn with_initial_approval_mode(
        mut self,
        mode: Option<clew::approvals::ApprovalMode>,
    ) -> Self {
        self.initial_approval_mode = mode;
        self
    }

    pub fn with_global_instruction_source(
        mut self,
        source: clew::project_instructions::GlobalInstructionSource,
    ) -> Self {
        self.global_instruction_source = source;
        self
    }

    pub(crate) fn with_initial_parent_global_rules(
        mut self,
        initial: clew::project_instructions::FrozenGlobalInstructions,
    ) -> Self {
        use clew::project_instructions::GlobalInstructionSource;
        if let GlobalInstructionSource::Directory(root) = self.global_instruction_source {
            self.global_instruction_source = GlobalInstructionSource::ChildStart { root, initial };
        }
        self
    }

    pub(crate) fn instruction_discovery(
        &self,
    ) -> Result<clew::project_instructions::InstructionDiscovery, Text> {
        if let Some(discovery) = &self.inherited_instruction_discovery {
            return Ok(discovery.clone());
        }
        let Some(environment) = &self.skill_environment else {
            return Ok(self.startup_settings.project_instructions().clone());
        };
        match std::fs::read_to_string(&environment.config_path) {
            Ok(text) => Ok(AppConfig::parse_text(&text)?.project_instructions().clone()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(_) => Err("project instruction configuration unavailable"
                .to_owned()
                .into()),
        }
    }

    pub(crate) fn with_parent_instruction_discovery(
        mut self,
        discovery: clew::project_instructions::InstructionDiscovery,
    ) -> Self {
        self.inherited_instruction_discovery = Some(discovery);
        self
    }

    pub fn with_parent_permissions(
        mut self,
        permissions: Option<clew::permissions::EffectivePermissions>,
    ) -> Self {
        self.inherited_permissions = permissions;
        self
    }

    /// Children created through this factory inherit the root conversation
    /// identity rather than their own child ThreadId.
    pub fn with_cache_root_thread_id(mut self, thread_id: impl Into<String>) -> Self {
        self.cache_root_thread_id = Some(thread_id.into());
        self
    }

    pub fn parent_permissions(&self) -> Option<&clew::permissions::EffectivePermissions> {
        self.inherited_permissions.as_ref()
    }

    pub fn with_parent_approval_broker(
        mut self,
        broker: Option<clew::approvals::ApprovalBroker>,
    ) -> Self {
        self.inherited_approval_broker = broker;
        self
    }

    pub fn parent_approval_broker(&self) -> Option<clew::approvals::ApprovalBroker> {
        self.inherited_approval_broker.clone()
    }

    pub fn reuse_approval_broker(
        &self,
        mut prepared: PreparedSession,
        broker: clew::approvals::ApprovalBroker,
        config: &clew::ProductionModelConfig,
    ) -> Result<PreparedSession, SessionPreparationError> {
        if broker.mode_store_thread_id().as_deref() != Some(prepared.thread_id.as_str()) {
            return Err("approval permission owner does not match the active thread"
                .to_owned()
                .into());
        }
        if let Some(permissions) = &prepared.permissions {
            broker.set_reviewer(Some(std::sync::Arc::new(
                clew::approvals::model_reviewer::ModelReviewer::new(
                    config.clone(),
                    self.repository.clone(),
                    permissions.read_only_view(),
                    self.tool_runtime.clone(),
                    96 * 1024,
                ),
            )));
        }
        let session = broker.session(&prepared.thread_id, &prepared.session_id);
        prepared.agent = prepared
            .agent
            .map_tool_executor(|tools| tools.with_approvals(session));
        let snapshot = prepared.turn_model.snapshot.lock().unwrap().clone();
        let previous = prepared.turn_model.previous.lock().unwrap().clone();
        (prepared.agent, prepared.turn_model) = self.bind_turn_model(prepared.agent, &snapshot);
        *prepared.turn_model.previous.lock().unwrap() = previous;
        Ok(prepared)
    }

    pub(crate) fn install_approvals(
        &self,
        tools: ToolRegistry,
        identity: &SessionIdentity,
        mode: clew::approvals::ApprovalMode,
        config: &clew::ProductionModelConfig,
        permissions: &clew::permissions::EffectivePermissions,
        mode_store: ThreadPermissionStore,
    ) -> ToolRegistry {
        let broker = self.inherited_approval_broker.clone().unwrap_or_else(|| {
            let broker = clew::approvals::ApprovalBroker::new(mode, 32);
            broker.bind_mode_store(mode_store);
            broker.set_reviewer(Some(std::sync::Arc::new(
                clew::approvals::model_reviewer::ModelReviewer::new(
                    config.clone(),
                    self.repository.clone(),
                    permissions.read_only_view(),
                    self.tool_runtime.clone(),
                    96 * 1024,
                ),
            )));
            broker
        });
        tools.with_approvals(broker.session(
            identity.thread_id().as_str(),
            identity.session_id().as_str(),
        ))
    }

    pub(crate) fn session_permissions(
        &self,
        history_path: &Path,
    ) -> Result<clew::permissions::EffectivePermissions, SessionPreparationError> {
        self.session_policy(history_path)
            .map(|(permissions, _, _)| permissions)
    }

    pub(crate) fn session_initial_approval_mode(
        &self,
        history_path: &Path,
    ) -> Result<clew::approvals::ApprovalMode, SessionPreparationError> {
        self.session_policy(history_path).map(|(_, mode, _)| mode)
    }

    fn session_policy(
        &self,
        history_path: &Path,
    ) -> Result<
        (
            clew::permissions::EffectivePermissions,
            clew::approvals::ApprovalMode,
            clew::mcp::McpConfig,
        ),
        SessionPreparationError,
    > {
        if let Some(permissions) = &self.inherited_permissions {
            let mode = self
                .inherited_approval_broker
                .as_ref()
                .map(|broker| broker.mode_snapshot().0)
                .unwrap_or(self.startup_settings.permissions().mode);
            return Ok((permissions.clone(), mode, Default::default()));
        }
        let (settings, protected) = if let Some(environment) = &self.skill_environment {
            managed_permission_settings(
                &self.repository,
                &environment.application,
                &environment.config_path,
            )?
        } else {
            (self.startup_settings.clone(), Vec::new())
        };
        let mode = self
            .initial_approval_mode
            .unwrap_or(settings.permissions().mode);
        let permissions =
            resolve_session_permissions(&self.repository, &settings, history_path, protected)?;
        Ok((permissions, mode, settings.mcp().clone()))
    }

    pub fn workspace_skills(&self) -> Result<Option<clew::skills::SkillsSession>, Text> {
        let Some(environment) = &self.skill_environment else {
            return Ok(None);
        };
        let current = match std::fs::read_to_string(&environment.config_path) {
            Ok(text) => AppConfig::parse_text(&text)?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                self.startup_settings.clone()
            }
            Err(_) => return Err(messages::skills_config_unavailable().into()),
        };
        let settings = current.skills();
        let roots = clew::skills::discover_roots(
            &self.repository,
            &environment.discovery_directory,
            &environment.home,
            &environment.application,
            &settings.extra_roots,
        )
        .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
        clew::skills::SkillsSession::new(roots, settings.disabled.clone(), Default::default())
            .inspect(|session| {
                if let Err(error) = session.start_watching() {
                    tracing::warn!(event = "skills_watcher_unavailable", reason = %error);
                }
            })
            .map(Some)
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }

    pub fn tool_runtime(&self) -> ToolExecutionRuntime {
        self.tool_runtime.clone()
    }

    pub fn file_search_source(
        &self,
        permissions: clew::permissions::EffectivePermissions,
    ) -> Result<clew::file_search::FileSearchSource, clew::RepositoryError> {
        clew::file_search::FileSearchSource::new(self.repository.clone(), permissions)
    }

    pub fn open(
        &self,
        path: &Path,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        #[cfg(test)]
        let fault = self.faults.borrow_mut().pop_front();
        #[cfg(test)]
        if matches!(fault, Some(BuildFault::Open)) {
            return Err("injected thread reopen failure".to_owned().into());
        }
        let store = JsonlThreadStore::open(path).map_err(|error| match error {
            clew::ThreadStoreError::ThreadArchived => {
                SessionPreparationError::Other(messages::cli_thread_archived().into())
            }
            clew::ThreadStoreError::ThreadAlreadyActive => {
                SessionPreparationError::ThreadAlreadyActive
            }
            other => format!("thread reopen failed: {other:?}").into(),
        })?;
        if store.subagent_origin().is_some() {
            return Err(Text::from(messages::cli_subagent_managed()).into());
        }
        #[cfg(test)]
        if matches!(fault, Some(BuildFault::Assemble)) {
            return Err("injected session assembly failure".to_owned().into());
        }
        let identity = SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
            .expect("generated session identity");
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Saved)
    }

    /// The application keeps this owner across parent Turns and model changes.
    #[cfg(test)]
    pub fn subagent_runtime(
        &self,
        parent_thread_id: &str,
    ) -> clew::subagents::SubagentRuntime<
        ProductionModel,
        ToolRegistry,
        ModelCompactor<ProductionModel>,
    > {
        clew::subagents::SubagentRuntime::new(
            parent_thread_id,
            self.startup_settings.max_subagents(),
            self.tool_runtime.clone(),
        )
    }

    pub fn subagent_runtime_for<T: clew::ToolExecutor + Send + 'static>(
        &self,
        parent_thread_id: &str,
    ) -> clew::subagents::SubagentRuntime<ProductionModel, T, ModelCompactor<ProductionModel>> {
        clew::subagents::SubagentRuntime::new(
            parent_thread_id,
            self.startup_settings.max_subagents(),
            self.tool_runtime.clone(),
        )
    }

    /// Called only inside the collaboration owner's admitted creation factory.
    /// `snapshot` is the parent's effective configuration, or a validated override.
    pub fn prepare_subagent(
        &self,
        catalog: &ConversationCatalog,
        identity: SessionIdentity,
        snapshot: &ModelSnapshot,
        origin: clew::subagent_context::SubagentOrigin,
    ) -> Result<PreparedSession, SessionPreparationError> {
        let id = identity.thread_id().as_str();
        if catalog.repository().root() != self.repository.root()
            || id == origin.parent_thread_id()
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err("invalid subagent identity or repository binding"
                .to_owned()
                .into());
        }
        let workspace = std::fs::canonicalize(catalog.workspace_dir())
            .map_err(|error| format!("subagent workspace unavailable: {error}"))?;
        if workspace != catalog.workspace_dir() || workspace.starts_with(self.repository.root()) {
            return Err("subagent workspace boundary changed".to_owned().into());
        }
        let directory = workspace.join("subagents");
        match std::fs::create_dir(&directory) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(format!("subagent directory creation failed: {error}").into()),
        }
        let canonical = std::fs::canonicalize(&directory)
            .map_err(|error| format!("subagent directory unavailable: {error}"))?;
        if canonical != directory || !canonical.is_dir() {
            return Err("subagent directory boundary changed".to_owned().into());
        }
        let store = JsonlThreadStore::create_subagent(
            directory.join(format!("{id}.jsonl")),
            id,
            &self.repository,
            origin.clone(),
        )
        .map_err(|error| format!("subagent thread creation failed: {error:?}"))?;
        // A later assembly failure releases the store lock; its durable creation
        // record remains truthful rather than being deleted as if it never existed.
        let prepared =
            self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Create)?;
        clew::subagent_catalog::SubagentCatalog::new(catalog).register(
            origin.parent_thread_id(),
            &prepared.thread_id,
            origin.name(),
            snapshot.saved_identity(),
        )?;
        Ok(prepared)
    }

    pub fn reopen_subagent(
        &self,
        catalog: &ConversationCatalog,
        parent: &str,
        identity: SessionIdentity,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        use clew::subagent_catalog::{SubagentCatalog, SubagentRecordState};
        if catalog.repository() != &self.repository {
            return Err("subagent catalog repository mismatch".to_owned().into());
        }
        let children = SubagentCatalog::new(catalog);
        let entry = children.lookup(parent, identity.thread_id().as_str())?;
        if entry.state != SubagentRecordState::Restorable {
            return Err(format!("subagent is not restorable: {:?}", entry.state).into());
        }
        if entry
            .model
            .as_ref()
            .is_none_or(|saved| saved.profile_name != snapshot.model.profile_name)
        {
            return Err("saved child model identity changed".to_owned().into());
        }
        let store = JsonlThreadStore::open(&entry.path)
            .map_err(|error| format!("subagent reopen failed: {error:?}"))?;
        if store.thread_id() != identity.thread_id().as_str()
            || store.repository() != &self.repository
            || store.subagent_origin().is_none_or(|origin| {
                origin.parent_thread_id() != parent || origin.name() != entry.name
            })
            || children.lookup(parent, &entry.thread_id)?.state != SubagentRecordState::Restorable
        {
            return Err("subagent identity or lifecycle changed during reopen"
                .to_owned()
                .into());
        }
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Saved)
    }

    fn assemble(
        &self,
        store: JsonlThreadStore,
        snapshot: &ModelSnapshot,
    ) -> Result<PreparedSession, SessionPreparationError> {
        let identity = SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
            .expect("generated session identity");
        self.assemble_with_identity(store, snapshot, identity, ThreadPermissionSource::Create)
    }

    fn assemble_with_identity(
        &self,
        mut store: JsonlThreadStore,
        snapshot: &ModelSnapshot,
        identity: SessionIdentity,
        permission_source: ThreadPermissionSource,
    ) -> Result<PreparedSession, SessionPreparationError> {
        if store.repository().root() != self.repository.root() {
            return Err("thread repository binding changed".to_owned().into());
        }
        snapshot
            .config
            .validate_history(store.restored_history().entries(), true)
            .map_err(|error| SessionPreparationError::History(error.reason()))?;
        let thread_id = store.thread_id().to_owned();
        let recovery_events = store.recovery_events().to_vec();
        let session_id = identity.session_id().as_str().to_owned();
        let model = ProductionModel::new(snapshot.config.clone());
        let usage_identity = clew::usage::UsageModelIdentity {
            service: snapshot.model.service_id.clone(),
            model: snapshot.model.model.clone(),
        };
        let compactor = ModelCompactor::new(ProductionModel::new(snapshot.config.clone()))
            .with_usage_model_identity(usage_identity.clone());
        let limits = crate::execution_limits_for_model(
            &self.startup_settings,
            self.debug_compact,
            &snapshot.model,
        );
        let tools = if let Some(environment) = &self.skill_environment {
            if store.skills_discovery_directory().is_none() {
                // Legacy records intentionally use the repository root, never this process cwd.
                let directory = store.repository().root().to_owned();
                store
                    .ensure_skills_discovery_directory(&directory)
                    .map_err(|error| format!("skills discovery metadata failed: {error:?}"))?;
            }
            ToolRegistry::new(self.repository.clone())
                .with_skills(environment.session(&store, &self.startup_settings)?)
        } else {
            ToolRegistry::new(self.repository.clone())
        };
        let (permissions, initial_mode, mcp) = self.session_policy(store.path())?;
        let mode_store = match permission_source {
            ThreadPermissionSource::Create => ThreadPermissionStore::create(&store, initial_mode),
            ThreadPermissionSource::Saved => ThreadPermissionStore::open(&store),
        }
        .map_err(|error| format!("thread permission settings unavailable: {error:?}"))?;
        // Children remain governed by their live parent's upper bound. Their own
        // metadata is checked on reopen, but never replaces the root broker's owner.
        let approval_mode = self
            .inherited_approval_broker
            .as_ref()
            .map(|broker| broker.mode_snapshot().0)
            .unwrap_or_else(|| mode_store.mode());
        let tools = tools
            .with_permissions(permissions.clone())
            .map_err(|_| "repository permissions unavailable".to_owned())?
            .with_web_retrieval(
                identity.session_id().as_str(),
                std::sync::Arc::new(clew::web::ParallelClient::new()),
            )
            .with_file_editing();
        #[cfg(any(windows, target_os = "macos"))]
        let tools = tools
            .with_command_execution(
                permissions.clone(),
                clew::restricted_execution::ExecutionAdapter::installed()
                    .map_err(|_| "restricted execution backend location unavailable".to_owned())?,
            )
            .map_err(|_| "command execution environment unavailable".to_owned())?;
        let instruction_discovery = self.instruction_discovery()?;
        let tools = tools
            .with_instruction_discovery(instruction_discovery.clone())
            .with_global_instruction_source(self.global_instruction_source.clone())
            .map_err(|error| {
                Text::from(messages::runtime_project_instructions(error.to_string()))
            })?;
        let instruction_notice = instruction_notice(tools.project_instructions());
        let tools = self.install_approvals(
            tools,
            &identity,
            approval_mode,
            &snapshot.config,
            &permissions,
            mode_store,
        );
        let tools = if store.subagent_origin().is_none() {
            // Only this root factory opens the user-local authorization
            // namespace. All saved registrations still use the already-bound
            // repository policy; children and anonymous owners stay unchanged.
            if let Some(environment) = &self.skill_environment {
                let config = crate::config_store::ConfigStore::new(
                    &environment.config_path,
                    Some(self.repository.root()),
                )
                .map_err(|_| "MCP configuration unavailable".to_owned())?;
                let auth = std::sync::Arc::new(crate::mcp_auth::McpAuthVault::system(
                    &environment.application,
                    &config,
                ));
                let source = std::sync::Arc::new(move || {
                    use clew::mcp::McpError;
                    config
                        .ensure_writable()
                        .map_err(|_| McpError::InvalidConfig)?;
                    config
                        .load_unobserved()
                        .map_err(|_| McpError::Unavailable)?
                        .document
                        .map(|doc| doc.mcp)
                        .map_err(|_| McpError::InvalidConfig)
                });
                tools.with_mcp_config_source(mcp, Some(auth), source)
            } else if mcp.has_enabled_servers() {
                tools.with_mcp_config(mcp)
            } else {
                Ok(tools)
            }
            .map_err(|error| {
                SessionPreparationError::from(format!(
                    "MCP configuration unavailable ({})",
                    error.code()
                ))
            })?
        } else {
            tools
        };
        let cache_root_thread_id = self
            .cache_root_thread_id
            .clone()
            .unwrap_or_else(|| identity.thread_id().as_str().to_owned());
        let agent = Agent::with_tool_executor(model, tools, limits, identity)
            .with_usage_model_identity(usage_identity)
            .with_cache_root_thread_id(cache_root_thread_id)
            .with_tool_execution_runtime(self.tool_runtime.clone())
            .with_auto_compactor(compactor, crate::AUTO_COMPACT_THRESHOLD_BYTES)
            .expect("validated auto compaction threshold")
            .with_model_request_timing(snapshot.model.timing())
            .with_model_retry_policy(
                ModelRetryPolicy::new(
                    crate::MODEL_RETRY_ATTEMPTS,
                    crate::MODEL_RETRY_INITIAL_BACKOFF,
                )
                .expect("fixed retry policy"),
            )
            .expect("model timing configured")
            .with_thread_store(store)
            .map_err(|error| format!("session restoration failed: {error:?}"))?;
        let (agent, turn_model) = self.bind_turn_model(agent, snapshot);
        Ok(PreparedSession {
            agent,
            turn_model,
            thread_id,
            session_id,
            recovery_events,
            permissions: Some(permissions),
            instruction_notice,
            instruction_discovery,
        })
    }
}

#[allow(
    clippy::large_enum_variant,
    reason = "The single runtime selection owns its configuration by value; transitions are infrequent and both populated variants are large"
)]
enum Selection {
    None,
    Unprepared(ResolvedModel),
    Frozen(ModelSnapshot),
}

pub(crate) struct ModelRuntime {
    selection: Selection,
    startup_selection: Option<ResolvedModel>,
    pub thread_path: Option<PathBuf>,
    pub thread_id: Option<String>,
    prepared: Option<PreparedSession>,
    pub error: Option<Text>,
}

impl ModelRuntime {
    pub(crate) fn adopt_turn_model(&mut self, snapshot: ModelSnapshot) {
        self.selection = Selection::Frozen(snapshot);
    }
    pub fn new(selected: Option<ResolvedModel>) -> Self {
        Self {
            startup_selection: selected.clone(),
            selection: selected.map_or(Selection::None, Selection::Unprepared),
            thread_path: None,
            thread_id: None,
            prepared: None,
            error: None,
        }
    }
    pub fn current(&self) -> Option<&ResolvedModel> {
        match &self.selection {
            Selection::None => None,
            Selection::Unprepared(model) => Some(model),
            Selection::Frozen(snapshot) => Some(&snapshot.model),
        }
    }
    pub fn ready(&self) -> bool {
        matches!(self.selection, Selection::Frozen(_)) && self.error.is_none()
    }
    pub fn snapshot(&self) -> Option<&ModelSnapshot> {
        match &self.selection {
            Selection::Frozen(snapshot) => Some(snapshot),
            _ => None,
        }
    }
    pub fn take_prepared(&mut self) -> Option<PreparedSession> {
        self.prepared.take()
    }

    pub fn new_conversation(&mut self) {
        self.prepared = None;
        self.thread_path = None;
        self.thread_id = None;
        self.error = None;
        self.selection = self
            .startup_selection
            .clone()
            .map_or(Selection::None, Selection::Unprepared);
    }

    pub fn new_conversation_with_default(&mut self, default: Option<ResolvedModel>) {
        self.startup_selection = default;
        self.new_conversation();
    }

    pub fn choose_new_conversation(
        &mut self,
        candidate: Result<ResolvedModel, Text>,
    ) -> Result<(), ModelSelectionError> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("model_selection", operation_id = operation.as_str()).entered();
        tracing::info!(
            event = "model_selection_started",
            stage = "new_conversation"
        );
        let snapshot = candidate
            .and_then(ModelSnapshot::prepare)
            .map_err(|error| {
                tracing::warn!(
                    event = "model_selection_finished",
                    result = "rejected",
                    reason = "candidate_preparation"
                );
                ModelSelectionError::Rejected(error.into())
            })?;
        self.new_conversation();
        self.selection = Selection::Frozen(snapshot);
        tracing::info!(event = "model_selection_finished", result = "accepted");
        Ok(())
    }

    pub fn start_question(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
    ) -> Result<(), Text> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("session_preparation", operation_id = operation.as_str()).entered();
        tracing::info!(event = "session_preparation_started");
        let result = self.start_question_inner(factory, catalog);
        if result.is_ok() {
            tracing::info!(event = "session_preparation_finished", result = "success");
        } else {
            tracing::error!(
                event = "session_preparation_finished",
                result = "failed",
                reason = "session_unavailable"
            );
        }
        result
    }

    fn start_question_inner(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
    ) -> Result<(), Text> {
        let snapshot = match &self.selection {
            Selection::None => return Err(messages::runtime_select_first().into()),
            Selection::Unprepared(model) => ModelSnapshot::prepare(model.clone())?,
            Selection::Frozen(snapshot) => snapshot.clone(),
        };
        let result = if let Some(path) = &self.thread_path {
            factory.open(path, &snapshot)
        } else {
            let mut store = catalog
                .create(&crate::new_runtime_id("thread"))
                .map_err(|error| messages::runtime_thread_create(format!("{error:?}")))?;
            if let Some(environment) = &factory.skill_environment {
                let cwd = std::fs::canonicalize(&environment.discovery_directory)
                    .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
                let directory = if cwd.starts_with(factory.repository.root()) {
                    cwd
                } else {
                    factory.repository.root().to_owned()
                };
                store
                    .ensure_skills_discovery_directory(&directory)
                    .map_err(|error| Text::from(messages::skills_error(format!("{error:?}"))))?;
            }
            self.thread_path = Some(store.path().to_owned());
            self.thread_id = Some(store.thread_id().to_owned());
            factory.assemble(store, &snapshot).and_then(|mut prepared| {
                prepared
                    .agent
                    .persist_working_model_selection(snapshot.saved_identity())
                    .map_err(|error| {
                        format!("thread working model could not be saved: {error:?}")
                    })?;
                Ok(prepared)
            })
        };
        match result {
            Ok(prepared) => {
                self.thread_id = Some(prepared.thread_id.clone());
                self.prepared = Some(prepared);
                self.selection = Selection::Frozen(snapshot);
                self.error = None;
                Ok(())
            }
            Err(error) => {
                self.error = Some(error.message().into());
                Err(error.message())
            }
        }
    }

    /// Called only after the UI released its Agent/store. Publish the candidate after assembly.
    pub fn choose(
        &mut self,
        factory: &SessionFactory,
        candidate: Result<ResolvedModel, Text>,
    ) -> Result<(), ModelSelectionError> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("model_selection", operation_id = operation.as_str()).entered();
        tracing::info!(event = "model_selection_started");
        let result = self.choose_inner(factory, candidate);
        match &result {
            Ok(()) => tracing::info!(event = "model_selection_finished", result = "accepted"),
            Err(ModelSelectionError::Rejected(_)) => tracing::warn!(
                event = "model_selection_finished",
                result = "rejected",
                reason = "candidate_preparation"
            ),
            Err(ModelSelectionError::Restored(_)) => tracing::warn!(
                event = "model_selection_finished",
                result = "restored",
                reason = "candidate_failed_previous_restored"
            ),
            Err(ModelSelectionError::RestoreFailed { .. }) => tracing::error!(
                event = "model_selection_finished",
                result = "failed",
                reason = "candidate_and_fallback_failed"
            ),
        }
        result
    }

    fn choose_inner(
        &mut self,
        factory: &SessionFactory,
        candidate: Result<ResolvedModel, Text>,
    ) -> Result<(), ModelSelectionError> {
        let candidate = candidate
            .and_then(ModelSnapshot::prepare)
            .map_err(SessionPreparationError::from);
        if self.thread_path.is_none() {
            let candidate = candidate.map_err(ModelSelectionError::Rejected)?;
            self.selection = Selection::Frozen(candidate);
            self.error = None;
            return Ok(());
        }
        self.prepared = None;
        let path = self.thread_path.as_ref().unwrap().clone();
        let new_session = candidate.and_then(|candidate| {
            factory
                .open(&path, &candidate)
                .map(|prepared| (candidate, prepared))
        });
        match new_session {
            Ok((snapshot, prepared)) => {
                if let Selection::Frozen(previous) = &self.selection {
                    *prepared.turn_model.previous.lock().unwrap() = Some(previous.model.clone());
                }
                self.thread_id = Some(prepared.thread_id.clone());
                self.selection = Selection::Frozen(snapshot);
                self.prepared = Some(prepared);
                self.error = None;
                Ok(())
            }
            Err(candidate_error) => {
                tracing::debug!(
                    event = "model_fallback_selected",
                    reason = "reuse_frozen_configuration"
                );
                let fallback = match &self.selection {
                    Selection::Frozen(old) => factory.open(&path, old),
                    _ => Err(Text::from(messages::runtime_no_fallback()).into()),
                };
                match fallback {
                    Ok(prepared) => {
                        self.thread_id = Some(prepared.thread_id.clone());
                        self.prepared = Some(prepared);
                        self.error = None;
                        Err(ModelSelectionError::Restored(candidate_error))
                    }
                    Err(fallback_error) => {
                        let error = ModelSelectionError::RestoreFailed {
                            candidate: candidate_error,
                            fallback: fallback_error,
                            path,
                        };
                        self.error = Some(error.message().into());
                        Err(error)
                    }
                }
            }
        }
    }

    /// The TUI has released its Agent/store before requesting deletion.
    pub fn delete_conversation(
        &mut self,
        factory: &SessionFactory,
        catalog: &ConversationCatalog,
        path: &std::path::Path,
    ) -> Result<(bool, Option<Text>), Text> {
        self.prepared = None;
        let current = self.thread_path.as_deref() == Some(path);
        let target_id = if current {
            self.thread_id.clone()
        } else {
            JsonlThreadStore::inspect(path)
                .ok()
                .map(|entry| entry.thread_id().to_owned())
        };
        let result = if target_id
            .as_deref()
            .is_some_and(|id| factory.tool_runtime.has_running_thread(id))
        {
            Err(Text::from(messages::runtime_tools_running()))
        } else {
            catalog.delete(path, None).map_err(|error| match error {
                clew::ConversationCatalogError::ThreadAlreadyActive => {
                    messages::runtime_other_window().into()
                }
                other => messages::runtime_delete_failed(format!("{other:?}")).into(),
            })
        };
        let result = result.map(|warning| {
            warning
                .map(|kind| Text::from(messages::runtime_delete_title_warning(format!("{kind:?}"))))
        });
        if result.is_ok() && current {
            self.new_conversation();
            return result.map(|warning| (true, warning));
        }
        // Retain the original conversation on failure, and after deleting another row.
        if let Some(old_path) = self.thread_path.clone()
            && let Err(recovery) = self.switch_thread(factory, old_path)
        {
            return Err(match result {
                Ok(_) => messages::runtime_delete_recovery(recovery).into(),
                Err(error) => messages::runtime_operation_recovery(error, recovery).into(),
            });
        }
        result.map(|warning| (false, warning))
    }

    pub fn switch_thread(&mut self, factory: &SessionFactory, path: PathBuf) -> Result<(), Text> {
        self.switch_thread_with_failure(factory, path)
            .map_err(ThreadSwitchFailure::into_message)
    }

    pub(crate) fn switch_thread_with_failure(
        &mut self,
        factory: &SessionFactory,
        path: PathBuf,
    ) -> Result<(), ThreadSwitchFailure> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("conversation_switch", operation_id = operation.as_str()).entered();
        tracing::info!(event = "conversation_switch_started");
        let result = self.switch_thread_inner(factory, path, false);
        if result.is_ok() {
            tracing::info!(event = "conversation_switch_finished", result = "success");
        } else {
            tracing::error!(
                event = "conversation_switch_finished",
                result = "failed",
                reason = "conversation_recovery"
            );
        }
        result
    }

    /// An explicit startup --profile is an intentional override of this thread,
    /// unlike an ambient default or another open conversation's choice.
    pub(crate) fn switch_thread_with_explicit_profile(
        &mut self,
        factory: &SessionFactory,
        path: PathBuf,
    ) -> Result<(), ThreadSwitchFailure> {
        self.switch_thread_inner(factory, path, true)
    }

    fn switch_thread_inner(
        &mut self,
        factory: &SessionFactory,
        path: PathBuf,
        explicit: bool,
    ) -> Result<(), ThreadSwitchFailure> {
        self.prepared = None;
        let result: Result<
            (String, Option<ModelSnapshot>, Option<PreparedSession>),
            SessionPreparationError,
        > = (|| {
            // Read settings and assemble under the same writer; a separate
            // unlocked read could race an accepted selection in another host.
            let store = JsonlThreadStore::open(&path).map_err(|error| match error {
                clew::ThreadStoreError::ThreadArchived => {
                    SessionPreparationError::Other(messages::cli_thread_archived().into())
                }
                clew::ThreadStoreError::ThreadAlreadyActive => {
                    SessionPreparationError::ThreadAlreadyActive
                }
                other => format!("thread reopen failed: {other:?}").into(),
            })?;
            if store.subagent_origin().is_some() {
                return Err(Text::from(messages::cli_subagent_managed()).into());
            }
            if store.repository().root() != factory.repository.root() {
                return Err(Text::from(messages::runtime_binding_changed()).into());
            }
            let thread = store.thread_id().to_owned();
            let saved = store
                .working_model_selection()
                .or_else(|| store.last_sampled_model_identity());
            let snapshot = if explicit {
                self.current()
                    .cloned()
                    .and_then(|model| ModelSnapshot::prepare(model).ok())
            } else if store.working_model_selection_invalid() {
                None
            } else if let Some(saved) = saved {
                let config_path = factory
                    .skill_environment
                    .as_ref()
                    .map(|env| env.config_path.as_path());
                let current = config_path
                    .and_then(|p| std::fs::read_to_string(p).ok())
                    .and_then(|text| AppConfig::parse_text(&text).ok());
                let config = if config_path.is_some() {
                    current.as_ref()
                } else {
                    Some(&factory.startup_settings)
                };
                config
                    .and_then(|config| {
                        resolve_thread_working_model(config, config_path, saved).ok()
                    })
                    .map(|model| crate::apply_debug_model(model, factory.debug_compact))
                    .and_then(|model| ModelSnapshot::prepare(model).ok())
            } else if store.restored_history().entries().is_empty()
                || JsonlThreadStore::fork_origin(&path)
                    .ok()
                    .flatten()
                    .is_some()
            {
                self.startup_selection
                    .clone()
                    .and_then(|model| ModelSnapshot::prepare(model).ok())
            } else {
                None
            };
            if explicit && snapshot.is_none() {
                return Err(Text::from(messages::runtime_thread_model_reselect()).into());
            }
            let Some(snapshot) = snapshot else {
                // Keep the destination open for history and a deliberate
                // reselection. Never fall back to a different model here.
                ThreadPermissionStore::open(&store).map_err(|error| {
                    format!("thread permission settings unavailable: {error:?}")
                })?;
                return Ok((thread, None, None));
            };
            let identity =
                SessionIdentity::new(store.thread_id(), crate::new_runtime_id("session"))
                    .expect("generated session identity");
            let prepared = factory.assemble_with_identity(
                store,
                &snapshot,
                identity,
                ThreadPermissionSource::Saved,
            )?;
            Ok((thread, Some(snapshot), Some(prepared)))
        })();
        match result {
            Ok((thread, snapshot, prepared)) => {
                self.thread_id = Some(thread);
                self.thread_path = Some(path);
                self.error = snapshot
                    .is_none()
                    .then(|| messages::runtime_thread_model_reselect().into());
                self.selection = snapshot.map_or(Selection::None, Selection::Frozen);
                self.prepared = prepared;
                Ok(())
            }
            Err(error) => {
                if let (Some(old_path), Selection::Frozen(snapshot)) =
                    (&self.thread_path, &self.selection)
                {
                    match factory.open(old_path, snapshot) {
                        Ok(prepared) => {
                            self.thread_id = Some(prepared.thread_id.clone());
                            self.prepared = Some(prepared);
                            self.error = None;
                            return Err(ThreadSwitchFailure::Other(
                                messages::runtime_switch_restored(error.message()).into(),
                            ));
                        }
                        Err(fallback_error) => {
                            let message: Text = messages::runtime_switch_recovery(
                                error.message(),
                                fallback_error.message(),
                                old_path.display().to_string(),
                            )
                            .into();
                            self.error = Some(message.clone());
                            return Err(ThreadSwitchFailure::Other(message));
                        }
                    }
                }
                let message: Text =
                    messages::runtime_recovery_path(error.message(), path.display().to_string())
                        .into();
                self.error = Some(message.clone());
                Err(
                    if matches!(error, SessionPreparationError::ThreadAlreadyActive) {
                        ThreadSwitchFailure::ThreadAlreadyActive(message)
                    } else {
                        ThreadSwitchFailure::Other(message)
                    },
                )
            }
        }
    }
}
