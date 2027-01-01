//! Application commands for model management; UI drafts do not own configuration or credentials.

use crate::app_config::{
    AppConfig, Authentication, ConfigFile, ProfileSettings, ResolvedModel, ServiceSettings,
};
use crate::config_store::{
    ConfigSnapshot, ConfigStore, ConfigStoreError, ConfigStoreErrorKind, ConfigVersion,
};
use crate::credentials::{CredentialStore, SystemCredentials};
use crate::model_capabilities::CapabilityView;
use crate::model_probe::ProbeKind;
use crate::model_runtime::ModelSnapshot;
use clew::TurnCancellation;
use clew::i18n::{Text, messages};
use std::collections::BTreeMap;
use std::path::PathBuf;
use tracing::Instrument;

mod catalog;
mod configuration;
mod credentials_and_accounts;
mod view;

use credentials_and_accounts::DraftCredentials;

pub(crate) const DEBUG_OUTPUT_RESERVE_TOKENS: u64 = 4 * 1024;
pub(crate) const CATALOG_REFRESH_TTL: std::time::Duration =
    std::time::Duration::from_secs(24 * 60 * 60);

pub(crate) fn apply_debug_model(mut model: ResolvedModel, debug_compact: bool) -> ResolvedModel {
    if debug_compact {
        model.max_output_tokens = model.max_output_tokens.min(DEBUG_OUTPUT_RESERVE_TOKENS);
    }
    model
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ManagementErrorKind {
    SharedConfirmation,
    VersionConflict,
    InvalidConfiguration,
    UnreadableConfiguration,
    CredentialStorage,
    CredentialPreparation,
    ConfigurationWrite,
    WriteProtected,
    Busy,
    BackupUnavailable,
    EditorUnavailable,
}

fn management_error_code(kind: ManagementErrorKind) -> &'static str {
    match kind {
        ManagementErrorKind::SharedConfirmation => "shared_confirmation",
        ManagementErrorKind::VersionConflict => "version_conflict",
        ManagementErrorKind::InvalidConfiguration => "invalid_configuration",
        ManagementErrorKind::UnreadableConfiguration => "unreadable_configuration",
        ManagementErrorKind::CredentialStorage => "credential_storage",
        ManagementErrorKind::CredentialPreparation => "credential_preparation",
        ManagementErrorKind::ConfigurationWrite => "configuration_write",
        ManagementErrorKind::WriteProtected => "write_protected",
        ManagementErrorKind::Busy => "busy",
        ManagementErrorKind::BackupUnavailable => "backup_unavailable",
        ManagementErrorKind::EditorUnavailable => "editor_unavailable",
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum ManagementError {
    SharedConfirmation {
        affected: Vec<String>,
    },
    Failure {
        kind: ManagementErrorKind,
        message: Text,
    },
}
impl ManagementError {
    fn failure(kind: ManagementErrorKind, message: impl Into<Text>) -> Self {
        Self::Failure {
            kind,
            message: message.into(),
        }
    }
    pub(crate) fn message(&self) -> Text {
        match self {
            Self::SharedConfirmation { affected } => {
                messages::management_shared_confirm(affected.join(", ")).into()
            }
            Self::Failure { message, .. } => message.clone(),
        }
    }
    pub fn kind(&self) -> ManagementErrorKind {
        match self {
            Self::SharedConfirmation { .. } => ManagementErrorKind::SharedConfirmation,
            Self::Failure { kind, .. } => *kind,
        }
    }
}
impl std::fmt::Display for ManagementError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::SharedConfirmation { affected } => {
                write!(f, "共享接入修改影响：{}；请确认后保存", affected.join("、"))
            }
            Self::Failure { kind, message } => match message {
                Text::Literal(value) => write!(f, "{value}"),
                Text::Message(_) | Text::Lines(_) => write!(
                    f,
                    "configuration operation failed ({})",
                    management_error_code(*kind)
                ),
            },
        }
    }
}
impl From<ConfigStoreError> for ManagementError {
    fn from(error: ConfigStoreError) -> Self {
        let kind = match error.kind {
            ConfigStoreErrorKind::InvalidConfiguration => ManagementErrorKind::InvalidConfiguration,
            ConfigStoreErrorKind::Unreadable => ManagementErrorKind::UnreadableConfiguration,
            ConfigStoreErrorKind::VersionConflict => ManagementErrorKind::VersionConflict,
            ConfigStoreErrorKind::Busy => ManagementErrorKind::Busy,
            ConfigStoreErrorKind::WriteProtected => ManagementErrorKind::WriteProtected,
            ConfigStoreErrorKind::CredentialStorage => ManagementErrorKind::CredentialStorage,
            ConfigStoreErrorKind::WriteFailed => ManagementErrorKind::ConfigurationWrite,
            ConfigStoreErrorKind::BackupUnavailable => ManagementErrorKind::BackupUnavailable,
        };
        Self::failure(kind, error.message())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelChoice {
    pub profile: String,
    pub version: ConfigVersion,
    pub reasoning: clew::ReasoningPolicy,
    pub new_thread: bool,
}

pub(crate) struct ServiceEdit {
    pub expected_version: ConfigVersion,
    pub id: Option<String>,
    pub service: ServiceSettings,
    pub secret: Option<String>,
    pub confirm_shared: bool,
}
struct ModelEdit {
    pub expected_version: ConfigVersion,
    pub profile_id: Option<String>,
    pub service_id: Option<String>,
    pub profile: ProfileSettings,
    pub service: ServiceSettings,
    pub secret: Option<String>,
    pub confirm_shared: bool,
}

pub(crate) const DEFAULT_CONTEXT_TOKENS: u64 = 262_144;
pub(crate) const DEFAULT_OUTPUT_TOKENS: u64 = 32768;
pub(crate) struct ProviderEdit {
    pub service: ServiceEdit,
    pub model: Option<(Option<String>, ProfileSettings)>,
}
#[derive(Clone)]
pub(crate) struct DraftProbeView {
    pub revision: u64,
    pub running: bool,
    pub result: Option<clew::i18n::Text>,
}
pub(crate) enum Command {
    Siwc(crate::siwc_management::AccountCommand),
    SaveProvider(Box<ProviderEdit>),
    ProbeProvider {
        edit: Box<ProviderEdit>,
        revision: u64,
    },
    DiscoverService(String),
    CancelDiscovery(String),
    UseAutomaticBudget(String),
    DisconnectService {
        service: String,
    },
    SetServiceVisibility {
        service: String,
        visible: bool,
    },
    Reload,
    Restore,
    OpenConfig,
    CreateEmpty,
    CancelActivity,
}

pub(crate) enum Effect {
    SiwcBound(String),
    Saved,
    Reloaded,
    Opened,
    ProviderSaved,
}

#[derive(Clone)]
pub(crate) struct ModelRow {
    pub id: String,
    pub visible: bool,
    pub label: String,
    pub service_label: String,
    pub service_id: String,
    pub uses_chatgpt_plan: bool,
    pub directory_order: Option<usize>,
    pub membership_origin: Option<crate::model_facts::EvidenceOrigin>,
    pub protocol: String,
    pub working_reasoning: clew::ReasoningPolicy,
    pub reasoning_available: bool,
    pub identity: String,
    pub current: bool,
    pub unavailable: Option<Text>,
    pub metadata: crate::model_metadata::ModelMetadata,
    pub capacity: crate::model_budget::CapacityFacts,
    pub field_issues: Vec<crate::model_catalog::FieldIssue>,
    pub pending_update: bool,
}

#[derive(Clone)]
pub(crate) struct View {
    pub siwc: crate::siwc_management::AccountView,
    pub version: ConfigVersion,
    pub path: PathBuf,
    pub document: Option<ConfigFile>,
    pub rows: Vec<ModelRow>,
    pub file_error: Option<Text>,
    pub write_error: Option<Text>,
    pub current_presentation: Option<crate::app_config::ModelPresentation>,
    pub current_invalid: bool,
    pub session_error: Option<Text>,
    pub restart_required: bool,
    pub draft_probe: Option<DraftProbeView>,
    pub capabilities: BTreeMap<String, CapabilityView>,
    pub catalogs: BTreeMap<String, crate::model_catalog::CatalogView>,
    pub memory_notice: Option<Text>,
}

struct DraftProbeJob {
    span: tracing::Span,
    auth_service: ServiceSettings,
    auth: clew::ModelAuth,
    draft_secret: bool,
    saved_service: Option<(String, ServiceSettings)>,
    revision: u64,
    cancellation: TurnCancellation,
    receiver: tokio::sync::oneshot::Receiver<Result<clew::i18n::Text, clew::i18n::Text>>,
}
struct CatalogJob {
    span: tracing::Span,
    populate: bool,
    service: String,
    version: ConfigVersion,
    scope: crate::model_catalog::CatalogScope,
    cancellation: TurnCancellation,
    receiver: tokio::sync::oneshot::Receiver<
        Result<Vec<crate::model_catalog::CatalogModel>, crate::access_diagnostics::RequestFailure>,
    >,
}
pub(crate) struct ModelManagement {
    accounts: crate::siwc_management::Accounts,
    account_registration: Option<String>,
    desktop: bool,
    store: ConfigStore,
    snapshot: ConfigSnapshot,
    accepted: Option<ConfigFile>,
    file_error: Option<Text>,
    memory: crate::model_memory::ModelMemory,
    memory_bytes: Option<Vec<u8>>,
    cache_bytes: Option<Vec<u8>>,
    memory_notice: Option<Text>,
    catalog_errors: BTreeMap<String, crate::access_diagnostics::RequestFailure>,
    silent_catalog_services: std::collections::HashSet<String>,
    catalog_job: Option<CatalogJob>,
    background_catalogs: Vec<CatalogJob>,
    draft_probe: Option<DraftProbeView>,
    draft_probe_job: Option<DraftProbeJob>,
    current_id: Option<String>, // Projection only. The composition root publishes accepted changes.
    current_model: Option<ResolvedModel>,
    current_ready: bool,
    session_error: Option<Text>,
    debug_compact: bool,
    startup_tool_settings: (Option<usize>, Option<usize>),
    pending_memory_cleanup: BTreeMap<String, Vec<String>>,
}

pub(crate) fn desktop_working_model(model: &ResolvedModel) -> serde_json::Value {
    // A display projection only: no auth, endpoint, scope digests, or config dump.
    let mut value = serde_json::json!({
        "profile": model.profile_name,
        "model": model.model,
        "name": model.display_name,
        "reasoning": model.reasoning,
    });
    if model.allows_user_images() {
        let field = if model.image_capability_prepared() {
            "userImages"
        } else {
            "userImagesPending"
        };
        value[field] = serde_json::Value::Bool(true);
    }
    value
}

// A configuration preference must not prepare an ADC session or read tokens.
// Dynamic identities are scoped by their explicit service settings instead.
fn preference_auth(
    model: &ResolvedModel,
    credentials: &impl CredentialStore,
) -> Result<clew::ModelAuth, Text> {
    let service = model.access_settings().0;
    match service.auth {
        Authentication::SiwcAccount { .. } | Authentication::GoogleAdc => Ok(clew::ModelAuth::None),
        _ => service.resolve_auth_text(credentials),
    }
}

impl ModelManagement {
    pub fn new(store: ConfigStore, snapshot: ConfigSnapshot) -> Self {
        Self::with_desktop(store, snapshot, false)
    }

    /// Scoped API-key operations only: no account discovery or account polling.
    pub(crate) fn new_desktop(store: ConfigStore, snapshot: ConfigSnapshot) -> Self {
        Self::with_desktop(store, snapshot, true)
    }

    fn with_desktop(store: ConfigStore, snapshot: ConfigSnapshot, desktop: bool) -> Self {
        crate::models_dev::load_persisted_cache(store.path());
        let accepted = snapshot.document.as_ref().ok().cloned();
        let file_error = snapshot.document.as_ref().err().cloned();
        let startup_tool_settings = accepted
            .as_ref()
            .and_then(|document| AppConfig::from_document_text(document).ok())
            .map_or((None, None), |config| {
                (config.parallel_tools(), config.execution_capacity())
            });
        let (memory_bytes, mut memory_notice) = match store.load_model_state() {
            Ok(bytes) => (bytes, None),
            Err(error) => (None, Some(Text::from(error))),
        };
        let restored = memory_bytes
            .as_deref()
            .map(crate::model_memory::ModelMemory::decode)
            .transpose();
        let state_available = matches!(&restored, Ok(Some(_)));
        let mut memory = match restored {
            Ok(Some(memory)) => memory,
            Ok(None) => crate::model_memory::ModelMemory::empty().unwrap_or_else(|_| {
                memory_notice = Some(messages::management_memory_init().into());
                crate::model_memory::ModelMemory::unavailable()
            }),
            Err(_) => {
                memory_notice = Some(messages::management_memory_invalid().into());
                crate::model_memory::ModelMemory::empty()
                    .unwrap_or_else(|_| crate::model_memory::ModelMemory::unavailable())
            }
        };
        let cache_bytes = match store.load_model_cache() {
            Ok(bytes) => bytes,
            Err(error) => {
                memory_notice = Some(error);
                None
            }
        };
        if let Some(bytes) = &cache_bytes {
            if state_available && memory.restore_cache(bytes).is_err() {
                memory_notice = Some(messages::management_memory_invalid().into());
            }
        }
        Self {
            accounts: if desktop {
                crate::siwc_management::Accounts::new_unobserved(
                    crate::siwc_management::accounts_root(store.path()),
                )
            } else {
                crate::siwc_management::Accounts::new(crate::siwc_management::accounts_root(
                    store.path(),
                ))
            },
            account_registration: None,
            desktop,
            store,
            snapshot,
            accepted,
            file_error,
            memory,
            memory_bytes,
            cache_bytes,
            memory_notice,
            catalog_errors: BTreeMap::new(),
            silent_catalog_services: std::collections::HashSet::new(),
            catalog_job: None,
            background_catalogs: Vec::new(),
            draft_probe: None,
            draft_probe_job: None,
            current_id: None,
            current_model: None,
            current_ready: false,
            session_error: None,
            debug_compact: false,
            startup_tool_settings,
            pending_memory_cleanup: BTreeMap::new(),
        }
    }

    fn persist_memory(&mut self) {
        let result = self.memory.encode().and_then(|bytes| {
            self.store
                .save_model_state(&self.snapshot, self.memory_bytes.as_deref(), &bytes)?;
            self.memory_bytes = Some(bytes);
            Ok(())
        });
        if result.is_err() {
            tracing::warn!(event = "model_memory_save_failed", reason = "cache_commit");
        }
        self.memory_notice = result
            .err()
            .map(|_| messages::management_memory_unsaved().into());
    }

    fn persist_cache(&mut self) {
        // A newly generated salt must reach the state file before its catalog scopes.
        // An unchanged state does not participate in an independent cache update.
        if self.memory.encode().ok().as_deref() != self.memory_bytes.as_deref()
            || self.memory_bytes.is_none()
        {
            self.persist_memory();
            if self.memory_notice.is_some() {
                return;
            }
        }
        let result = self.memory.encode_cache().and_then(|bytes| {
            self.store
                .save_model_cache(&self.snapshot, self.cache_bytes.as_deref(), &bytes)?;
            self.cache_bytes = Some(bytes);
            Ok(())
        });
        self.memory_notice = result
            .err()
            .map(|_| messages::management_memory_unsaved().into());
    }

    /// Consume an already committed refresh from another process at a
    /// selection/refresh boundary, without restarting or re-owning preferences.
    fn reload_committed_catalogs(&mut self) {
        let Some(state) = self
            .store
            .load_model_state()
            .ok()
            .flatten()
            .and_then(|bytes| crate::model_memory::ModelMemory::decode(&bytes).ok())
        else {
            return;
        };
        if !self.memory.matches_catalog_scope_owner(&state) {
            return;
        }
        if let Ok(bytes) = self.store.load_model_cache()
            && bytes != self.cache_bytes
        {
            match bytes.as_deref() {
                None => self.memory.catalogs.clear(),
                Some(content) if self.memory.restore_cache(content).is_ok() => {}
                Some(_) => return, // Keep the previous accepted cache on a malformed read.
            }
            self.cache_bytes = bytes;
        }
    }

    pub fn poll(&mut self) -> bool {
        let version = self.snapshot.version();
        let error = self.file_error.clone();
        let _ = self.reload_file();
        if version != self.snapshot.version() || error != self.file_error {
            let operation = clew::logging::new_operation_id();
            if self.file_error.is_some() {
                tracing::warn!(
                    event = "configuration_external_change",
                    operation_id = operation.as_str(),
                    result = "unavailable"
                );
            } else {
                tracing::info!(
                    event = "configuration_external_change",
                    operation_id = operation.as_str(),
                    result = "accepted"
                );
            }
        }
        let completed = self.collect_draft_probe()
            | self.collect_catalog()
            | (!self.desktop && self.collect_accounts());
        completed || version != self.snapshot.version() || error != self.file_error
    }

    pub fn execute(&mut self, command: Command) -> Result<Effect, ManagementError> {
        self.execute_with_credentials(command, &SystemCredentials)
    }

    pub fn execute_at(
        &mut self,
        command: Command,
        expected: &ConfigVersion,
    ) -> Result<Effect, ManagementError> {
        if matches!(
            command,
            Command::ProbeProvider { .. } | Command::DiscoverService(_)
        ) {
            self.poll();
        }
        if !matches!(
            command,
            Command::Reload
                | Command::OpenConfig
                | Command::CancelActivity
                | Command::CancelDiscovery(_)
                | Command::Siwc(
                    crate::siwc_management::AccountCommand::Cancel
                        | crate::siwc_management::AccountCommand::ManageUsage
                        | crate::siwc_management::AccountCommand::Refresh
                        | crate::siwc_management::AccountCommand::AcknowledgeUsage
                        | crate::siwc_management::AccountCommand::OpenLoginUrl
                )
        ) && &self.snapshot.version() != expected
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::VersionConflict,
                messages::management_conflict_draft(),
            ));
        }
        self.execute(command)
    }

    fn execute_with_credentials(
        &mut self,
        command: Command,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, ManagementError> {
        let operation = clew::logging::new_operation_id();
        let command_name = match &command {
            Command::Siwc(_) => "account",
            Command::SaveProvider(_) => "save_provider",
            Command::ProbeProvider { .. } => "probe_provider",
            Command::DiscoverService(_) => "discover_service",
            Command::UseAutomaticBudget(_) => "use_automatic_budget",
            Command::DisconnectService { .. } => "disconnect_service",
            Command::SetServiceVisibility { .. } => "set_service_visibility",
            Command::CancelActivity => "cancel_activity",
            Command::CancelDiscovery(_) => "cancel_discovery",
            Command::Reload => "reload",
            Command::Restore => "restore",
            Command::CreateEmpty => "create_empty",
            Command::OpenConfig => "open_config",
        };
        let _span = tracing::info_span!(
            "model_management",
            operation_id = operation.as_str(),
            command = command_name
        )
        .entered();
        tracing::info!(event = "management_command_started");
        let result = self.execute_inner(command, credentials);
        match &result {
            Ok(_) => tracing::info!(event = "management_command_finished", result = "accepted"),
            Err(error) => tracing::warn!(
                event = "management_command_finished",
                result = "rejected",
                reason = management_error_code(error.kind())
            ),
        }
        result
    }

    fn execute_inner(
        &mut self,
        command: Command,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, ManagementError> {
        match command {
            Command::DisconnectService { service } => self.remove_service_configuration(&service),
            Command::SetServiceVisibility { service, visible } => {
                let mut document = self.lifecycle_document()?;
                let target = document.models.services.get_mut(&service).ok_or_else(|| {
                    ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_service_removed(),
                    )
                })?;
                if target.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_siwc_form(),
                    ));
                }
                target.visible = visible;
                let saved = self.store.save(&self.snapshot, &document)?;
                self.accept(saved);
                Ok(Effect::Saved)
            }
            Command::Siwc(command) => self.execute_siwc(command, credentials),
            Command::SaveProvider(edit) => {
                if edit.service.service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_siwc_form(),
                    ));
                }
                if self.draft_probe_job.as_ref().is_some_and(|job| {
                    job.saved_service.as_ref().map(|(id, _)| id) == edit.service.id.as_ref()
                }) {
                    self.cancel_draft_probe();
                }
                self.validate_provider_target(&edit)?;
                let ProviderEdit { service, model } = *edit;
                if let Some((profile_id, profile)) = model {
                    self.save_model(
                        ModelEdit {
                            expected_version: service.expected_version,
                            profile_id,
                            service_id: service.id,
                            profile,
                            service: service.service,
                            secret: service.secret,
                            confirm_shared: service.confirm_shared,
                        },
                        credentials,
                    )?;
                } else {
                    let fixed_sdk = service.service.backend.provider().is_some()
                        || service.service.backend.is_google();
                    let id = self.save_service(service, credentials)?;
                    // Fixed SDKs retain their existing background discovery.
                    // A custom service can be saved without a model or a request.
                    if fixed_sdk {
                        self.silent_catalog_services.remove(&id);
                        if let Err(error) = self.start_background_catalog(&id, credentials) {
                            self.catalog_errors.insert(id, error.into());
                        }
                    }
                }
                Ok(Effect::ProviderSaved)
            }
            Command::ProbeProvider { edit, revision } => {
                if edit.service.service.backend.is_google() {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "Use a normal request for Google native models; saving does not run a generation probe",
                    ));
                }
                if edit.service.service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_siwc_probe(),
                    ));
                }
                self.reload_file()?;
                self.validate_provider_target(&edit)?;
                if edit.service.expected_version != self.snapshot.version() {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::VersionConflict,
                        messages::management_probe_conflict(),
                    ));
                }
                let (mut document, profile_id) = self.provider_draft_document(&edit)?;
                let service_id = document.models.profiles[&profile_id].service.clone();
                let draft_credentials = DraftCredentials {
                    credentials,
                    secret: edit.service.secret.as_deref(),
                };
                if edit.service.secret.is_some() {
                    document.models.services.get_mut(&service_id).unwrap().auth =
                        Authentication::LocalCredential {
                            reference: "draft-probe".to_owned(),
                        };
                }
                let model = AppConfig::from_document_text(&document)
                    .map_err(|error| {
                        ManagementError::failure(ManagementErrorKind::InvalidConfiguration, error)
                    })?
                    .resolve_model_text(Some(&profile_id))
                    .map(|model| model.with_config_source(self.store.path()))
                    .map_err(|error| {
                        ManagementError::failure(ManagementErrorKind::InvalidConfiguration, error)
                    })?;
                let auth_service = document.models.services[&service_id].clone();
                self.guard_account_access(&model).map_err(|message| {
                    ManagementError::failure(ManagementErrorKind::WriteProtected, message)
                })?;
                let snapshot = ModelSnapshot::prepare_with_credentials(model, &draft_credentials)
                    .map_err(|error| {
                    ManagementError::failure(ManagementErrorKind::CredentialPreparation, error)
                })?;
                let auth = snapshot.config.catalog_target().1.clone();
                self.cancel_draft_probe();
                let cancellation = TurnCancellation::new();
                let token = cancellation.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(
                    async move {
                        tracing::info!(event = "probe_started");
                        let result =
                            crate::model_probe::run(snapshot, ProbeKind::Text, token).await;
                        tracing::info!(
                            event = "probe_finished",
                            result = if result.is_ok() {
                                "completed"
                            } else {
                                "failed"
                            }
                        );
                        if sender.send(result).is_err() {
                            tracing::info!(
                                event = "probe_result_discarded",
                                reason = "receiver_closed"
                            );
                        }
                    }
                    .in_current_span(),
                );
                self.draft_probe_job = Some(DraftProbeJob {
                    span: tracing::Span::current(),
                    auth_service,
                    auth,
                    draft_secret: edit.service.secret.is_some(),
                    saved_service: edit.service.id.as_ref().and_then(|id| {
                        self.accepted
                            .as_ref()?
                            .models
                            .services
                            .get(id)
                            .cloned()
                            .map(|service| (id.clone(), service))
                    }),
                    revision,
                    cancellation,
                    receiver,
                });
                self.draft_probe = Some(DraftProbeView {
                    revision,
                    running: true,
                    result: None,
                });
                Ok(Effect::Opened)
            }
            Command::UseAutomaticBudget(id) => {
                let mut document = self.document().map_err(|message| {
                    ManagementError::failure(ManagementErrorKind::InvalidConfiguration, message)
                })?;
                let profile = document.models.profiles.get(&id).ok_or_else(|| {
                    ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_model_removed(),
                    )
                })?;
                let service = &document.models.services[&profile.service];
                if service.backend.is_custom() {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_automatic_budget_sdk(),
                    ));
                }
                let scope = crate::model_catalog::CatalogScope::of_at(
                    service,
                    credentials,
                    crate::siwc_management::accounts_root(self.store.path()),
                )
                .map_err(|message| {
                    ManagementError::failure(ManagementErrorKind::CredentialPreparation, message)
                })?;
                let scope = self
                    .memory
                    .catalog_scope(self.store.path(), &profile.service, &scope);
                let actual = self
                    .memory
                    .catalogs
                    .get(&profile.service)
                    .filter(|record| record.scope == scope)
                    .and_then(|record| {
                        record.models.iter().find(|model| model.id == profile.model)
                    });
                let facts = crate::model_budget::capacity(service, &profile.model, actual);
                let scope = format!("{scope}/{}", profile.model);
                let profile = document.models.profiles.get_mut(&id).unwrap();
                if profile.context_mode != crate::app_config::BudgetMode::Auto {
                    profile.automatic_context_scope = None;
                }
                profile.context_mode = crate::app_config::BudgetMode::Auto;
                profile.compact_threshold_mode = crate::app_config::BudgetMode::Auto;
                crate::model_budget::synchronize(profile, &facts, &scope).map_err(|message| {
                    ManagementError::failure(ManagementErrorKind::InvalidConfiguration, message)
                })?;
                self.save_document(&document).map_err(|message| {
                    ManagementError::failure(ManagementErrorKind::ConfigurationWrite, message)
                })?;
                // The budget scope uses the access-memory salt. Persist it even
                // when adoption used official facts before the first catalog fetch.
                self.persist_memory();
                Ok(Effect::Saved)
            }
            Command::DiscoverService(id) => {
                self.poll();
                if self.file_error.is_some() {
                    self.reload_file()?;
                }
                if self
                    .catalog_job
                    .as_ref()
                    .is_some_and(|job| job.service == id)
                    || self.background_catalogs.iter().any(|job| job.service == id)
                {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::Busy,
                        messages::management_activity_busy(),
                    ));
                }
                let document = self.document().map_err(|error| {
                    ManagementError::failure(ManagementErrorKind::InvalidConfiguration, error)
                })?;
                let service = document.models.services.get(&id).ok_or_else(|| {
                    ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_service_removed(),
                    )
                })?;
                if service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    self.store.ensure_writable()?;
                }
                let mut scope = crate::model_catalog::CatalogScope::of_at(
                    service,
                    credentials,
                    crate::siwc_management::accounts_root(self.store.path()),
                )
                .map_err(|_| {
                    ManagementError::failure(
                        ManagementErrorKind::CredentialPreparation,
                        messages::management_catalog_prepare(),
                    )
                })?;
                scope.protocol = document.models.native_catalog_protocol(&id);
                let cancellation = TurnCancellation::new();
                let token = cancellation.clone();
                let captured = scope.clone();
                let desktop = self.desktop;
                let store = self.store.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(
                    async move {
                        let result =
                            crate::model_catalog::fetch_managed(captured, token, desktop, store)
                                .await;
                        if sender.send(result).is_err() {
                            tracing::info!(
                                event = "catalog_result_discarded",
                                reason = "receiver_closed"
                            );
                        }
                    }
                    .in_current_span(),
                );
                self.silent_catalog_services.remove(&id);
                let job = CatalogJob {
                    span: tracing::Span::current(),
                    populate: !service.backend.is_custom(),
                    service: id,
                    version: self.snapshot.version(),
                    scope,
                    cancellation,
                    receiver,
                };
                if self.catalog_job.is_none() {
                    self.catalog_job = Some(job);
                } else {
                    self.background_catalogs.push(job);
                }
                Ok(Effect::Opened)
            }
            Command::CancelDiscovery(service) => {
                for job in self
                    .background_catalogs
                    .iter()
                    .filter(|job| job.service == service)
                {
                    job.cancellation.cancel();
                }
                if let Some(job) = &self.catalog_job
                    && job.service == service
                {
                    job.cancellation.cancel();
                }
                Ok(Effect::Opened)
            }
            Command::CancelActivity => {
                self.accounts.cancel();
                self.account_registration = None;
                self.cancel_draft_probe();
                for job in &self.background_catalogs {
                    job.cancellation.cancel();
                }
                if let Some(job) = &self.catalog_job {
                    job.cancellation.cancel();
                }
                Ok(Effect::Opened)
            }
            Command::Reload => {
                self.reload_file()?;
                self.retry_memory_cleanup();
                Ok(Effect::Reloaded)
            }
            Command::Restore => {
                let saved = self.store.restore(&self.snapshot)?;
                self.accept(saved);
                Ok(Effect::Saved)
            }
            Command::CreateEmpty => {
                let saved = self.store.save(&self.snapshot, &ConfigFile::default())?;
                self.accept(saved);
                Ok(Effect::Saved)
            }
            Command::OpenConfig => {
                self.store.ensure_writable()?;
                #[cfg(windows)]
                let mut editor = std::process::Command::new("notepad.exe");
                #[cfg(target_os = "macos")]
                let mut editor = {
                    let mut command = std::process::Command::new("open");
                    command.arg("-e");
                    command
                };
                #[cfg(all(unix, not(target_os = "macos")))]
                let mut editor = std::process::Command::new("xdg-open");
                editor.arg(self.store.path()).spawn().map_err(|_| {
                    ManagementError::failure(
                        ManagementErrorKind::EditorUnavailable,
                        messages::management_editor(),
                    )
                })?;
                Ok(Effect::Opened)
            }
        }
    }
}

impl Drop for ModelManagement {
    fn drop(&mut self) {
        self.cancel_draft_probe();
        for job in &self.background_catalogs {
            job.cancellation.cancel();
        }
        if let Some(job) = &self.catalog_job {
            job.cancellation.cancel();
        }
    }
}

fn fresh_id<'a>(prefix: &str, ids: impl Iterator<Item = &'a String>) -> String {
    let ids = ids.collect::<Vec<_>>();
    loop {
        let id = crate::new_runtime_id(prefix);
        if !ids.contains(&&id) {
            return id;
        }
    }
}

#[cfg(test)]
mod tests;
