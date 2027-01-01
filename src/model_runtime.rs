use clew::i18n::{Text, messages};
// Concrete managed-session preparation and commit. One frozen configuration owns both clients.

use crate::app_config::{AppConfig, ResolvedModel};
use clew::{
    Agent, ConversationCatalog, JsonlThreadStore, ModelCompactor, ModelRetryPolicy,
    ProductionModel, ProductionModelConfig, RepositoryBinding, SessionIdentity,
    ThreadPermissionStore, ToolExecutionRuntime, ToolExecutor, ToolRegistry,
};
use std::path::{Path, PathBuf};

mod model_snapshot;
mod session_factory;
mod skills;
#[cfg(test)]
mod tests;
mod types;

pub(crate) use model_snapshot::{ModelSnapshot, resolve_thread_working_model};
pub(crate) use skills::SkillEnvironment;
pub(crate) use types::{ModelSelectionError, SessionPreparationError, ThreadSwitchFailure};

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

pub(crate) type ManagedAgent =
    Agent<ProductionModel, ToolRegistry, ModelCompactor<ProductionModel>>;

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
            let mut discovery_notice = None;
            if let Some(environment) = &factory.skill_environment {
                let directory = match std::fs::canonicalize(&environment.discovery_directory) {
                    Ok(cwd) if cwd.is_dir() && cwd.starts_with(factory.repository.root()) => cwd,
                    Ok(_) => factory.repository.root().to_owned(),
                    Err(error) => {
                        discovery_notice = Some(
                            messages::runtime_optional_unavailable(
                                "Skills discovery directory",
                                error.to_string(),
                            )
                            .into(),
                        );
                        factory.repository.root().to_owned()
                    }
                };
                store
                    .ensure_skills_discovery_directory(&directory)
                    .map_err(|error| Text::from(messages::skills_error(format!("{error:?}"))))?;
            }
            self.thread_path = Some(store.path().to_owned());
            self.thread_id = Some(store.thread_id().to_owned());
            factory.assemble(store, &snapshot).and_then(|mut prepared| {
                if let Some(notice) = discovery_notice {
                    prepared.instruction_notice = Some(Text::Lines(
                        prepared
                            .instruction_notice
                            .take()
                            .into_iter()
                            .chain(Some(notice))
                            .collect(),
                    ));
                }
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
            // Invalid history belongs to the destination too. Open it read-only,
            // rather than silently restoring the previously active conversation.
            let snapshot = snapshot.filter(|snapshot| {
                snapshot
                    .config
                    .validate_history(store.restored_history().entries(), true)
                    .is_ok()
            });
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
