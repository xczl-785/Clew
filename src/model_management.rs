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
pub(crate) const DEFAULT_OUTPUT_TOKENS: u64 = 4096;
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
    revision: u64,
    version: ConfigVersion,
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
    account_version: Option<ConfigVersion>,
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
            account_version: None,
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

    pub fn config(&self) -> Result<AppConfig, Text> {
        AppConfig::from_document_text(
            self.accepted
                .as_ref()
                .ok_or_else(messages::management_config_not_ready)?,
        )
        .map_err(Into::into)
    }

    pub fn accounts_root(&self) -> std::path::PathBuf {
        crate::siwc_management::accounts_root(self.store.path())
    }

    pub fn selection(&self, explicit: Option<&str>) -> Result<Option<ResolvedModel>, Text> {
        if let Some(name) = explicit {
            return self.resolve_working(name).map(Some);
        }
        let Some(document) = &self.accepted else {
            return Ok(None);
        };
        if let Some(name) = document.models.default_profile.as_deref() {
            return self.resolve_working(name).map(Some);
        }
        let Some(last) = &self.memory.last_selection else {
            return Ok(None);
        };
        let Ok(model) = self.resolve(&last.profile) else {
            return Ok(None);
        };
        let Ok(auth) = preference_auth(&model, &SystemCredentials) else {
            return Ok(None);
        };
        if last.scope
            != self
                .memory
                .preference_scope(self.store.path(), &model, &auth, &model.reasoning)
        {
            return Ok(None);
        }
        self.resolve_working(&last.profile).map(Some)
    }

    pub fn resolve(&self, id: &str) -> Result<ResolvedModel, Text> {
        let model = self.configured_model(id)?;
        self.guard_account_access(&model)?;
        Ok(model)
    }

    // Metadata presentation is read-only; credential preparation is gated separately.
    fn configured_model(&self, id: &str) -> Result<ResolvedModel, Text> {
        self.config()?
            .resolve_model_text(Some(id))
            .map_err(Text::from)
            .map(|model| model.with_config_source(self.store.path()))
            .map(|model| apply_debug_model(model, self.debug_compact))
    }

    fn guard_account_access(&self, model: &ResolvedModel) -> Result<(), Text> {
        if model.backend() == crate::app_config::ServiceBackend::ChatgptSiwc {
            self.store
                .ensure_writable()
                .map_err(|error| error.message())?;
        }
        Ok(())
    }

    pub fn set_debug_compact(&mut self, enabled: bool) {
        self.debug_compact = enabled;
    }

    #[cfg(test)]
    pub fn set_current(&mut self, id: Option<String>) {
        self.current_id = id;
    }

    pub fn publish_current(
        &mut self,
        model: Option<&ResolvedModel>,
        ready: bool,
        session_error: Option<&Text>,
    ) {
        self.current_id = model.map(|model| model.profile_name.clone());
        self.current_model = model.cloned();
        self.current_ready = ready;
        self.session_error = session_error.cloned();
    }

    pub fn can_submit(&self) -> Result<(), Text> {
        if let Some(error) = &self.file_error {
            return Err(error.clone());
        }
        let id = self
            .current_id
            .as_deref()
            .ok_or_else(messages::management_no_model)?;
        if !self
            .accepted
            .as_ref()
            .is_some_and(|document| document.models.profiles.contains_key(id))
        {
            return Err(messages::management_current_removed().into());
        }
        let document = self.accepted.as_ref().unwrap();
        let profile = &document.models.profiles[id];
        let service = &document.models.services[&profile.service];
        if (service.backend.provider().is_some()
            || service.backend == crate::app_config::ServiceBackend::GeminiDeveloper)
            && matches!(service.auth, Authentication::None)
        {
            return Err(messages::config_sdk_key(&profile.service).into());
        }
        Ok(())
    }

    /// Translate an opaque desktop revision into the same candidate the TUI
    /// dispatches. A model-only pick keeps that profile's scoped working effort.
    pub(crate) fn desktop_model_choice(
        &mut self,
        profile: String,
        revision: &str,
        reasoning: Option<clew::ReasoningPolicy>,
    ) -> Result<ModelChoice, &'static str> {
        self.poll();
        self.reload_committed_catalogs();
        if self.snapshot.desktop_revision() != revision {
            return Err("version_conflict");
        }
        if !self
            .accepted
            .as_ref()
            .and_then(|doc| doc.models.profiles.get(&profile).map(|p| (doc, p)))
            .is_some_and(|(doc, p)| p.visible && doc.models.services[&p.service].visible)
        {
            return Err("invalid_profile");
        }
        let working = self
            .resolve_working(&profile)
            .map_err(|_| "model_unavailable")?;
        Ok(ModelChoice {
            profile,
            version: self.snapshot.version(),
            reasoning: reasoning.unwrap_or(working.reasoning),
            new_thread: false,
        })
    }

    pub(crate) fn model_memory_unsaved(&self) -> bool {
        self.memory_notice.is_some()
    }

    pub fn resolve_choice(&mut self, choice: &ModelChoice) -> Result<ResolvedModel, Text> {
        self.poll();
        self.reload_committed_catalogs();
        if self.snapshot.version() != choice.version {
            return Err(messages::management_choice_stale().into());
        }
        let document = self.document()?;
        let profile = document
            .models
            .profiles
            .get(&choice.profile)
            .ok_or_else(messages::management_choice_removed)?;
        let metadata = self.metadata(&choice.profile, &SystemCredentials);
        let service = &document.models.services[&profile.service];
        if let Some(error) = metadata.refusal_for(profile.effective_protocol_label(service)) {
            return Err(error.into());
        }
        // A working effort is not the file baseline. If these are conflated,
        // TurnModelSource sees a spurious file edit and discards the choice.
        AppConfig::from_document_text(&document)?
            .resolve_model_with_reasoning_text(&choice.profile, &choice.reasoning)
            .map_err(Text::from)
            .and_then(|model| {
                self.guard_account_access(&model).map_err(|error| error)?;
                Ok(model)
            })
            .map(|model| model.with_config_source(self.store.path()))
            .map(|model| apply_debug_model(model, self.debug_compact))
    }
    fn remembered_policy(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<clew::ReasoningPolicy> {
        let stored = self.memory.preferences.get(id)?;
        let model = self.resolve(id).ok()?;
        let auth = preference_auth(&model, credentials).ok()?;
        if stored.scope
            != self
                .memory
                .preference_scope(self.store.path(), &model, &auth, &model.reasoning)
        {
            return None;
        }
        let mut document = self.accepted.clone()?;
        document.models.profiles.get_mut(id)?.reasoning = stored.policy.clone();
        AppConfig::from_document_text(&document).ok()?;
        if let Some(effort) = stored.policy.effort() {
            let capability = self.capability(id, credentials);
            if !capability.levels.is_empty()
                && !capability.levels.iter().any(|level| level == effort)
            {
                return None;
            }
        }
        Some(stored.policy.clone())
    }
    fn resolve_working(&self, id: &str) -> Result<ResolvedModel, Text> {
        let mut model = self.resolve(id)?;
        if let Some(policy) = self.remembered_policy(id, &SystemCredentials) {
            model.reasoning = policy;
        }
        model.reasoning = self.working_policy(id, model.reasoning, &SystemCredentials);
        Ok(model)
    }
    fn working_policy(
        &self,
        id: &str,
        policy: clew::ReasoningPolicy,
        credentials: &impl CredentialStore,
    ) -> clew::ReasoningPolicy {
        let Some(document) = &self.accepted else {
            return policy;
        };
        let Some(profile) = document.models.profiles.get(id) else {
            return policy;
        };
        Self::working_policy_for(
            &document.models.services[&profile.service],
            policy,
            &self.capability(id, credentials),
        )
    }
    fn working_policy_for(
        service: &ServiceSettings,
        policy: clew::ReasoningPolicy,
        capability: &CapabilityView,
    ) -> clew::ReasoningPolicy {
        if service.backend == crate::app_config::ServiceBackend::OpenaiSdk
            && policy == clew::ReasoningPolicy::Off
        {
            if !capability.levels.is_empty()
                && !capability.levels.iter().any(|level| level == "none")
            {
                // Old API profiles were generated as Off even for models that cannot disable reasoning.
                // Repair only the working selection; retain the saved profile and its preference scope.
                return clew::ReasoningPolicy::ServiceDefault;
            }
        }
        policy
    }
    pub fn remember_selection(&mut self, snapshot: &ModelSnapshot) {
        let Some(configured_policy) = self
            .accepted
            .as_ref()
            .and_then(|document| document.models.profiles.get(&snapshot.model.profile_name))
            .map(|profile| &profile.reasoning)
        else {
            return;
        };
        let scope = self.memory.preference_scope(
            self.store.path(),
            &snapshot.model,
            snapshot.config.preference_auth(),
            configured_policy,
        );
        self.memory.last_selection = Some(crate::model_memory::LastSelection {
            profile: snapshot.model.profile_name.clone(),
            scope: scope.clone(),
        });
        self.memory.preferences.insert(
            snapshot.model.profile_name.clone(),
            crate::model_memory::Preference {
                scope,
                policy: snapshot.model.reasoning.clone(),
            },
        );
        self.persist_memory();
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

    fn reload_file(&mut self) -> Result<(), ManagementError> {
        let snapshot = match self.store.load_unobserved() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.file_error = Some(error.clone());
                self.snapshot = ConfigSnapshot::unreadable(error.clone());
                return Err(ManagementError::failure(
                    ManagementErrorKind::UnreadableConfiguration,
                    messages::management_unreadable_draft(),
                ));
            }
        };
        let error = snapshot.document.as_ref().err().cloned();
        if let Ok(document) = &snapshot.document {
            self.accepted = Some(document.clone());
        }
        self.snapshot = snapshot;
        self.file_error = error;
        if self.file_error.is_some() {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_invalid_draft(),
            ));
        }
        Ok(())
    }

    /// Unlike the full UI view, this does not resolve any service credentials.
    pub(crate) fn desktop_catalog_status(
        &self,
        service: &str,
    ) -> (bool, Option<&'static str>, Option<u64>) {
        (
            self.catalog_job
                .as_ref()
                .is_some_and(|job| job.service == service)
                || self
                    .background_catalogs
                    .iter()
                    .any(|job| job.service == service),
            self.catalog_errors.get(service).map(|error| error.code),
            self.memory
                .catalogs
                .get(service)
                .and_then(|catalog| catalog.updated_at_unix_seconds),
        )
    }

    pub(crate) fn accepted_catalog_models(
        &self,
        service: &str,
    ) -> Option<&[crate::model_catalog::CatalogModel]> {
        self.memory
            .catalogs
            .get(service)
            .map(|catalog| catalog.models.as_slice())
    }

    pub fn view(&self) -> View {
        self.view_with_credentials(&SystemCredentials)
    }

    fn service_unavailable(
        &self,
        service: &ServiceSettings,
        credentials: &impl CredentialStore,
    ) -> Option<Text> {
        match &service.auth {
            Authentication::SiwcAccount { registration } => {
                match self.accounts.status(registration) {
                    Some(clew::siwc_auth::ConnectionStatus::Ready) => None,
                    Some(status) => Some(
                        messages::management_account_status(
                            crate::siwc_management::status_messages(status).1,
                        )
                        .into(),
                    ),
                    None => Some(messages::management_account_checking().into()),
                }
            }
            Authentication::None
                if service.backend.provider().is_some()
                    || service.backend == crate::app_config::ServiceBackend::GeminiDeveloper =>
            {
                Some(messages::config_sdk_key(service.backend.label()).into())
            }
            Authentication::None | Authentication::GoogleAdc => None,
            Authentication::BearerEnv { variable } => std::env::var(variable)
                .ok()
                .filter(|key| !key.trim().is_empty())
                .is_none()
                .then(|| messages::management_environment_missing(variable).into()),
            Authentication::LocalCredential { reference } => match credentials.read(reference) {
                Ok(Some(key)) if !key.trim().is_empty() => None,
                Ok(_) => Some(messages::management_credential_missing().into()),
                Err(_) => Some(messages::management_credential_read().into()),
            },
        }
    }
    fn view_with_credentials(&self, credentials: &impl CredentialStore) -> View {
        let mut rows = Vec::new();
        let mut capabilities = BTreeMap::new();
        let mut access = BTreeMap::new();
        let reference = crate::models_dev::read_reference(self.store.path());
        if let Some(document) = &self.accepted {
            for (id, service) in &document.models.services {
                access.insert(
                    id.clone(),
                    (
                        self.service_unavailable(service, credentials),
                        self.catalog_for_service(id, credentials),
                    ),
                );
            }
        }
        if let Some(document) = &self.accepted {
            let service_labels = document.models.service_labels();
            for (id, profile) in &document.models.profiles {
                let service = &document.models.services[&profile.service];
                let (service_error, record) = &access[&profile.service];
                let actual = record.and_then(|record| {
                    record.models.iter().find(|model| model.id == profile.model)
                });
                let unavailable = service_error.clone();
                let evidence = crate::models_dev::lookup_from(
                    reference.as_ref(),
                    service.backend,
                    &profile.model,
                );
                let metadata = crate::model_metadata::project_with_reference(
                    service,
                    &profile.model,
                    actual,
                    evidence.as_ref(),
                );
                let effective_protocol = profile.effective_protocol_label(service);
                let unavailable = unavailable.or_else(|| metadata.refusal_for(effective_protocol));
                let capability = Self::capability_for_with_reference(
                    service,
                    profile,
                    actual,
                    reference.as_ref(),
                );
                let reasoning_available = if service.backend.is_google() {
                    capability.google_has_controls(profile.max_output_tokens)
                        || profile.reasoning != clew::ReasoningPolicy::ServiceDefault
                        || self.current_model.as_ref().is_some_and(|current| {
                            current.profile_name == *id
                                && current.reasoning != clew::ReasoningPolicy::ServiceDefault
                        })
                } else {
                    (capability.available
                        || (matches!(
                            service.backend,
                            crate::app_config::ServiceBackend::OpenaiSdk
                                | crate::app_config::ServiceBackend::OpencodeGo
                        ) && metadata.thinking.state
                            == crate::model_metadata::Support::Unknown))
                        && (effective_protocol == "chat_completions"
                            || (effective_protocol == "responses" && service.backend.is_custom())
                            || matches!(
                                service.backend,
                                crate::app_config::ServiceBackend::ChatgptSiwc
                                    | crate::app_config::ServiceBackend::OpenaiSdk
                                    | crate::app_config::ServiceBackend::DeepseekSdk
                                    | crate::app_config::ServiceBackend::MimoApiSdk
                                    | crate::app_config::ServiceBackend::MimoTokenPlanSdk
                                    | crate::app_config::ServiceBackend::OpencodeGo
                                    | crate::app_config::ServiceBackend::KimiSdk
                            ))
                };
                let policy = self
                    .remembered_policy(id, credentials)
                    .unwrap_or_else(|| profile.reasoning.clone());
                let working_reasoning = Self::working_policy_for(service, policy, &capability);
                capabilities.insert(id.clone(), capability);
                rows.push(ModelRow {
                    membership_origin: actual.and_then(|model| {
                        if crate::model_catalog::vertex_catalog::is_public_key_catalog(service) {
                            Some(crate::model_catalog::vertex_catalog::membership_reference())
                        } else {
                            model.membership_origin.clone()
                        }
                    }),
                    field_issues: crate::model_metadata::field_issues(
                        service,
                        &profile.model,
                        actual,
                    ),
                    capacity: crate::model_budget::capacity(service, &profile.model, actual),
                    id: id.clone(),
                    visible: profile.visible && service.visible,
                    label: profile.label(id).to_owned(),
                    service_label: service_labels[profile.service.as_str()].clone(),
                    service_id: profile.service.clone(),
                    uses_chatgpt_plan: service.backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc,
                    directory_order: if service.backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc
                    {
                        actual.and_then(|model| {
                            self.memory
                                .catalogs
                                .get(&profile.service)?
                                .models
                                .iter()
                                .position(|candidate| candidate.id == model.id)
                        })
                    } else {
                        None
                    },
                    protocol: effective_protocol.to_owned(),
                    working_reasoning,
                    reasoning_available,
                    identity: format!(
                        "{} · {} · {} [{}]",
                        service.display_name.as_deref().unwrap_or(&profile.service),
                        profile.model,
                        effective_protocol,
                        service.backend.label()
                    ),
                    current: self.current_id.as_ref() == Some(id),
                    unavailable,
                    metadata,
                    pending_update: false,
                });
            }
        }

        let mut catalogs = BTreeMap::new();
        if let Some(document) = &self.accepted {
            for id in document.models.services.keys() {
                catalogs.insert(
                    id.clone(),
                    crate::model_catalog::CatalogView {
                        candidates: document.models.services[id]
                            .backend
                            .is_custom()
                            .then(|| access[id].1)
                            .flatten()
                            .map(|catalog| {
                                catalog
                                    .models
                                    .iter()
                                    .map(|model| (model.id.clone(), model.label.clone()))
                                    .collect()
                            }),
                        insufficient_models: access[id].1.map_or(0, |record| {
                            record
                                .models
                                .iter()
                                .filter(|model| model.context == Some(1))
                                .count()
                        }),
                        updated_at_unix_seconds: access[id]
                            .1
                            .and_then(|record| record.updated_at_unix_seconds),
                        error: self.catalog_errors.get(id).map(|error| error.text.clone()),
                        loading: self
                            .catalog_job
                            .as_ref()
                            .is_some_and(|job| job.service == *id)
                            || self
                                .background_catalogs
                                .iter()
                                .any(|job| job.service == *id),
                    },
                );
            }
        }
        View {
            siwc: self.bound_account_view(),
            capabilities,
            catalogs,
            draft_probe: self.draft_probe.clone(),
            memory_notice: self.memory_notice.clone(),
            version: self.snapshot.version(),
            path: self.store.path().to_owned(),
            document: self.accepted.clone(),
            rows,
            file_error: self.file_error.clone(),
            write_error: self
                .store
                .ensure_writable()
                .err()
                .map(|error| error.message().into()),
            current_presentation: self.current_model.as_ref().map(|model| {
                let mut presentation = model.presentation();
                if let Some(display) = self
                    .accepted
                    .as_ref()
                    .and_then(|document| document.models.profiles.get(&model.profile_name))
                    .and_then(|profile| profile.display_name.as_ref())
                {
                    presentation.name = display.clone();
                }
                presentation
            }),
            current_invalid: self.current_id.is_some() && self.can_submit().is_err(),
            session_error: self.session_error.clone(),
            restart_required: self.config().is_ok_and(|config| {
                (config.parallel_tools(), config.execution_capacity()) != self.startup_tool_settings
            }),
        }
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
                self.cancel_draft_probe();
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
                    .map_err(|_| {
                        ManagementError::failure(
                            ManagementErrorKind::InvalidConfiguration,
                            messages::management_invalid_fields(),
                        )
                    })?
                    .resolve_model_text(Some(&profile_id))
                    .map(|model| model.with_config_source(self.store.path()))
                    .map_err(|_| {
                        ManagementError::failure(
                            ManagementErrorKind::InvalidConfiguration,
                            messages::management_invalid_model(),
                        )
                    })?;
                let auth_service = document.models.services[&service_id].clone();
                self.guard_account_access(&model).map_err(|message| {
                    ManagementError::failure(ManagementErrorKind::WriteProtected, message)
                })?;
                let snapshot = ModelSnapshot::prepare_with_credentials(model, &draft_credentials)
                    .map_err(|_| {
                    ManagementError::failure(
                        ManagementErrorKind::CredentialPreparation,
                        messages::management_probe_prepare(),
                    )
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
                    revision,
                    version: self.snapshot.version(),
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
                if self.catalog_job.is_some()
                    || self.background_catalogs.iter().any(|job| job.service == id)
                {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::Busy,
                        messages::management_activity_busy(),
                    ));
                }
                let document = self.document().map_err(|_| {
                    ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        messages::management_file_invalid(),
                    )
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
                self.catalog_job = Some(CatalogJob {
                    span: tracing::Span::current(),
                    populate: !service.backend.is_custom(),
                    service: id,
                    version: self.snapshot.version(),
                    scope,
                    cancellation,
                    receiver,
                });
                Ok(Effect::Opened)
            }
            Command::CancelDiscovery(service) => {
                if let Some(job) = &self.catalog_job
                    && job.service == service
                {
                    job.cancellation.cancel();
                }
                Ok(Effect::Opened)
            }
            Command::CancelActivity => {
                self.accounts.cancel();
                self.account_version = None;
                self.cancel_draft_probe();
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

    fn lifecycle_document(&self) -> Result<ConfigFile, ManagementError> {
        if let Some(error) = &self.file_error {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                error.clone(),
            ));
        }
        self.document().map_err(|error| {
            ManagementError::failure(ManagementErrorKind::InvalidConfiguration, error)
        })
    }

    fn cancel_service_jobs(&mut self, service: &str) {
        self.cancel_draft_probe();
        if self
            .catalog_job
            .as_ref()
            .is_some_and(|job| job.service == service)
        {
            self.catalog_job.take().unwrap().cancellation.cancel();
        }
        self.background_catalogs.retain(|job| {
            if job.service == service {
                job.cancellation.cancel();
                false
            } else {
                true
            }
        });
        self.catalog_errors.remove(service);
    }

    fn remove_service_configuration(&mut self, service: &str) -> Result<Effect, ManagementError> {
        let mut document = self.lifecycle_document()?;
        if !document.models.services.contains_key(service) {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_service_removed(),
            ));
        }
        let profiles = document
            .models
            .profiles
            .iter()
            .filter(|(_, profile)| profile.service == service)
            .map(|(id, _)| id.clone())
            .collect::<Vec<_>>();
        document.models.services.remove(service);
        document
            .models
            .profiles
            .retain(|id, _| !profiles.contains(id));
        if document
            .models
            .default_profile
            .as_ref()
            .is_some_and(|id| profiles.contains(id))
        {
            document.models.default_profile = None;
        }
        let saved = self.store.save(&self.snapshot, &document)?;
        self.accept(saved);
        self.cancel_service_jobs(service);
        self.pending_memory_cleanup
            .insert(service.to_owned(), profiles);
        self.retry_memory_cleanup();
        Ok(Effect::Saved)
    }

    pub(crate) fn service_cleanup_pending(&self) -> bool {
        !self.pending_memory_cleanup.is_empty()
    }

    fn retry_memory_cleanup(&mut self) {
        if self.pending_memory_cleanup.is_empty() {
            return;
        }
        let state_result = (|| -> Result<(), Text> {
            let bytes = self.store.load_model_state()?;
            if let Some(bytes) = &bytes {
                if let Ok(mut latest) = crate::model_memory::ModelMemory::decode(bytes) {
                    std::mem::swap(&mut latest.catalogs, &mut self.memory.catalogs);
                    self.memory = latest;
                }
            }
            for profiles in self.pending_memory_cleanup.values() {
                self.memory
                    .preferences
                    .retain(|id, _| !profiles.contains(id));
                if self
                    .memory
                    .last_selection
                    .as_ref()
                    .is_some_and(|last| profiles.contains(&last.profile))
                {
                    self.memory.last_selection = None;
                }
            }
            let updated = self.memory.encode().map_err(Text::from)?;
            self.store
                .save_model_state(&self.snapshot, bytes.as_deref(), &updated)?;
            self.memory_bytes = Some(updated);
            Ok(())
        })();
        let cache_result = (|| -> Result<(), Text> {
            let bytes = self.store.load_model_cache()?;
            if let Some(bytes) = &bytes {
                if self.memory.restore_cache(bytes).is_err() {
                    self.memory.catalogs.clear();
                }
            }
            for service in self.pending_memory_cleanup.keys() {
                self.memory.catalogs.remove(service);
            }
            let updated = self.memory.encode_cache().map_err(Text::from)?;
            self.store
                .save_model_cache(&self.snapshot, bytes.as_deref(), &updated)?;
            self.cache_bytes = Some(updated);
            Ok(())
        })();
        if state_result.is_ok() && cache_result.is_ok() {
            self.pending_memory_cleanup.clear();
        }
        self.memory_notice = if state_result.is_err() || cache_result.is_err() {
            Some(messages::management_memory_unsaved().into())
        } else {
            None
        };
    }

    fn save_service(
        &mut self,
        edit: ServiceEdit,
        credentials: &impl CredentialStore,
    ) -> Result<String, ManagementError> {
        if edit.expected_version != self.snapshot.version() {
            return Err(ManagementError::failure(
                ManagementErrorKind::VersionConflict,
                messages::management_service_conflict(),
            ));
        }
        if edit.secret.is_some()
            && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_key_local(),
            ));
        }
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_file_invalid(),
            )
        })?;
        let id = edit
            .id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        if edit.id.is_some() && !document.models.services.contains_key(&id) {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_service_removed(),
            ));
        }
        if let Some(old) = document.models.services.get(&id) {
            if old.backend.is_custom() && old.display_name != edit.service.display_name {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_custom_name_read_only(),
                ));
            }
            use crate::app_config::ServiceBackend::{MimoApiSdk, MimoTokenPlanSdk};
            if matches!(
                (old.backend, edit.service.backend),
                (MimoApiSdk, MimoTokenPlanSdk) | (MimoTokenPlanSdk, MimoApiSdk)
            ) && old.auth == edit.service.auth
                && edit.secret.is_none()
            {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_mimo_key(),
                ));
            }
            let affected = document
                .models
                .profiles
                .iter()
                .filter(|(_, profile)| profile.service == id)
                .map(|(id, profile)| profile.display_name.as_deref().unwrap_or(id))
                .collect::<Vec<_>>();
            if !affected.is_empty()
                && (old != &edit.service || edit.secret.is_some())
                && !edit.confirm_shared
            {
                return Err(ManagementError::SharedConfirmation {
                    affected: affected.into_iter().map(str::to_owned).collect(),
                });
            }
        }
        document
            .models
            .reset_anthropic_tool_images_for_new_endpoint(&id, &edit.service);
        document
            .models
            .services
            .insert(id.clone(), edit.service.clone());
        let saved = if let Some(secret) = edit.secret {
            self.store
                .save_with_secret(&self.snapshot, document, &id, &secret, credentials)?
        } else {
            self.store.save(&self.snapshot, &document)?
        };
        self.accept(saved);
        Ok(id)
    }

    fn save_model(
        &mut self,
        edit: ModelEdit,
        credentials: &impl CredentialStore,
    ) -> Result<(), ManagementError> {
        if edit.expected_version != self.snapshot.version() {
            return Err(ManagementError::failure(
                ManagementErrorKind::VersionConflict,
                messages::management_form_conflict(),
            ));
        }
        if edit.secret.is_some()
            && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_key_source(),
            ));
        }
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_file_invalid(),
            )
        })?;
        let service_id = edit
            .service_id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        let profile_id = edit
            .profile_id
            .clone()
            .unwrap_or_else(|| fresh_id("model", document.models.profiles.keys()));
        if edit.service_id.is_some() && !document.models.services.contains_key(&service_id) {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_service_removed(),
            ));
        }
        if let Some(previous) = document.models.services.get(&service_id) {
            if previous.backend.is_custom() && previous.display_name != edit.service.display_name {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_custom_name_read_only(),
                ));
            }
            use crate::app_config::ServiceBackend::{MimoApiSdk, MimoTokenPlanSdk};
            if matches!(
                (previous.backend, edit.service.backend),
                (MimoApiSdk, MimoTokenPlanSdk) | (MimoTokenPlanSdk, MimoApiSdk)
            ) && previous.auth == edit.service.auth
                && edit.secret.is_none()
            {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_mimo_key_draft(),
                ));
            }
        }
        let affected = document
            .models
            .profiles
            .iter()
            .filter(|(id, profile)| {
                profile.service == service_id && edit.profile_id.as_ref() != Some(id)
            })
            .map(|(_, profile)| profile.display_name.as_deref().unwrap_or(&profile.model))
            .collect::<Vec<_>>();
        if !affected.is_empty()
            && (document.models.services.get(&service_id) != Some(&edit.service)
                || edit.secret.is_some())
            && !edit.confirm_shared
        {
            return Err(ManagementError::SharedConfirmation {
                affected: affected.into_iter().map(str::to_owned).collect(),
            });
        }
        if edit
            .profile_id
            .as_ref()
            .is_some_and(|id| !document.models.profiles.contains_key(id))
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_model_removed_readd(),
            ));
        }
        let mut profile = edit.profile.clone();
        profile.service = service_id.clone();
        document
            .models
            .reset_anthropic_tool_images_for_new_endpoint(&service_id, &edit.service);
        document
            .models
            .services
            .insert(service_id.clone(), edit.service.clone());
        document.models.profiles.insert(profile_id, profile);
        let saved = if let Some(secret) = &edit.secret {
            self.store.save_with_secret(
                &self.snapshot,
                document,
                &service_id,
                secret,
                credentials,
            )?
        } else {
            self.store.save(&self.snapshot, &document)?
        };
        self.accept(saved);
        Ok(())
    }

    fn collect_catalog(&mut self) -> bool {
        self.collect_catalog_with_credentials(&SystemCredentials)
    }
    fn collect_catalog_with_credentials(&mut self, credentials: &impl CredentialStore) -> bool {
        // Process one owned queue so an accepted population write can advance
        // only jobs captured against that exact prior version, including pending jobs.
        let mut queued = std::collections::VecDeque::new();
        if let Some(job) = self.catalog_job.take() {
            queued.push_back((true, job));
        }
        queued.extend(
            std::mem::take(&mut self.background_catalogs)
                .into_iter()
                .map(|job| (false, job)),
        );
        let mut pending: Vec<(bool, CatalogJob)> = Vec::new();
        let mut completed = false;
        while let Some((foreground, job)) = queued.pop_front() {
            match self.finish_catalog_job(job, credentials) {
                Ok(advance) => {
                    completed = true;
                    if let Some((before, after)) = advance {
                        for (_, job) in queued.iter_mut().chain(pending.iter_mut()) {
                            if job.version == before {
                                job.version = after.clone();
                            }
                        }
                    }
                }
                Err(job) => pending.push((foreground, job)),
            }
        }
        for (foreground, job) in pending {
            if foreground {
                self.catalog_job = Some(job);
            } else {
                self.background_catalogs.push(job);
            }
        }
        completed
    }

    #[allow(
        clippy::result_large_err,
        reason = "Pending returns its owned job for queue reinsertion; boxing would allocate on every pending poll"
    )]
    fn finish_catalog_job(
        &mut self,
        mut job: CatalogJob,
        credentials: &impl CredentialStore,
    ) -> Result<Option<(ConfigVersion, ConfigVersion)>, CatalogJob> {
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return Err(job),
            Err(_) => Err(messages::management_catalog_no_result().into()),
        };
        let _span = job.span.clone().entered();
        let silent = self.silent_catalog_services.remove(&job.service);
        // Re-read before accepting a completed result. This change is external
        // and must never be propagated as an owned population version advance.
        if self.reload_file().is_err() {
            tracing::warn!(
                event = "catalog_result_discarded",
                reason = "configuration_unavailable"
            );
            if !silent {
                self.catalog_errors.insert(
                    job.service,
                    messages::management_catalog_config_unavailable().into(),
                );
            }
            return Ok(None);
        }
        let mut advance = None;
        let current = self.accepted.as_ref().and_then(|document| {
            let service = document.models.services.get(&job.service)?;
            let mut scope = crate::model_catalog::CatalogScope::of_at(
                service,
                credentials,
                crate::siwc_management::accounts_root(self.store.path()),
            )
            .ok()?;
            scope.protocol = document.models.native_catalog_protocol(&job.service);
            Some(scope)
        });
        if job.cancellation.is_cancelled() {
            tracing::info!(event = "catalog_result_discarded", reason = "cancelled");
            if !silent {
                self.catalog_errors
                    .insert(job.service, messages::management_catalog_cancelled().into());
            }
        } else if self.snapshot.version() != job.version || current.as_ref() != Some(&job.scope) {
            tracing::info!(event = "catalog_result_discarded", reason = "scope_changed");
            if !silent {
                self.catalog_errors
                    .insert(job.service, messages::management_catalog_stale().into());
            }
        } else {
            match result {
                Ok(models) => {
                    tracing::debug!(
                        event = "catalog_population_decision",
                        result = if job.populate {
                            "populate_profiles"
                        } else {
                            "metadata_only"
                        }
                    );
                    let scope =
                        self.memory
                            .catalog_scope(self.store.path(), &job.service, &job.scope);
                    if job.populate {
                        let before = self.snapshot.version();
                        if let Err(error) =
                            self.populate_sdk_profiles(&job.service, &models, &scope)
                        {
                            tracing::error!(
                                event = "catalog_result_commit_failed",
                                reason = "configuration_commit"
                            );
                            if !silent {
                                self.catalog_errors.insert(job.service, error.into());
                            }
                            return Ok(None);
                        }
                        let after = self.snapshot.version();
                        if after != before {
                            advance = Some((before, after));
                        }
                    }
                    self.catalog_errors.remove(&job.service);
                    let service = job.service;
                    let old = self.memory.catalogs.insert(
                        service.clone(),
                        crate::model_memory::Catalog {
                            updated_at_unix_seconds: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .ok()
                                .map(|duration| duration.as_secs()),
                            scope,
                            models,
                        },
                    );
                    self.persist_cache();
                    if self.memory_notice.is_some() {
                        if let Some(previous) = old {
                            self.memory.catalogs.insert(service, previous);
                        } else {
                            self.memory.catalogs.remove(&service);
                        }
                        self.reload_committed_catalogs();
                        tracing::warn!(event = "catalog_result_discarded", reason = "cache_commit");
                    } else {
                        tracing::info!(event = "catalog_result_accepted");
                    }
                }
                Err(error) => {
                    if !silent {
                        self.catalog_errors.insert(job.service, error.into());
                    }
                }
            }
        }
        Ok(advance)
    }
    fn catalog_model(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<&crate::model_catalog::CatalogModel> {
        let document = self.accepted.as_ref()?;
        let profile = document.models.profiles.get(id)?;
        self.catalog_for_service(&profile.service, credentials)?
            .models
            .iter()
            .find(|item| item.id == profile.model)
    }
    fn catalog_for_service(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<&crate::model_memory::Catalog> {
        let document = self.accepted.as_ref()?;
        let service = document.models.services.get(id)?;
        let mut scope = crate::model_catalog::CatalogScope::of_at(
            service,
            credentials,
            crate::siwc_management::accounts_root(self.store.path()),
        )
        .ok()?;
        scope.protocol = document.models.native_catalog_protocol(id);
        self.memory.catalogs.get(id).filter(|record| {
            record.scope == self.memory.catalog_scope(self.store.path(), id, &scope)
        })
    }
    fn metadata(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> crate::model_metadata::ModelMetadata {
        let Some(document) = &self.accepted else {
            return Default::default();
        };
        let Some(profile) = document.models.profiles.get(id) else {
            return Default::default();
        };
        let service = &document.models.services[&profile.service];
        let snapshot = crate::models_dev::read_reference(self.store.path());
        let evidence =
            crate::models_dev::lookup_from(snapshot.as_ref(), service.backend, &profile.model);
        crate::model_metadata::project_with_reference(
            service,
            &profile.model,
            self.catalog_model(id, credentials),
            evidence.as_ref(),
        )
    }
    fn capability(&self, id: &str, credentials: &impl CredentialStore) -> CapabilityView {
        let document = self.accepted.as_ref().expect("accepted configuration");
        let profile = &document.models.profiles[id];
        let reference = crate::models_dev::read_reference(self.store.path());
        Self::capability_for_with_reference(
            &document.models.services[&profile.service],
            profile,
            self.catalog_model(id, credentials),
            reference.as_ref(),
        )
    }
    #[cfg(test)]
    pub(crate) fn capability_for(
        service: &ServiceSettings,
        profile: &ProfileSettings,
        actual: Option<&crate::model_catalog::CatalogModel>,
    ) -> CapabilityView {
        Self::capability_for_with_reference(service, profile, actual, None)
    }
    pub(crate) fn capability_for_with_reference(
        service: &ServiceSettings,
        profile: &ProfileSettings,
        actual: Option<&crate::model_catalog::CatalogModel>,
        reference: Option<&crate::models_dev::ModelsDevSnapshot>,
    ) -> CapabilityView {
        crate::model_capabilities::effective_reasoning(
            service,
            &profile.model,
            profile.effective_protocol(service),
            &profile.responses_reasoning_levels,
            actual,
            reference,
        )
    }
    pub fn set_permission_default(
        &mut self,
        mode: clew::approvals::ApprovalMode,
    ) -> Result<(), Text> {
        let mut document = self.document()?;
        document.permissions.mode = mode;
        self.save_document(&document)
    }

    pub fn set_skill_enabled(&mut self, identity: PathBuf, enabled: bool) -> Result<(), Text> {
        let mut document = self.document()?;
        document.skills.disabled.retain(|path| path != &identity);
        if !enabled {
            document.skills.disabled.push(identity);
        }
        self.save_document(&document)
    }

    fn document(&self) -> Result<ConfigFile, Text> {
        self.accepted
            .clone()
            .ok_or_else(|| messages::management_file_invalid().into())
    }
    fn save_document(&mut self, document: &ConfigFile) -> Result<(), Text> {
        let saved = self
            .store
            .save(&self.snapshot, document)
            .map_err(|error| error.message())?;
        self.accept(saved);
        Ok(())
    }
    fn accept(&mut self, snapshot: ConfigSnapshot) {
        self.accepted = snapshot.document.as_ref().ok().cloned();
        self.file_error = snapshot.document.as_ref().err().cloned();
        self.snapshot = snapshot;
    }
}

/// A draft key is resolved entirely in memory; tests cannot create stored credentials.
struct DraftCredentials<'a, C> {
    credentials: &'a C,
    secret: Option<&'a str>,
}
impl<C: CredentialStore> CredentialStore for DraftCredentials<'_, C> {
    fn read(&self, reference: &str) -> Result<Option<String>, String> {
        if reference == "draft-probe" && self.secret.is_some() {
            Ok(self.secret.map(str::to_owned))
        } else {
            self.credentials.read(reference)
        }
    }
    fn create(&self, _: &str) -> Result<String, String> {
        Err("草稿测试禁止写入凭据".to_owned())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        Err("草稿测试禁止删除凭据".to_owned())
    }
}

impl ModelManagement {
    fn bound_account_view(&self) -> crate::siwc_management::AccountView {
        let mut view = self.accounts.view();
        view.connections.retain(|connection| {
            self.bound_account_services(&connection.registration_id)
                .next()
                .is_some()
        });
        view
    }

    fn bound_account_services<'a>(
        &'a self,
        registration: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        self.accepted
            .iter()
            .flat_map(|document| &document.models.services)
            .filter_map(move |(id, service)| match &service.auth {
                Authentication::SiwcAccount {
                    registration: bound,
                } if bound == registration => Some(id.as_str()),
                _ => None,
            })
    }

    fn execute_siwc(
        &mut self,
        command: crate::siwc_management::AccountCommand,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, ManagementError> {
        use crate::siwc_management::AccountCommand;
        let failure = |message: Text| {
            ManagementError::failure(ManagementErrorKind::CredentialPreparation, message)
        };
        match command {
            AccountCommand::Refresh => self.accounts.refresh(),
            AccountCommand::Cancel => {
                self.accounts.cancel();
                self.account_version = None;
            }
            AccountCommand::AcknowledgeUsage => {
                self.store.ensure_writable()?;
                self.accounts.acknowledge_usage().map_err(failure)?
            }
            AccountCommand::Login(registration) => {
                self.store.ensure_writable()?;
                if registration.as_deref().is_some_and(|registration| {
                    self.bound_account_services(registration).next().is_none()
                }) {
                    return Err(failure(messages::management_service_removed().into()));
                }
                self.account_version = Some(self.snapshot.version());
                self.accounts.login(registration).map_err(failure)?;
            }
            AccountCommand::Disconnect(registration) => {
                let mut targets = self.bound_account_services(&registration);
                let service = targets
                    .next()
                    .map(str::to_owned)
                    .ok_or_else(|| failure(messages::management_service_removed().into()))?;
                if targets.next().is_some() {
                    return Err(failure(
                        messages::management_account_choose_connection().into(),
                    ));
                }
                drop(targets);
                self.remove_service_configuration(&service)?;
                self.accounts.message(messages::accounts_disconnected());
                return Ok(Effect::Saved);
            }
            AccountCommand::Select(registration) => {
                if self.bound_account_services(&registration).next().is_none()
                    || self.accounts.status(&registration).is_none()
                {
                    return Err(failure(messages::management_account_unverified().into()));
                }
                let service = self.bind_siwc_registration(&registration, credentials)?;
                return Ok(Effect::SiwcBound(service));
            }
            AccountCommand::ManageUsage => {
                crate::siwc_management::open_url(clew::siwc_auth::MANAGE_USAGE_URL)
                    .map_err(failure)?
            }
            AccountCommand::OpenLoginUrl => {
                let view = self.accounts.view();
                let url = view
                    .authorization_url
                    .as_deref()
                    .ok_or_else(|| failure(messages::management_no_auth_link().into()))?;
                crate::siwc_management::open_url(url).map_err(failure)?;
            }
        }
        Ok(Effect::Opened)
    }

    fn bind_siwc_registration(
        &mut self,
        registration: &str,
        credentials: &impl CredentialStore,
    ) -> Result<String, ManagementError> {
        self.store.ensure_writable()?;
        let mut document = self.document().map_err(|message| {
            ManagementError::failure(ManagementErrorKind::InvalidConfiguration, message)
        })?;
        let auth = Authentication::SiwcAccount {
            registration: registration.to_owned(),
        };
        if let Some(id) = document
            .models
            .services
            .iter()
            .find(|(_, service)| {
                service.backend == crate::app_config::ServiceBackend::ChatgptSiwc
                    && service.auth == auth
            })
            .map(|(id, _)| id.clone())
        {
            if matches!(
                self.accounts.status(registration),
                Some(clew::siwc_auth::ConnectionStatus::Ready)
            ) {
                let _ = self.start_background_catalog(&id, credentials);
            }
            return Ok(id);
        }
        let id = fresh_id("chatgpt", document.models.services.keys());
        let label = format!(
            "ChatGPT · {}",
            registration.chars().take(8).collect::<String>()
        );
        document.models.services.insert(
            id.clone(),
            ServiceSettings {
                additional_tools: false,
                display_name: Some(label),
                visible: true,
                backend: crate::app_config::ServiceBackend::ChatgptSiwc,
                base_url: String::new(),
                auth,
                extra_body: serde_json::json!({}),
                reasoning: None,
                vertex: None,
            },
        );
        self.save_document(&document).map_err(|message| {
            ManagementError::failure(ManagementErrorKind::ConfigurationWrite, message)
        })?;
        // Account authentication commit and config binding have separate owners.
        // Directory discovery does not publish a working model or change defaults.
        if matches!(
            self.accounts.status(registration),
            Some(clew::siwc_auth::ConnectionStatus::Ready)
        ) && let Err(error) = self.start_background_catalog(&id, credentials)
        {
            self.catalog_errors.insert(id.clone(), error.into());
        }
        Ok(id)
    }

    /// Explicit desktop account flight only. Never used by ordinary model reads.
    pub(crate) fn desktop_account_poll(&mut self) -> (crate::siwc_management::AccountView, bool) {
        let _ = self.reload_file();
        self.collect_accounts();
        self.collect_catalog();
        let pending = self.accounts.busy()
            || !self.background_catalogs.is_empty()
            || self.catalog_job.is_some();
        (self.accounts.view(), pending)
    }

    fn collect_accounts(&mut self) -> bool {
        if self.accounts.busy() && self.account_version.as_ref() != Some(&self.snapshot.version()) {
            self.accounts.cancel();
            self.accounts
                .message(messages::management_account_version_cancel());
            self.account_version = None;
        }
        let (changed, completion) = self.accounts.poll();
        if let Some(result) = completion {
            let version = self.account_version.take();
            if let Ok(crate::siwc_management::Completion::LoggedIn {
                registration,
                status,
                ..
            }) = result
            {
                if version.as_ref() != Some(&self.snapshot.version()) {
                    self.accounts
                        .message(messages::management_account_version_unbound());
                } else {
                    if let Err(error) =
                        self.bind_siwc_registration(&registration, &SystemCredentials)
                    {
                        self.accounts.message(error.message());
                    }
                    if status != clew::siwc_auth::ConnectionStatus::Ready {
                        self.accounts.message(messages::management_account_plan());
                    }
                }
            }
        }
        changed
    }

    fn validate_provider_target(&self, edit: &ProviderEdit) -> Result<(), ManagementError> {
        if let Some(id) = &edit.service.id {
            let document = self.document().map_err(|_| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_file_invalid(),
                )
            })?;
            if let Some(old) = document.models.services.get(id) {
                let proposed = &edit.service.service;
                if (old.backend.is_google() || proposed.backend.is_google())
                    && old.backend != proposed.backend
                {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "A Google native service cannot be changed to another provider; create a separate service",
                    ));
                }
                if old.changes_vertex_auth_method(proposed) {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "Use a separate Vertex service to change authentication method",
                    ));
                }
            }
        }
        if let Some((Some(profile_id), _)) = &edit.model {
            let document = self.document().map_err(|_| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_file_invalid(),
                )
            })?;
            let old = document.models.profiles.get(profile_id).ok_or_else(|| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_model_removed(),
                )
            })?;
            if edit.service.id.as_deref() != Some(old.service.as_str()) {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    messages::management_model_scope(),
                ));
            }
        }
        if edit.service.secret.is_some()
            && !matches!(
                edit.service.service.auth,
                Authentication::LocalCredential { .. }
            )
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_key_local(),
            ));
        }
        if edit.model.is_some() != edit.service.service.backend.is_custom() {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_custom_model(),
            ));
        }
        Ok(())
    }
    fn provider_draft_document(
        &self,
        edit: &ProviderEdit,
    ) -> Result<(ConfigFile, String), ManagementError> {
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_file_invalid(),
            )
        })?;
        let (profile_id, mut profile) = edit.model.clone().ok_or_else(|| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                messages::management_sdk_probe(),
            )
        })?;
        let service_id = edit
            .service
            .id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        let profile_id =
            profile_id.unwrap_or_else(|| fresh_id("model", document.models.profiles.keys()));
        profile.service = service_id.clone();
        document
            .models
            .services
            .insert(service_id, edit.service.service.clone());
        document.models.profiles.insert(profile_id.clone(), profile);
        Ok((document, profile_id))
    }
    fn cancel_draft_probe(&mut self) {
        if let Some(job) = self.draft_probe_job.take() {
            let _span = job.span.clone().entered();
            tracing::info!(event = "probe_cancel_requested");
            job.cancellation.cancel();
        }
        self.draft_probe = None;
    }
    fn collect_draft_probe(&mut self) -> bool {
        self.collect_draft_probe_with_credentials(&SystemCredentials)
    }
    fn collect_draft_probe_with_credentials(&mut self, credentials: &impl CredentialStore) -> bool {
        let Some(job) = self.draft_probe_job.as_mut() else {
            return false;
        };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return false,
            Err(_) => Err(clew::i18n::messages::diagnostics_probe_no_result().into()),
        };
        let job = self.draft_probe_job.take().unwrap();
        let _span = job.span.clone().entered();
        let result = if job.cancellation.is_cancelled() {
            tracing::info!(event = "probe_result_discarded", reason = "cancelled");
            Err(clew::i18n::messages::diagnostics_probe_discard_cancelled().into())
        } else if job.version != self.snapshot.version()
            || (!job.draft_secret
                && job
                    .auth_service
                    .resolve_auth_text(credentials)
                    .ok()
                    .as_ref()
                    != Some(&job.auth))
        {
            tracing::info!(event = "probe_result_discarded", reason = "scope_changed");
            Err(clew::i18n::messages::diagnostics_probe_stale().into())
        } else {
            result
        };
        self.draft_probe = Some(DraftProbeView {
            revision: job.revision,
            running: false,
            result: Some(result.unwrap_or_else(|error| error)),
        });
        true
    }
    pub(crate) fn refresh_stale_catalogs(&mut self, ttl: std::time::Duration) -> usize {
        self.reload_committed_catalogs();
        if let Ok(handle) = tokio::runtime::Handle::try_current() {
            let store = self.store.clone();
            handle.spawn(async move {
                crate::models_dev::refresh_if_stale(store).await;
            });
        }
        self.refresh_stale_catalogs_with_credentials(ttl, &SystemCredentials)
    }

    pub(crate) fn refresh_stale_catalogs_with_credentials(
        &mut self,
        ttl: std::time::Duration,
        credentials: &impl CredentialStore,
    ) -> usize {
        self.collect_catalog_with_credentials(credentials);
        if self.file_error.is_some() {
            return 0;
        }
        let Some(document) = &self.accepted else {
            return 0;
        };
        let now_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .ok()
            .map(|duration| duration.as_secs());
        let candidates = document
            .models
            .services
            .iter()
            .filter_map(|(id, service)| {
                if service.backend.is_custom()
                    || service.backend == crate::app_config::ServiceBackend::ChatgptSiwc
                    || matches!(service.auth, Authentication::None)
                {
                    return None;
                }
                if self
                    .catalog_job
                    .as_ref()
                    .is_some_and(|job| job.service == *id)
                    || self
                        .background_catalogs
                        .iter()
                        .any(|job| job.service == *id)
                {
                    return None;
                }
                let fresh = self
                    .catalog_for_service(id, credentials)
                    .and_then(|record| record.updated_at_unix_seconds)
                    .is_some_and(|updated| {
                        now_unix.is_some_and(|now| now.saturating_sub(updated) < ttl.as_secs())
                    });
                (!fresh).then(|| id.clone())
            })
            .collect::<Vec<_>>();
        let mut started = 0;
        for id in candidates {
            if self.start_background_catalog(&id, credentials).is_ok() {
                self.silent_catalog_services.insert(id);
                started += 1;
            }
        }
        started
    }

    fn start_background_catalog(
        &mut self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Result<(), Text> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("background_catalog", operation_id = operation.as_str()).entered();
        if self
            .catalog_job
            .as_ref()
            .is_some_and(|job| job.service == id)
            && let Some(job) = self.catalog_job.take()
        {
            job.cancellation.cancel();
        }
        for job in self
            .background_catalogs
            .iter()
            .filter(|job| job.service == id)
        {
            job.cancellation.cancel();
        }
        self.background_catalogs.retain(|job| job.service != id);
        let document = self.document()?;
        let service = document
            .models
            .services
            .get(id)
            .ok_or_else(messages::management_service_gone)?;
        if service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
            self.store
                .ensure_writable()
                .map_err(|error| error.message())?;
        }
        let scope = crate::model_catalog::CatalogScope::of_at(
            service,
            credentials,
            crate::siwc_management::accounts_root(self.store.path()),
        )
        .map_err(|_| Text::from(messages::management_catalog_prepare_saved()))?;
        // Configuration saves remain available outside a running TUI / Tokio runtime.
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| messages::management_catalog_retry())?;
        let cancellation = TurnCancellation::new();
        let token = cancellation.clone();
        let captured = scope.clone();
        let store = self.store.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        runtime.spawn(
            async move {
                if sender
                    .send(crate::model_catalog::fetch_managed(captured, token, false, store).await)
                    .is_err()
                {
                    tracing::info!(
                        event = "catalog_result_discarded",
                        reason = "receiver_closed"
                    );
                }
            }
            .in_current_span(),
        );
        self.background_catalogs.push(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: id.to_owned(),
            version: self.snapshot.version(),
            scope,
            cancellation,
            receiver,
        });
        Ok(())
    }
    fn populate_sdk_profiles(
        &mut self,
        service: &str,
        models: &[crate::model_catalog::CatalogModel],
        scope: &str,
    ) -> Result<(), Text> {
        let mut document = self.document()?;
        let before = document.models.profiles.clone();
        for model in models {
            let settings = &document.models.services[service];
            let default_automatic = settings.backend.provider().is_some();
            let protocol = settings.backend.provider().map_or(
                if settings.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    clew::ModelProtocol::Responses
                } else if settings.backend.is_google() {
                    clew::ModelProtocol::GeminiGenerateContent
                } else {
                    clew::ModelProtocol::ChatCompletions
                },
                |provider| provider.automatic_protocol(&model.id, settings.effective_url()),
            );
            if settings
                .backend
                .provider()
                .is_some_and(|provider| !provider.supports_protocol(&model.id, protocol))
            {
                continue;
            }
            let protocol = protocol.as_str();
            if crate::model_metadata::project(
                &document.models.services[service],
                &model.id,
                Some(model),
            )
            .refusal_for(protocol)
            .is_some()
            {
                continue;
            }
            let capacity = crate::model_budget::capacity(
                &document.models.services[service],
                &model.id,
                Some(model),
            );
            let budget_scope = format!("{scope}/{}", model.id);
            let mut existing = false;
            for profile in document
                .models
                .profiles
                .values_mut()
                .filter(|profile| profile.service == service && profile.model == model.id)
            {
                existing = true;
                crate::model_budget::synchronize(profile, &capacity, &budget_scope)?;
            }
            if existing {
                continue;
            }
            if capacity.context.is_some_and(|context| context < 2) {
                continue;
            }
            let budget = crate::model_budget::initial_sdk_text(
                &document.models.services[service],
                &model.id,
                &capacity,
            )?;
            let profile = ProfileSettings {
                image_input: Default::default(),
                tool_image_input: false,
                visible: true,
                display_name: Some(model.label.clone()),
                service: service.to_owned(),
                model: model.id.clone(),
                protocol: if default_automatic {
                    "auto".to_owned()
                } else {
                    protocol.to_owned()
                },
                reasoning: if matches!(
                    document.models.services[service].backend,
                    crate::app_config::ServiceBackend::ChatgptSiwc
                        | crate::app_config::ServiceBackend::OpenaiSdk
                        | crate::app_config::ServiceBackend::OpencodeGo
                        | crate::app_config::ServiceBackend::KimiSdk
                        | crate::app_config::ServiceBackend::GlmSdk
                        | crate::app_config::ServiceBackend::MinimaxSdk
                        | crate::app_config::ServiceBackend::AnthropicSdk
                        | crate::app_config::ServiceBackend::GeminiDeveloper
                        | crate::app_config::ServiceBackend::GoogleVertex
                ) {
                    clew::ReasoningPolicy::ServiceDefault
                } else {
                    clew::ReasoningPolicy::Off
                },
                responses_reasoning_levels: Vec::new(),
                context_mode: crate::app_config::BudgetMode::Auto,
                compact_threshold_mode: crate::app_config::BudgetMode::Auto,
                automatic_context_scope: Some(budget_scope),
                automatic_context_origin: if capacity.context.is_some() {
                    capacity.context_origin
                } else {
                    crate::model_budget::CapacityOrigin::Fallback
                },
                context_window_tokens: budget.context,
                max_output_tokens: budget.output,
                output_reserve_tokens: budget.output,
                compact_threshold_tokens: budget.compact_threshold,
                connect_timeout_seconds: 15,
                read_timeout_seconds: 300,
                wait_notice_seconds: 30,
                request_deadline_seconds: 300,
            };
            let id = fresh_id("model", document.models.profiles.keys());
            document.models.profiles.insert(id, profile);
        }
        if document.models.profiles != before {
            self.save_document(&document)?;
        }
        Ok(())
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
mod tests {

    #[test]
    fn google_service_form_can_save_outside_the_tui_without_network_or_probe() {
        let fixture = Fixture::new(Some("{}"));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let service = ServiceSettings {
            additional_tools: false,
            display_name: Some("Gemini".into()),
            visible: true,
            backend: crate::app_config::ServiceBackend::GeminiDeveloper,
            base_url: String::new(),
            auth: Authentication::LocalCredential {
                reference: "pending".into(),
            },
            extra_body: serde_json::json!({}),
            reasoning: None,
            vertex: None,
        };
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: manager.snapshot.version(),
                        id: None,
                        service,
                        secret: Some("fixture-only".into()),
                        confirm_shared: false,
                    },
                    model: None,
                })),
                &credentials,
            )
            .unwrap();
        assert!(manager.catalog_job.is_none() && manager.background_catalogs.is_empty());
        assert!(manager.draft_probe.is_none());
        let doc = manager.document().unwrap();
        assert_eq!(doc.models.services.len(), 1);
        assert!(doc.models.profiles.is_empty());
        assert!(doc.models.default_profile.is_none());
        assert_eq!(credentials.0.borrow().len(), 1);
        let service_id = doc.models.services.keys().next().unwrap().clone();
        let mut wrong_provider = doc.models.services[&service_id].clone();
        wrong_provider.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        assert!(
            manager
                .execute_with_credentials(
                    Command::SaveProvider(Box::new(ProviderEdit {
                        service: ServiceEdit {
                            expected_version: manager.snapshot.version(),
                            id: Some(service_id.clone()),
                            service: wrong_provider,
                            secret: None,
                            confirm_shared: true
                        },
                        model: None
                    })),
                    &credentials
                )
                .is_err()
        );
        assert!(
            manager.document().unwrap().models.services[&service_id].backend
                == crate::app_config::ServiceBackend::GeminiDeveloper
        );
        let template: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut profile = template.models.profiles["strata"].clone();
        profile.service = service_id.clone();
        profile.model = "gemini-3.8-flash".into();
        profile.protocol = "gemini_generate_content".into();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        let form = Command::SaveProvider(Box::new(ProviderEdit {
            service: ServiceEdit {
                expected_version: manager.snapshot.version(),
                id: Some(service_id.clone()),
                service: doc.models.services[&service_id].clone(),
                secret: None,
                confirm_shared: false,
            },
            model: Some((None, profile.clone())),
        }));
        assert!(
            manager
                .execute_with_credentials(form, &credentials)
                .is_err()
        );
        manager
            .save_model(
                ModelEdit {
                    expected_version: manager.snapshot.version(),
                    profile_id: None,
                    service_id: Some(service_id.clone()),
                    service: doc.models.services[&service_id].clone(),
                    profile,
                    secret: None,
                    confirm_shared: false,
                },
                &credentials,
            )
            .unwrap();
        assert!(manager.catalog_job.is_none() && manager.background_catalogs.is_empty());
        assert_eq!(manager.document().unwrap().models.profiles.len(), 1);
        assert!(manager.document().unwrap().models.default_profile.is_none());
        let cold = fixture.management();
        assert_eq!(cold.document().unwrap().models.services.len(), 1);
    }
    #[test]
    fn developer_directory_adds_a_runnable_choice_without_replacing_manual_rows() {
        let fixture = Fixture::new(Some(
            r#"{"models":{"services":{"google":{"backend":"gemini_developer","auth":{"type":"bearer_env","variable":"SYNTHETIC_GEMINI"}}},"default_profile":"chosen","profiles":{"chosen":{"service":"google","model":"gemini-3.8-flash","display_name":"My Flash","visible":false,"protocol":"gemini_generate_content","reasoning":{"mode":"service_default"},"context_window_tokens":64000,"max_output_tokens":4096,"output_reserve_tokens":4096,"compact_threshold_tokens":48000}}}}"#,
        ));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"gemini-3.8-flash","display_name":"Remote duplicate","context_window_tokens":99999},
            {"id":"future-native-text","display_name":"Discovered model","context_window_tokens":16384}
        ]})).unwrap();
        manager
            .populate_sdk_profiles("google", &models, "fixture-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert_eq!(after.models.profiles.len(), 2);
        assert_eq!(after.models.default_profile.as_deref(), Some("chosen"));
        assert!(before.models.profiles["chosen"] == after.models.profiles["chosen"]);
        let (id, row) = after
            .models
            .profiles
            .iter()
            .find(|(_, p)| p.model == "future-native-text")
            .unwrap();
        assert_eq!(row.protocol, "gemini_generate_content");
        assert_eq!(row.context_window_tokens, 16384);
        assert_eq!(
            manager.selection(Some(id)).unwrap().unwrap().model,
            "future-native-text"
        );
        let kept = fs::read(&fixture.path).unwrap();
        manager
            .populate_sdk_profiles("google", &[], "fixture-scope")
            .unwrap();
        assert_eq!(fs::read(&fixture.path).unwrap(), kept);
        assert!(manager.current_id.is_none());
    }

    #[test]
    fn vertex_form_and_remembered_choice_stay_local_and_scope_to_project_location() {
        let fixture = Fixture::new(Some("{}"));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let service = ServiceSettings {
            additional_tools: false,
            display_name: Some("Vertex fixture".into()),
            visible: true,
            backend: crate::app_config::ServiceBackend::GoogleVertex,
            base_url: String::new(),
            auth: Authentication::GoogleAdc,
            extra_body: serde_json::json!({}),
            reasoning: None,
            vertex: Some(crate::app_config::VertexSettings {
                project: "fixture-project".into(),
                location: "global".into(),
            }),
        };
        let template: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut profile = template.models.profiles["strata"].clone();
        profile.model = "fixture-vertex".into();
        profile.protocol = "gemini_generate_content".into();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        manager
            .save_model(
                ModelEdit {
                    expected_version: manager.snapshot.version(),
                    profile_id: None,
                    service_id: None,
                    service,
                    profile,
                    secret: None,
                    confirm_shared: false,
                },
                &credentials,
            )
            .unwrap();
        assert!(manager.selection(None).unwrap().is_none());
        let mut document = manager.document().unwrap();
        assert!(document.models.default_profile.is_none());
        let (profile_id, profile) = document.models.profiles.iter().next().unwrap();
        let id = profile.service.clone();
        assert!(manager.catalog_job.is_none() && manager.background_catalogs.is_empty());
        assert!(manager.draft_probe.is_none());
        assert!(credentials.0.borrow().is_empty());

        // Model-choice metadata is allowed to restore a previously explicit
        // selection, without preparing a token or claiming request health.
        let model = manager.selection(Some(profile_id)).unwrap().unwrap();
        let auth = preference_auth(&model, &credentials).unwrap();
        assert_eq!(auth, clew::ModelAuth::None);
        let scope =
            manager
                .memory
                .preference_scope(manager.store.path(), &model, &auth, &model.reasoning);
        manager.memory.last_selection = Some(crate::model_memory::LastSelection {
            profile: profile_id.clone(),
            scope,
        });
        manager.persist_memory();
        let mut restarted = fixture.management();
        assert_eq!(
            restarted.selection(None).unwrap().unwrap().profile_name,
            *profile_id
        );
        document
            .models
            .services
            .get_mut(&id)
            .unwrap()
            .vertex
            .as_mut()
            .unwrap()
            .location = "us-central1".into();
        restarted.save_document(&document).unwrap();
        assert!(restarted.selection(None).unwrap().is_none());
    }

    #[tokio::test]
    async fn vertex_key_tui_save_runs_the_common_catalog_job_and_keeps_default() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let before = manager.document().unwrap().models.default_profile;
        let service: ServiceSettings = serde_json::from_value(serde_json::json!({
            "backend":"google_vertex","auth":{"type":"local_credential","reference":"draft"}
        }))
        .unwrap();
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: manager.snapshot.version(),
                        id: None,
                        service,
                        secret: Some("fake-tui-key".into()),
                        confirm_shared: false,
                    },
                    model: None,
                })),
                &credentials,
            )
            .unwrap();
        assert_eq!(manager.background_catalogs.len(), 1);
        let job = &mut manager.background_catalogs[0];
        let id = job.service.clone();
        // This test covers the save → queued job → persisted profiles path.
        // Public catalog HTTP/parsing is tested separately, not against live latency here.
        std::mem::replace(&mut job.cancellation, TurnCancellation::new()).cancel();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        job.receiver = receiver;
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"gemini-2.5-pro"},
            {"id":"gemini-2.5-flash"},
            {"id":"gemini-2.5-flash-lite"},
            {"id":"gemini-3-pro-preview"}
        ]}))
        .unwrap();
        assert!(sender.send(Ok(models)).is_ok());
        assert!(manager.collect_catalog_with_credentials(&credentials));
        let view = manager.view_with_credentials(&credentials);
        assert!(
            view.rows
                .iter()
                .filter(|row| row.service_id == id && row.visible)
                .count()
                > 3
        );
        assert_eq!(manager.document().unwrap().models.default_profile, before);
        let reloaded = fixture.management();
        assert!(
            reloaded.document().unwrap().models.profiles
                == manager.document().unwrap().models.profiles
        );
        assert!(
            reloaded.memory.catalogs[&id]
                .updated_at_unix_seconds
                .is_some()
        );
    }

    #[test]
    fn vertex_adc_region_change_rejects_late_result_without_mutating_saved_profiles() {
        let fixture = Fixture::new(Some(
            r#"{"models":{"services":{"adc":{"backend":"google_vertex","auth":{"type":"google_adc"},"vertex":{"project":"fixture-project","location":"global"}}}}}"#,
        ));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let models =
            |id| crate::model_catalog::parse(&serde_json::json!({"data":[{"id":id}]})).unwrap();
        let service = manager.document().unwrap().models.services["adc"].clone();
        let scope = crate::model_catalog::CatalogScope::of(&service, &credentials).unwrap();
        let scope_id = manager
            .memory
            .catalog_scope(manager.store.path(), "adc", &scope);
        manager
            .populate_sdk_profiles("adc", &models("gemini-3.1-pro-preview"), &scope_id)
            .unwrap();
        let mut updated = manager.document().unwrap();
        let id = updated.models.profiles.keys().next().unwrap().clone();
        updated.models.default_profile = Some(id.clone());
        manager.save_document(&updated).unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "adc".into(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        updated
            .models
            .services
            .get_mut("adc")
            .unwrap()
            .vertex
            .as_mut()
            .unwrap()
            .location = "eu".into();
        manager.save_document(&updated).unwrap();
        assert!(sender.send(Ok(models("late-global-result"))).is_ok());
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(manager.catalog_errors.contains_key("adc"));
        assert!(!manager.memory.catalogs.contains_key("adc"));
        let current = manager.document().unwrap();
        assert_eq!(current.models.profiles.len(), 1);
        assert_eq!(current.models.default_profile.as_ref(), Some(&id));
        assert!(
            manager
                .view_with_credentials(&credentials)
                .rows
                .iter()
                .any(|row| row.id == id && row.visible)
        );
        assert_eq!(manager.selection(None).unwrap().unwrap().profile_name, id);
    }

    #[test]
    fn vertex_key_settings_rotate_only_the_exact_protected_instance() {
        let fixture = Fixture::new(Some("{}"));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let base = ServiceSettings {
            additional_tools: false,
            display_name: Some("Vertex fixtures".into()),
            visible: true,
            backend: crate::app_config::ServiceBackend::GoogleVertex,
            base_url: String::new(),
            auth: Authentication::LocalCredential {
                reference: "draft".into(),
            },
            extra_body: serde_json::json!({}),
            reasoning: None,
            vertex: None,
        };
        let mut adc = base.clone();
        adc.auth = Authentication::GoogleAdc;
        adc.vertex = Some(crate::app_config::VertexSettings {
            project: "fixture-project".into(),
            location: "global".into(),
        });
        let save = |manager: &mut ModelManagement,
                    id,
                    service,
                    secret: Option<&str>,
                    model,
                    confirm_shared| {
            manager.execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: manager.snapshot.version(),
                        id,
                        service,
                        secret: secret.map(str::to_owned),
                        confirm_shared,
                    },
                    model,
                })),
                &credentials,
            )
        };
        let template: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut profile = template.models.profiles["strata"].clone();
        profile.model = "gemini-fixture".into();
        profile.protocol = "gemini_generate_content".into();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        save(&mut manager, None, adc.clone(), None, None, false).unwrap();
        manager
            .save_model(
                ModelEdit {
                    expected_version: manager.snapshot.version(),
                    profile_id: None,
                    service_id: None,
                    service: base.clone(),
                    profile,
                    secret: Some("fake-key-old".into()),
                    confirm_shared: false,
                },
                &credentials,
            )
            .unwrap();
        let doc = manager.document().unwrap();
        assert!(doc.models.default_profile.is_none());
        let model_id = doc
            .models
            .profiles
            .iter()
            .find(|(_, p)| p.model == "gemini-fixture")
            .unwrap()
            .0
            .clone();
        let id = doc.models.profiles[&model_id].service.clone();
        let adc_id = doc
            .models
            .services
            .keys()
            .find(|k| **k != id)
            .unwrap()
            .clone();
        let old = doc.models.services[&id].clone();
        assert!(matches!(old.auth, Authentication::LocalCredential { .. }));
        assert_eq!(credentials.0.borrow().len(), 1);
        let selected = manager.selection(Some(&model_id)).unwrap().unwrap();
        let first = selected
            .model_config_with_credentials(&credentials)
            .unwrap();
        assert!(!format!("{first:?}").contains("fake-key-old"));
        assert!(
            save(
                &mut manager,
                Some(id.clone()),
                adc.clone(),
                None,
                None,
                true
            )
            .is_err()
        );
        assert!(
            save(
                &mut manager,
                Some(adc_id.clone()),
                base.clone(),
                Some("must-not-write"),
                None,
                true
            )
            .is_err()
        );
        assert!(
            save(
                &mut manager,
                Some(id.clone()),
                old.clone(),
                Some("must-not-write"),
                None,
                false
            )
            .is_err()
        );
        assert_eq!(credentials.0.borrow().len(), 1);
        save(
            &mut manager,
            Some(id.clone()),
            old,
            Some("fake-key-new"),
            None,
            true,
        )
        .unwrap();
        let next_doc = manager.document().unwrap();
        assert!(next_doc.models.services[&adc_id] == adc);
        assert_eq!(next_doc.models.profiles[&model_id].service, id);
        let selected = manager.selection(Some(&model_id)).unwrap().unwrap();
        let next = selected
            .model_config_with_credentials(&credentials)
            .unwrap();
        assert_ne!(next, first);
        let stored = serde_json::to_string(&next_doc).unwrap();
        assert!(!stored.contains("fake-key") && !stored.contains("must-not-write"));
        let Authentication::LocalCredential { reference } = &next_doc.models.services[&id].auth
        else {
            panic!("protected reference")
        };
        assert_eq!(
            credentials.read(reference).unwrap().as_deref(),
            Some("fake-key-new")
        );
        assert!(
            manager.catalog_job.is_none()
                && manager.background_catalogs.is_empty()
                && manager.draft_probe.is_none()
        );
        manager
            .execute_with_credentials(
                Command::DisconnectService {
                    service: id.clone(),
                },
                &credentials,
            )
            .unwrap();
        let after = manager.document().unwrap();
        assert!(!after.models.services.contains_key(&id));
        assert!(!after.models.profiles.contains_key(&model_id));
        assert!(after.models.services[&adc_id] == adc);
    }

    #[test]
    fn local_sdk_detach_removes_only_target_profiles_and_preserves_shared_credential() {
        let mut document: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.auth = Authentication::LocalCredential {
            reference: "shared-key".into(),
        };
        let twin = service.clone();
        document.models.services.insert("sdk-twin".into(), twin);
        let mut twin_profile = document.models.profiles["deepseek"].clone();
        twin_profile.service = "sdk-twin".into();
        document
            .models
            .profiles
            .insert("sdk-twin-model".into(), twin_profile);
        let fixture = Fixture::new(Some(&serde_json::to_string(&document).unwrap()));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("shared-key".into(), "fixture-only-secret".into());
        let active = manager.resolve("deepseek").unwrap();
        manager.publish_current(Some(&active), true, None);
        manager
            .execute_with_credentials(
                Command::DisconnectService {
                    service: "deepseek".into(),
                },
                &credentials,
            )
            .unwrap();
        let saved = manager.document().unwrap();
        assert!(!saved.models.services.contains_key("deepseek"));
        assert!(!saved.models.profiles.contains_key("deepseek"));
        assert!(saved.models.default_profile.is_none());
        assert!(
            saved.models.services["sdk-twin"].auth == document.models.services["sdk-twin"].auth
        );
        assert!(saved.models.profiles.contains_key("sdk-twin-model"));
        assert!(credentials.0.borrow().contains_key("shared-key"));
        assert!(manager.can_submit().is_err());
        assert!(
            !manager
                .view_with_credentials(&credentials)
                .rows
                .iter()
                .any(|row| row.id == "deepseek")
        );
        assert!(
            !fixture
                .management()
                .document()
                .unwrap()
                .models
                .services
                .contains_key("deepseek")
        );
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&active)
        );
    }

    #[test]
    fn lifecycle_delete_custom_removes_hidden_profiles_default_and_only_related_memory() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        document.models.default_profile = Some("strata".into());
        document
            .models
            .profiles
            .get_mut("strata-responses")
            .unwrap()
            .visible = false;
        manager.save_document(&document).unwrap();
        for id in ["strata", "strata-responses", "deepseek"] {
            manager.memory.preferences.insert(
                id.into(),
                crate::model_memory::Preference {
                    scope: id.into(),
                    policy: clew::ReasoningPolicy::Off,
                },
            );
        }
        manager.memory.last_selection = Some(crate::model_memory::LastSelection {
            profile: "strata".into(),
            scope: "old".into(),
        });
        manager.persist_memory();
        let salt_before = manager.memory.encode().unwrap();
        manager
            .execute(Command::DisconnectService {
                service: "strata".into(),
            })
            .unwrap();
        let saved = manager.document().unwrap();
        assert!(!saved.models.services.contains_key("strata"));
        assert!(
            saved
                .models
                .profiles
                .keys()
                .all(|id| !id.starts_with("strata"))
        );
        assert!(saved.models.default_profile.is_none());
        assert!(saved.models.services.contains_key("deepseek"));
        assert_eq!(
            manager
                .memory
                .preferences
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            vec!["deepseek"]
        );
        assert!(manager.memory.last_selection.is_none());
        let before: serde_json::Value = serde_json::from_slice(&salt_before).unwrap();
        let after: serde_json::Value =
            serde_json::from_slice(&manager.memory.encode().unwrap()).unwrap();
        assert_eq!(before["salt"], after["salt"]);
        let backup: ConfigFile =
            serde_json::from_slice(&fs::read(fixture.path.with_extension("json.bak")).unwrap())
                .unwrap();
        assert!(backup.models.services.contains_key("strata"));
        assert!(
            !fixture
                .management()
                .memory
                .preferences
                .contains_key("strata")
        );
    }

    #[test]
    fn lifecycle_service_visibility_keeps_current_and_default_usable() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("strata".into()));
        for visible in [false, true] {
            let version = manager.view().version;
            manager
                .execute_at(
                    Command::SetServiceVisibility {
                        service: "strata".into(),
                        visible,
                    },
                    &version,
                )
                .unwrap();
            let view = manager.view();
            assert!(
                view.rows
                    .iter()
                    .filter(|row| row.service_id == "strata")
                    .all(|row| row.visible == visible)
            );
            assert!(
                view.document
                    .unwrap()
                    .models
                    .services
                    .contains_key("strata")
            );
            assert!(manager.can_submit().is_ok());
            assert!(manager.resolve("strata").is_ok());
        }
    }

    #[test]
    fn lifecycle_changes_reject_external_conflict_and_invalid_latest_configuration() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("strata".into()));
        let version = manager.view().version;
        let external = include_str!("../config.example.json").replace("262144", "262145");
        fs::write(&fixture.path, &external).unwrap();
        let error = manager
            .execute_at(
                Command::DisconnectService {
                    service: "strata".into(),
                },
                &version,
            )
            .err()
            .unwrap();
        assert_eq!(error.kind(), ManagementErrorKind::VersionConflict);
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
        fs::write(&fixture.path, "invalid-json").unwrap();
        manager.poll();
        assert!(manager.can_submit().is_err());
        assert!(
            manager
                .execute(Command::DisconnectService {
                    service: "strata".into()
                })
                .is_err()
        );
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), "invalid-json");
    }

    #[test]
    fn lifecycle_delete_retries_cache_failure_after_state_cleanup() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        for id in ["strata", "deepseek"] {
            manager.memory.preferences.insert(
                id.into(),
                crate::model_memory::Preference {
                    scope: id.into(),
                    policy: clew::ReasoningPolicy::Off,
                },
            );
            manager.memory.catalogs.insert(
                id.into(),
                crate::model_memory::Catalog {
                    scope: id.into(),
                    models: Vec::new(),
                    updated_at_unix_seconds: None,
                },
            );
        }
        manager.persist_cache();
        let cache = fixture.path.with_file_name("config.json.model-cache.json");
        let bytes = fs::read(&cache).unwrap();
        fs::remove_file(&cache).unwrap();
        fs::create_dir(&cache).unwrap();
        manager
            .execute(Command::DisconnectService {
                service: "strata".into(),
            })
            .unwrap();
        assert!(manager.memory_notice.is_some());
        assert!(manager.pending_memory_cleanup.contains_key("strata"));
        let state = crate::model_memory::ModelMemory::decode(
            &manager.store.load_model_state().unwrap().unwrap(),
        )
        .unwrap();
        assert!(!state.preferences.contains_key("strata"));
        assert!(state.preferences.contains_key("deepseek"));
        fs::remove_dir(&cache).unwrap();
        fs::write(&cache, bytes).unwrap();
        manager.execute(Command::Reload).unwrap();
        assert!(manager.pending_memory_cleanup.is_empty());
        let restarted = fixture.management();
        assert!(!restarted.memory.catalogs.contains_key("strata"));
        assert!(restarted.memory.catalogs.contains_key("deepseek"));
        assert!(restarted.memory.preferences.contains_key("deepseek"));
    }
    #[test]
    fn lifecycle_delete_memory_failure_can_reload_and_preserve_new_unrelated_preferences() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let sidecar = fixture.path.with_file_name("config.json.model-state.json");
        fs::create_dir(&sidecar).unwrap();
        manager
            .execute(Command::DisconnectService {
                service: "strata".into(),
            })
            .unwrap();
        assert!(
            !manager
                .document()
                .unwrap()
                .models
                .services
                .contains_key("strata")
        );
        assert!(manager.view().memory_notice.is_some());
        assert!(manager.pending_memory_cleanup.contains_key("strata"));
        fs::remove_dir(&sidecar).unwrap();
        let mut latest = crate::model_memory::ModelMemory::empty().unwrap();
        for id in ["strata", "deepseek"] {
            latest.preferences.insert(
                id.into(),
                crate::model_memory::Preference {
                    scope: id.into(),
                    policy: clew::ReasoningPolicy::Off,
                },
            );
        }
        fs::write(&sidecar, latest.encode().unwrap()).unwrap();
        manager.execute(Command::Reload).unwrap();
        assert!(manager.pending_memory_cleanup.is_empty());
        assert!(manager.view().memory_notice.is_none());
        assert!(!manager.memory.preferences.contains_key("strata"));
        assert!(manager.memory.preferences.contains_key("deepseek"));
    }

    #[test]
    fn skill_policy_is_persisted_by_identity_without_changing_other_settings() {
        let fixture = Fixture::new(Some(
            r#"{"tools":{"parallel_limit":3},"skills":{"extra_roots":[]}}"#,
        ));
        let mut manager = fixture.management();
        let identity = fixture.directory.join("method/SKILL.md");
        manager.set_skill_enabled(identity.clone(), false).unwrap();
        manager.set_skill_enabled(identity.clone(), false).unwrap();
        let document: ConfigFile =
            serde_json::from_str(&fs::read_to_string(&fixture.path).unwrap()).unwrap();
        assert_eq!(document.skills.disabled, vec![identity.clone()]);
        assert_eq!(document.tools.parallel_limit, Some(3));
        manager.set_skill_enabled(identity, true).unwrap();
        assert!(
            fixture
                .management()
                .config()
                .unwrap()
                .skills()
                .disabled
                .is_empty()
        );
    }
    fn test_text(text: impl Into<clew::i18n::Text>) -> String {
        clew::i18n::LocaleSnapshot::new("zh-Hans")
            .unwrap()
            .text(&text.into())
    }

    #[test]
    fn polling_logs_only_configuration_state_changes() {
        use std::sync::{Arc, Mutex};
        #[derive(Clone)]
        struct Capture(Arc<Mutex<Vec<u8>>>);
        impl std::io::Write for Capture {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                self.0.lock().unwrap().extend_from_slice(bytes);
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let output = Capture(Arc::new(Mutex::new(Vec::new())));
        let writer = output.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .without_time()
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || writer.clone())
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            let fixture = Fixture::new(Some(include_str!("../config.example.json")));
            let mut manager = fixture.management();
            output.0.lock().unwrap().clear();
            for _ in 0..10 {
                manager.poll();
            }
            assert!(output.0.lock().unwrap().is_empty());
            std::fs::write(&fixture.path, b"private-invalid-config-content").unwrap();
            for _ in 0..10 {
                manager.poll();
            }
        });
        let text = String::from_utf8(output.0.lock().unwrap().clone()).unwrap();
        assert_eq!(text.matches("configuration_external_change").count(), 1);
        assert!(!text.contains("private-invalid-config-content"));
        assert!(!text.contains("configuration_load_started"));
    }
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    #[tokio::test]
    async fn siwc_readonly_configuration_blocks_startup_and_both_catalog_paths_without_auxiliary_writes()
     {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut document: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::ChatgptSiwc;
        service.base_url.clear();
        service.auth = Authentication::SiwcAccount {
            registration: "readonly-registration".to_owned(),
        };
        service.extra_body = serde_json::json!({});
        let profile = document.models.profiles.get_mut("deepseek").unwrap();
        profile.protocol = "responses".to_owned();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        fs::write(&fixture.path, serde_json::to_string(&document).unwrap()).unwrap();
        let store = ConfigStore::new(&fixture.path, Some(&fixture.directory)).unwrap();
        let snapshot = store.load().unwrap();
        let mut manager = ModelManagement::new(store, snapshot);
        let root = crate::siwc_management::accounts_root(&fixture.path);
        assert!(manager.resolve("deepseek").is_err());
        assert!(
            manager
                .resolve_choice(&ModelChoice {
                    profile: "deepseek".to_owned(),
                    version: manager.snapshot.version(),
                    reasoning: clew::ReasoningPolicy::ServiceDefault,
                    new_thread: false
                })
                .is_err()
        );
        assert!(
            manager
                .execute(Command::DiscoverService("deepseek".to_owned()))
                .is_err()
        );
        assert!(
            manager
                .start_background_catalog("deepseek", &FakeCredentials::default())
                .is_err()
        );
        assert!(
            manager
                .execute(Command::Siwc(
                    crate::siwc_management::AccountCommand::Login(None)
                ))
                .is_err()
        );
        assert!(
            manager
                .execute(Command::Siwc(
                    crate::siwc_management::AccountCommand::AcknowledgeUsage
                ))
                .is_err()
        );
        manager.view();
        assert!(!root.exists());
        assert!(!fixture.path.with_extension("json.lock").exists());
        assert!(manager.catalog_job.is_none());
        assert!(manager.background_catalogs.is_empty());
    }
    #[tokio::test]
    async fn siwc_late_login_after_config_change_cannot_bind_or_change_working_model() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        manager.account_version = Some(manager.snapshot.version());
        manager.accounts.inject_login_result(
            "late-registration",
            clew::siwc_auth::ConnectionStatus::Ready,
        );
        let mut changed = before.clone();
        changed
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .display_name = Some("external edit".to_owned());
        fs::write(&fixture.path, serde_json::to_string(&changed).unwrap()).unwrap();
        manager.poll();
        let after = manager.document().unwrap();
        assert_eq!(after.models.services.len(), before.models.services.len());
        assert_eq!(after.models.default_profile, before.models.default_profile);
        assert!(manager.current_id.is_none());
        assert!(
            !after
                .models
                .services
                .values()
                .any(|service| service.backend == crate::app_config::ServiceBackend::ChatgptSiwc)
        );
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.accounts.view().message)
                .contains("配置版本已变化")
        );
    }

    #[tokio::test]
    async fn siwc_identity_only_login_binds_independent_connection_without_model_or_default_changes()
     {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        manager.account_version = Some(manager.snapshot.version());
        manager.accounts.inject_login_result(
            "identity-registration",
            clew::siwc_auth::ConnectionStatus::IdentityOnly,
        );
        manager.collect_accounts();
        let after = manager.document().unwrap();
        assert_eq!(
            after.models.services.len(),
            before.models.services.len() + 1
        );
        assert!(after.models.profiles == before.models.profiles);
        assert_eq!(after.models.default_profile, before.models.default_profile);
        assert!(after.models.services.values().any(|service| service.auth
            == Authentication::SiwcAccount {
                registration: "identity-registration".to_owned()
            }));
        assert!(manager.current_id.is_none());
        assert!(manager.background_catalogs.is_empty());
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.accounts.view().message)
                .contains("未授权")
        );
    }

    #[test]
    fn siwc_unknown_registration_cannot_create_configuration() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = fs::read(&fixture.path).unwrap();
        assert!(
            manager
                .execute(Command::Siwc(
                    crate::siwc_management::AccountCommand::Select(
                        "unknown-registration".to_owned()
                    )
                ))
                .is_err()
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
    }
    #[test]
    fn all_insufficient_directory_is_cached_and_reported_without_creating_profiles() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("small-key".to_owned(), "fake-small-key".to_owned());
        let mut document = manager.document().unwrap();
        document.models.profiles.clear();
        document.models.default_profile = None;
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url.clear();
        service.auth = Authentication::LocalCredential {
            reference: "small-key".to_owned(),
        };
        manager.save_document(&document).unwrap();
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["deepseek"],
            &credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender.send(crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"small-one","context_window":1},{"id":"small-two","context_window":1}]})).map_err(Into::into)).ok();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(manager.document().unwrap().models.profiles.is_empty());
        assert_eq!(manager.memory.catalogs["deepseek"].models.len(), 2);
        assert_eq!(
            manager.view_with_credentials(&credentials).catalogs["deepseek"].insufficient_models,
            2
        );
        credentials
            .0
            .borrow_mut()
            .insert("small-key".to_owned(), "fake-rotated".to_owned());
        assert_eq!(
            manager.view_with_credentials(&credentials).catalogs["deepseek"].insufficient_models,
            0
        );
    }
    #[test]
    fn partial_refresh_keeps_profiles_and_replaces_issues_without_reviving_old_fields() {
        use crate::model_catalog::{CatalogField, FieldIssueKind};
        fn refresh(
            manager: &mut ModelManagement,
            credentials: &FakeCredentials,
            body: serde_json::Value,
        ) {
            let scope = crate::model_catalog::CatalogScope::of(
                &manager.document().unwrap().models.services["deepseek"],
                credentials,
            )
            .unwrap();
            let (sender, receiver) = tokio::sync::oneshot::channel();
            manager.catalog_job = Some(CatalogJob {
                span: tracing::Span::current(),
                populate: true,
                service: "deepseek".to_owned(),
                version: manager.snapshot.version(),
                scope,
                cancellation: TurnCancellation::new(),
                receiver,
            });
            sender
                .send(crate::model_catalog::parse(&body).map_err(Into::into))
                .ok();
            assert!(manager.collect_catalog_with_credentials(credentials));
        }
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("partial-key".to_owned(), "fake-key".to_owned());
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url.clear();
        service.auth = Authentication::LocalCredential {
            reference: "partial-key".to_owned(),
        };
        document.models.profiles.get_mut("deepseek").unwrap().model = "deepseek-flash".to_owned();
        manager.save_document(&document).unwrap();
        let active = manager.resolve("deepseek").unwrap();
        manager.publish_current(Some(&active), true, None);
        let before = manager.document().unwrap();
        refresh(
            &mut manager,
            &credentials,
            serde_json::json!({"data":[
                {"id":"deepseek-flash","effort":{"supported_levels":["low"],"default_level":"wrong"}},
                {"id":"broken-new","context_window":"fake-secret","output_token_limit":4096},
                {"id":"too-small","context_window":1},
                {"id":"valid-new","context_window":90000}
            ]}),
        );
        let after = manager.document().unwrap();
        assert!(after.models.profiles["deepseek"] == before.models.profiles["deepseek"]);
        assert_eq!(after.models.default_profile, before.models.default_profile);
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "broken-new")
        );
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "valid-new")
        );
        assert!(
            !after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "too-small")
        );
        assert_eq!(manager.memory.catalogs["deepseek"].models.len(), 4);
        let capability = manager.capability("deepseek", &credentials);
        assert_eq!(capability.levels, ["low"]);
        assert!(capability.default_level.is_none());
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&active)
        );
        assert!(
            !serde_json::to_string(&manager.memory.catalogs["deepseek"])
                .unwrap()
                .contains("fake-secret")
        );
        refresh(
            &mut manager,
            &credentials,
            serde_json::json!({"data":[{"id":"deepseek-flash","effort":{"default_level":"low"}}]}),
        );
        let capability = manager.capability("deepseek", &credentials);
        assert!(capability.available);
        assert_eq!(capability.levels, ["low", "high", "max"]);
        assert!(capability.default_level.is_none());
        let model = &manager.memory.catalogs["deepseek"].models[0];
        assert!(model.issues.contains(&crate::model_catalog::FieldIssue {
            field: CatalogField::EffortDefault,
            kind: FieldIssueKind::Unverifiable
        }));
        refresh(
            &mut manager,
            &credentials,
            serde_json::json!({"data":[{"id":"deepseek-flash"}]}),
        );
        assert!(
            manager.memory.catalogs["deepseek"].models[0]
                .issues
                .is_empty()
        );
        assert_eq!(
            manager
                .capability("deepseek", &credentials)
                .default_level
                .as_deref(),
            Some("high")
        );
        let success_time = manager.memory.catalogs["deepseek"].updated_at_unix_seconds;
        refresh(
            &mut manager,
            &credentials,
            serde_json::json!({"data":[{"id":"duplicate"},{"id":"duplicate"}]}),
        );
        assert_eq!(
            manager.memory.catalogs["deepseek"].models[0].id,
            "deepseek-flash"
        );
        assert_eq!(
            manager.memory.catalogs["deepseek"].updated_at_unix_seconds,
            success_time
        );
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.catalog_errors["deepseek"])
                .contains("重复")
        );
        assert!(
            manager.document().unwrap().models.profiles["deepseek"]
                == before.models.profiles["deepseek"]
        );
    }

    #[test]
    fn own_catalog_population_does_not_expire_other_completed_or_pending_services() {
        for second_ready in [true, false] {
            let fixture = Fixture::new(Some(include_str!("../config.example.json")));
            let mut manager = fixture.management();
            let credentials = FakeCredentials::default();
            let mut document = manager.document().unwrap();
            for (id, backend) in [
                ("deepseek", crate::app_config::ServiceBackend::DeepseekSdk),
                ("strata", crate::app_config::ServiceBackend::MimoApiSdk),
            ] {
                let service = document.models.services.get_mut(id).unwrap();
                service.backend = backend;
                service.extra_body = serde_json::json!({});
                service.auth = Authentication::LocalCredential {
                    reference: id.to_owned(),
                };
                credentials
                    .0
                    .borrow_mut()
                    .insert(id.to_owned(), format!("fake-{id}"));
            }
            document.models.profiles.remove("strata-responses");
            manager.save_document(&document).unwrap();
            let mut second_sender = None;
            for (index, service) in ["deepseek", "strata"].into_iter().enumerate() {
                let scope = crate::model_catalog::CatalogScope::of(
                    &document.models.services[service],
                    &credentials,
                )
                .unwrap();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                manager.background_catalogs.push(CatalogJob {
                    span: tracing::Span::current(),
                    populate: true,
                    service: service.to_owned(),
                    version: manager.snapshot.version(),
                    scope,
                    cancellation: TurnCancellation::new(),
                    receiver,
                });
                if index == 1 && !second_ready {
                    second_sender = Some(sender);
                } else {
                    sender
                        .send(
                            crate::model_catalog::parse(
                                &serde_json::json!({"data":[{"id":format!("new-{service}")}]}),
                            )
                            .map_err(Into::into),
                        )
                        .ok();
                }
            }
            assert!(manager.collect_catalog_with_credentials(&credentials));
            if let Some(sender) = second_sender {
                sender
                    .send(
                        crate::model_catalog::parse(
                            &serde_json::json!({"data":[{"id":"new-strata"}]}),
                        )
                        .map_err(Into::into),
                    )
                    .ok();
                assert!(manager.collect_catalog_with_credentials(&credentials));
            }
            let after = manager.document().unwrap();
            assert!(
                after
                    .models
                    .profiles
                    .values()
                    .any(|profile| profile.model == "new-deepseek")
            );
            assert!(
                after
                    .models
                    .profiles
                    .values()
                    .any(|profile| profile.model == "new-strata")
            );
            assert!(manager.catalog_errors.is_empty());
        }
    }

    #[test]
    fn owned_version_advance_does_not_override_changed_credentials_or_old_success_time() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let mut document = manager.document().unwrap();
        document.models.services.get_mut("deepseek").unwrap().auth =
            Authentication::LocalCredential {
                reference: "first-key".to_owned(),
            };
        credentials
            .0
            .borrow_mut()
            .insert("first-key".to_owned(), "fake-first".to_owned());
        for (id, backend) in [
            ("deepseek", crate::app_config::ServiceBackend::DeepseekSdk),
            ("strata", crate::app_config::ServiceBackend::MimoApiSdk),
        ] {
            let service = document.models.services.get_mut(id).unwrap();
            service.backend = backend;
            service.extra_body = serde_json::json!({});
        }
        document.models.services.get_mut("strata").unwrap().auth =
            Authentication::LocalCredential {
                reference: "key-scope".to_owned(),
            };
        credentials
            .0
            .borrow_mut()
            .insert("key-scope".to_owned(), "fake-before".to_owned());
        document.models.profiles.remove("strata-responses");
        manager.save_document(&document).unwrap();
        for service in ["deepseek", "strata"] {
            let scope = crate::model_catalog::CatalogScope::of(
                &document.models.services[service],
                &credentials,
            )
            .unwrap();
            if service == "strata" {
                manager.memory.catalogs.insert(
                    service.to_owned(),
                    crate::model_memory::Catalog {
                        scope: manager
                            .memory
                            .catalog_scope(manager.store.path(), service, &scope),
                        models: crate::model_catalog::parse(
                            &serde_json::json!({"data":[{"id":"old"}]}),
                        )
                        .unwrap(),
                        updated_at_unix_seconds: Some(123),
                    },
                );
            }
            let (sender, receiver) = tokio::sync::oneshot::channel();
            manager.background_catalogs.push(CatalogJob {
                span: tracing::Span::current(),
                populate: true,
                service: service.to_owned(),
                version: manager.snapshot.version(),
                scope,
                cancellation: TurnCancellation::new(),
                receiver,
            });
            sender
                .send(
                    crate::model_catalog::parse(
                        &serde_json::json!({"data":[{"id":format!("new-{service}")}]}),
                    )
                    .map_err(Into::into),
                )
                .ok();
        }
        credentials
            .0
            .borrow_mut()
            .insert("key-scope".to_owned(), "fake-after".to_owned());
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(
            manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "new-deepseek")
        );
        assert!(
            !manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "new-strata")
        );
        assert_eq!(
            manager.memory.catalogs["strata"].updated_at_unix_seconds,
            Some(123)
        );
        assert_eq!(manager.memory.catalogs["strata"].models[0].id, "old");
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.catalog_errors["strata"])
                .contains("过期")
        );
        assert!(
            manager.view_with_credentials(&credentials).catalogs["strata"]
                .updated_at_unix_seconds
                .is_none()
        );
    }

    #[tokio::test]
    async fn sdk_save_replaces_same_service_foreground_refresh_with_one_background_job() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url = "http://127.0.0.1:9/v1".to_owned();
        service.auth = Authentication::LocalCredential {
            reference: "replace-fixture".to_owned(),
        };
        credentials
            .0
            .borrow_mut()
            .insert("replace-fixture".to_owned(), "fake-replace-key".to_owned());
        manager.save_document(&document).unwrap();
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["deepseek"],
            &credentials,
        )
        .unwrap();
        let token = TurnCancellation::new();
        let (_sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: token.clone(),
            receiver,
        });
        assert_eq!(
            manager
                .execute_with_credentials(
                    Command::DiscoverService("deepseek".to_owned()),
                    &credentials
                )
                .err()
                .unwrap()
                .kind(),
            ManagementErrorKind::Busy
        );
        let service = document.models.services["deepseek"].clone();
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: manager.snapshot.version(),
                        id: Some("deepseek".to_owned()),
                        service,
                        secret: None,
                        confirm_shared: true,
                    },
                    model: None,
                })),
                &credentials,
            )
            .unwrap();
        assert!(token.is_cancelled());
        assert!(manager.catalog_job.is_none());
        assert_eq!(manager.background_catalogs.len(), 1);
        assert_eq!(manager.background_catalogs[0].service, "deepseek");
        assert_eq!(
            manager
                .execute_with_credentials(
                    Command::DiscoverService("deepseek".to_owned()),
                    &credentials
                )
                .err()
                .unwrap()
                .kind(),
            ManagementErrorKind::Busy
        );
    }

    #[tokio::test]
    async fn explicit_existing_sdk_refresh_gets_new_members_without_changing_working_settings() {
        let (endpoint, worker) = local_response(r#"{"data":[{"id":"new-refreshed-text","context_window":1048576,"max_output_tokens":131072}]}"#.to_owned(), "application/json");
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
        service.base_url = endpoint;
        service.auth = Authentication::LocalCredential {
            reference: "refresh-fixture".to_owned(),
        };
        document
            .models
            .profiles
            .get_mut("deepseek")
            .unwrap()
            .visible = false;
        manager.save_document(&document).unwrap();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("refresh-fixture".to_owned(), "fake-refresh-key".to_owned());
        let active = manager.resolve("deepseek").unwrap();
        manager.publish_current(Some(&active), true, None);
        let before = manager.document().unwrap();
        manager
            .execute_with_credentials(
                Command::DiscoverService("deepseek".to_owned()),
                &credentials,
            )
            .unwrap();
        assert_eq!(
            manager
                .execute_with_credentials(
                    Command::DiscoverService("deepseek".to_owned()),
                    &credentials
                )
                .err()
                .unwrap()
                .kind(),
            ManagementErrorKind::Busy
        );
        for _ in 0..100 {
            if manager.collect_catalog_with_credentials(&credentials) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        let request = worker.join().unwrap();
        assert!(request.starts_with("GET /v1/models "));
        let after = manager.document().unwrap();
        assert!(after.models.profiles["deepseek"] == before.models.profiles["deepseek"]);
        assert_eq!(after.models.default_profile, before.models.default_profile);
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "new-refreshed-text")
        );
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&active)
        );
        assert_eq!(manager.current_id.as_deref(), Some("deepseek"));
        assert!(
            manager.memory.catalogs["deepseek"]
                .updated_at_unix_seconds
                .is_some()
        );
    }

    #[test]
    fn snapshot_refresh_replaces_missing_fields_and_empty_catalog_without_deleting_profiles() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let before = manager.document().unwrap();
        for data in [
            serde_json::json!([{"id":"refreshed","context_window":90000,"effort":{"supported_levels":["low"]}}]),
            serde_json::json!([{"id":"refreshed"}]),
            serde_json::json!([]),
        ] {
            let scope = crate::model_catalog::CatalogScope::of(
                &before.models.services["strata"],
                &credentials,
            )
            .unwrap();
            let (sender, receiver) = tokio::sync::oneshot::channel();
            manager.catalog_job = Some(CatalogJob {
                span: tracing::Span::current(),
                populate: true,
                service: "strata".to_owned(),
                version: manager.snapshot.version(),
                scope,
                cancellation: TurnCancellation::new(),
                receiver,
            });
            sender
                .send(
                    crate::model_catalog::parse(&serde_json::json!({"data":data}))
                        .map_err(Into::into),
                )
                .ok();
            assert!(manager.collect_catalog_with_credentials(&credentials));
            let catalog = &manager.memory.catalogs["strata"];
            assert!(catalog.updated_at_unix_seconds.is_some());
            if data.as_array().unwrap().len() == 1 && data[0].get("context_window").is_none() {
                assert!(catalog.models[0].context.is_none());
                assert!(catalog.models[0].effort.is_none());
            }
            if data.as_array().unwrap().is_empty() {
                assert!(catalog.models.is_empty());
            }
            let after = manager.document().unwrap();
            for (id, profile) in &before.models.profiles {
                assert!(after.models.profiles[id] == *profile);
            }
            assert_eq!(after.models.default_profile, before.models.default_profile);
            assert!(
                after
                    .models
                    .profiles
                    .values()
                    .any(|profile| profile.model == "refreshed")
            );
        }
    }

    #[test]
    fn external_file_change_cannot_be_rebased_as_owned_catalog_population() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let document = manager.document().unwrap();
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["strata"],
            &credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.background_catalogs.push(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "strata".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        let mut external = document.clone();
        external
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .display_name = Some("external edit".to_owned());
        fs::write(&fixture.path, serde_json::to_vec(&external).unwrap()).unwrap();
        sender
            .send(
                crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"late-model"}]}))
                    .map_err(Into::into),
            )
            .ok();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(
            !manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "late-model")
        );
        assert!(!manager.memory.catalogs.contains_key("strata"));
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.catalog_errors["strata"])
                .contains("过期")
        );
    }

    #[test]
    fn bad_or_unreadable_config_never_accepts_refresh_or_repairs_it_implicitly() {
        for unreadable in [false, true] {
            let fixture = Fixture::new(Some(include_str!("../config.example.json")));
            let mut manager = fixture.management();
            let credentials = FakeCredentials::default();
            let document = manager.document().unwrap();
            let scope = crate::model_catalog::CatalogScope::of(
                &document.models.services["strata"],
                &credentials,
            )
            .unwrap();
            if unreadable {
                fs::remove_file(&fixture.path).unwrap();
                fs::create_dir(&fixture.path).unwrap();
            } else {
                fs::write(&fixture.path, b"broken-json").unwrap();
            }
            assert!(manager.reload_file().is_err());
            let (sender, receiver) = tokio::sync::oneshot::channel();
            manager.catalog_job = Some(CatalogJob {
                span: tracing::Span::current(),
                populate: true,
                service: "strata".to_owned(),
                version: manager.snapshot.version(),
                scope,
                cancellation: TurnCancellation::new(),
                receiver,
            });
            sender
                .send(
                    crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"late-model"}]}))
                        .map_err(Into::into),
                )
                .ok();
            assert!(manager.collect_catalog_with_credentials(&credentials));
            assert!(!manager.memory.catalogs.contains_key("strata"));
            assert!(
                clew::i18n::LocaleSnapshot::new("zh-Hans")
                    .unwrap()
                    .text(&manager.catalog_errors["strata"])
                    .contains("不可用")
            );
            assert!(
                manager
                    .execute_with_credentials(
                        Command::DiscoverService("strata".to_owned()),
                        &credentials
                    )
                    .is_err()
            );
            if unreadable {
                assert!(fixture.path.is_dir());
                fs::remove_dir(&fixture.path).unwrap();
            } else {
                assert_eq!(fs::read(&fixture.path).unwrap(), b"broken-json");
            }
        }
    }

    #[test]
    fn mixed_catalog_keeps_unknown_profiles_and_preserves_existing_audio_configuration() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
        service.base_url.clear();
        service.auth = Authentication::LocalCredential {
            reference: "m1-fixture".to_owned(),
        };
        document.models.profiles.get_mut("deepseek").unwrap().model = "mimo-v2.5-asr".to_owned();
        manager.save_document(&document).unwrap();
        let original = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"mimo-v2.6-flash"}, {"id":"mimo-v2.5-asr"},
            {"id":"mimo-v2.5-tts"}, {"id":"future-model"}
        ]}))
        .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(after.models.profiles["deepseek"] == original.models.profiles["deepseek"]);
        assert_eq!(
            after.models.default_profile,
            original.models.default_profile
        );
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "future-model")
        );
        assert!(
            after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "mimo-v2.6-flash")
        );
        assert!(
            !after
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "mimo-v2.5-tts")
        );
        assert_eq!(models.len(), 4);
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("m1-fixture".to_owned(), "fake-m1-key".to_owned());
        let view = manager.view_with_credentials(&credentials);
        let audio = view.rows.iter().find(|row| row.id == "deepseek").unwrap();
        assert!(audio.visible);
        assert!(
            audio
                .unavailable
                .as_ref()
                .map(test_text)
                .as_deref()
                .unwrap()
                .contains("文本输入")
        );
        assert!(!audio.reasoning_available);
        let unknown = view
            .rows
            .iter()
            .find(|row| row.label == "future-model")
            .unwrap();
        assert_eq!(
            unknown.metadata.applicability(),
            crate::model_metadata::Support::Unknown
        );
        assert!(!unknown.reasoning_available);
        assert!(unknown.unavailable.is_none());
        let selected = manager
            .resolve_choice(&ModelChoice {
                profile: unknown.id.clone(),
                version: view.version.clone(),
                reasoning: clew::ReasoningPolicy::Off,
                new_thread: false,
            })
            .unwrap();
        assert_eq!(selected.model, "future-model");
        assert!(
            manager
                .resolve_choice(&ModelChoice {
                    profile: "deepseek".to_owned(),
                    version: view.version,
                    reasoning: clew::ReasoningPolicy::Off,
                    new_thread: false
                })
                .err()
                .map(test_text)
                .unwrap()
                .contains("文本输入")
        );
    }

    #[test]
    fn modality_evidence_isolated_by_key_endpoint_and_backend_keeps_current_instance_running() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.auth = Authentication::LocalCredential {
            reference: "m1-scope".to_owned(),
        };
        service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
        service.base_url = "https://proxy.example/v1".to_owned();
        document.models.profiles.get_mut("deepseek").unwrap().model = "mimo-v2.6-flash".to_owned();
        manager.save_document(&document).unwrap();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("m1-scope".to_owned(), "fake-key-1".to_owned());
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["deepseek"],
            &credentials,
        )
        .unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"mimo-v2.6-flash","input_modalities":["audio"],"output_modalities":["text"]}]})).unwrap();
        manager.memory.catalogs.insert(
            "deepseek".to_owned(),
            crate::model_memory::Catalog {
                updated_at_unix_seconds: None,
                scope: manager
                    .memory
                    .catalog_scope(manager.store.path(), "deepseek", &scope),
                models,
            },
        );
        assert!(
            manager
                .metadata("deepseek", &credentials)
                .refusal()
                .is_some()
        );
        let active = manager.resolve("deepseek").unwrap();
        manager.publish_current(Some(&active), true, None);
        assert!(manager.can_submit().is_ok());
        credentials
            .0
            .borrow_mut()
            .insert("m1-scope".to_owned(), "fake-key-2".to_owned());
        assert_eq!(
            manager.metadata("deepseek", &credentials).applicability(),
            crate::model_metadata::Support::Unknown
        );
        credentials
            .0
            .borrow_mut()
            .insert("m1-scope".to_owned(), "fake-key-1".to_owned());
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .base_url = "https://another-proxy.example/v1".to_owned();
        manager.save_document(&document).unwrap();
        assert_eq!(
            manager.metadata("deepseek", &credentials).applicability(),
            crate::model_metadata::Support::Unknown
        );
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .base_url = "https://proxy.example/v1".to_owned();
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .backend = crate::app_config::ServiceBackend::Custom;
        manager.save_document(&document).unwrap();
        assert_eq!(
            manager.metadata("deepseek", &credentials).applicability(),
            crate::model_metadata::Support::Unknown
        );
        assert!(manager.can_submit().is_ok());
    }

    #[test]
    fn invalid_save_and_reload_have_typed_causes_and_preserve_accepted_configuration() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let bytes = fs::read(&fixture.path).unwrap();
        let mut draft = edit(&manager, "strata");
        draft.profile.context_window_tokens = 0;
        let error = manager
            .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
            .err()
            .unwrap();
        assert_eq!(error.kind(), ManagementErrorKind::InvalidConfiguration);
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
        fs::write(&fixture.path, b"broken").unwrap();
        assert_eq!(
            manager.execute(Command::Reload).err().unwrap().kind(),
            ManagementErrorKind::InvalidConfiguration
        );
        assert!(manager.resolve("strata").is_ok());
        fs::remove_file(&fixture.path).unwrap();
        fs::create_dir(&fixture.path).unwrap();
        assert_eq!(
            manager.execute(Command::Reload).err().unwrap().kind(),
            ManagementErrorKind::UnreadableConfiguration
        );
        assert!(manager.resolve("strata").is_ok());
        fs::remove_dir(&fixture.path).unwrap();
    }

    #[test]
    fn sdk_save_success_is_separate_from_safe_catalog_preparation_failure() {
        struct BrokenRead;
        impl CredentialStore for BrokenRead {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Err("shared raw fake-secret reason".to_owned())
            }
            fn create(&self, _: &str) -> Result<String, String> {
                Ok("local-reference".to_owned())
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                Ok(())
            }
        }
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut draft = edit(&manager, "deepseek");
        draft.secret = Some("fake-secret".to_owned());
        draft.service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        draft.service.auth = Authentication::LocalCredential {
            reference: String::new(),
        };
        draft.confirm_shared = true;
        let mut provider = provider_from_model(draft);
        provider.model = None;
        assert!(matches!(
            manager
                .execute_with_credentials(Command::SaveProvider(Box::new(provider)), &BrokenRead),
            Ok(Effect::ProviderSaved)
        ));
        assert!(
            manager.accepted.as_ref().unwrap().models.services["deepseek"].auth
                == Authentication::LocalCredential {
                    reference: "local-reference".to_owned()
                }
        );
        let view = manager.view_with_credentials(&BrokenRead);
        assert!(
            view.catalogs["deepseek"]
                .error
                .as_ref()
                .map(test_text)
                .as_deref()
                .unwrap()
                .contains("已保存")
        );
        assert!(
            !view.catalogs["deepseek"]
                .error
                .as_ref()
                .map(test_text)
                .as_deref()
                .unwrap()
                .contains("fake-secret")
        );
        assert!(!view.rows.iter().any(|row| {
            row.unavailable
                .as_ref()
                .map(test_text)
                .as_deref()
                .is_some_and(|text| text.contains("fake-secret"))
        }));
        assert!(manager.current_id.is_none());
    }
    use std::fs;

    struct Fixture {
        directory: PathBuf,
        path: PathBuf,
    }
    impl Fixture {
        fn new(contents: Option<&str>) -> Self {
            static NEXT_CASE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let case = NEXT_CASE.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir().join(format!(
                "model-management-{}-{stamp}-{case}",
                std::process::id()
            ));
            fs::create_dir(&directory).unwrap();
            let path = directory.join("config.json");
            if let Some(contents) = contents {
                fs::write(&path, contents).unwrap();
            }
            Self { directory, path }
        }
        fn management(&self) -> ModelManagement {
            let store = ConfigStore::new(&self.path, None).unwrap();
            let snapshot = store.load().unwrap();
            ModelManagement::new(store, snapshot)
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.directory).unwrap();
        }
    }
    #[derive(Default)]
    struct FakeCredentials(RefCell<BTreeMap<String, String>>);
    #[test]
    fn model_view_resolves_shared_credentials_per_service() {
        struct Count(std::cell::Cell<usize>);
        impl CredentialStore for Count {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                self.0.set(self.0.get() + 1);
                Ok(Some("fake".into()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        for count in [5, 140, 500] {
            let mut document: ConfigFile =
                serde_json::from_str(include_str!("../config.example.json")).unwrap();
            let mut service = document.models.services["deepseek"].clone();
            service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
            service.base_url.clear();
            service.extra_body = serde_json::json!({});
            service.auth = Authentication::LocalCredential {
                reference: "fixture-key".into(),
            };
            let mut profile = document.models.profiles["deepseek"].clone();
            profile.protocol = "responses".into();
            profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
            document.models.services = BTreeMap::from([("deepseek".into(), service)]);
            document.models.profiles.clear();
            document.models.default_profile = None;
            for index in 0..count {
                let mut p = profile.clone();
                p.model = format!("fixture-{index}");
                document.models.profiles.insert(format!("model-{index}"), p);
            }
            let fixture = Fixture::new(Some(&serde_json::to_string(&document).unwrap()));
            let manager = fixture.management();
            let credentials = Count(std::cell::Cell::new(0));
            let started = std::time::Instant::now();
            let view = manager.view_with_credentials(&credentials);
            assert_eq!(view.rows.len(), count);
            eprintln!(
                "view profiles={count} elapsed_us={} credential_reads={} rows={}",
                started.elapsed().as_micros(),
                credentials.0.get(),
                view.rows.len()
            );
            assert_eq!(
                credentials.0.get(),
                2,
                "availability and catalog scope each resolve once per service"
            );
        }
    }
    impl CredentialStore for FakeCredentials {
        fn read(&self, reference: &str) -> Result<Option<String>, String> {
            Ok(self.0.borrow().get(reference).cloned())
        }
        fn create(&self, secret: &str) -> Result<String, String> {
            let id = format!("new-test-key-{}", self.0.borrow().len());
            self.0.borrow_mut().insert(id.clone(), secret.to_owned());
            Ok(id)
        }
        fn delete(&self, reference: &str) -> Result<(), String> {
            self.0.borrow_mut().remove(reference);
            Ok(())
        }
    }
    fn configure_default(manager: &mut ModelManagement, id: &str) -> Result<(), Text> {
        let mut document = manager.document()?;
        document.models.default_profile = Some(id.to_owned());
        manager.save_document(&document)
    }
    fn provider_from_model(edit: ModelEdit) -> ProviderEdit {
        ProviderEdit {
            service: ServiceEdit {
                expected_version: edit.expected_version,
                id: edit.service_id,
                service: edit.service,
                secret: edit.secret,
                confirm_shared: edit.confirm_shared,
            },
            model: Some((edit.profile_id, edit.profile)),
        }
    }
    fn edit(manager: &ModelManagement, id: &str) -> ModelEdit {
        let view = manager.view();
        let document = view.document.unwrap();
        let profile = document.models.profiles[id].clone();
        ModelEdit {
            expected_version: view.version,
            profile_id: Some(id.to_owned()),
            service_id: Some(profile.service.clone()),
            service: document.models.services[&profile.service].clone(),
            profile,
            secret: None,
            confirm_shared: false,
        }
    }

    #[test]
    fn provider_save_updates_custom_target_and_preserves_other_profiles() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let original = manager.document().unwrap();
        let old = edit(&manager, "strata");
        let mut profile = old.profile;
        profile.model = "updated-model".to_owned();
        let effect = manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(ProviderEdit {
                    service: ServiceEdit {
                        expected_version: old.expected_version,
                        id: old.service_id,
                        service: old.service,
                        secret: None,
                        confirm_shared: false,
                    },
                    model: Some((old.profile_id, profile)),
                })),
                &FakeCredentials::default(),
            )
            .ok();
        assert!(matches!(effect, Some(Effect::ProviderSaved)));
        let saved = manager.document().unwrap();
        assert_eq!(saved.models.profiles["strata"].model, "updated-model");
        assert_eq!(
            saved.models.default_profile,
            original.models.default_profile
        );
        assert!(saved.models.profiles["deepseek"] == original.models.profiles["deepseek"]);
        assert!(manager.current_id.is_none());
    }

    fn provider_edit(manager: &ModelManagement) -> ProviderEdit {
        let old = edit(manager, "strata");
        ProviderEdit {
            service: ServiceEdit {
                expected_version: old.expected_version,
                id: old.service_id,
                service: old.service,
                secret: None,
                confirm_shared: false,
            },
            model: Some((old.profile_id, old.profile)),
        }
    }

    #[test]
    fn provider_target_and_failed_secret_save_leave_all_configuration_untouched() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = fs::read(&fixture.path).unwrap();
        let credentials = FakeCredentials::default();
        let mut draft = provider_edit(&manager);
        draft.model.as_mut().unwrap().0 = Some("deepseek".to_owned());
        assert!(
            manager
                .execute_with_credentials(Command::SaveProvider(Box::new(draft)), &credentials)
                .is_err()
        );
        let mut draft = provider_edit(&manager);
        draft.service.secret = Some("ephemeral-fake-key".to_owned());
        draft.service.service.auth = Authentication::LocalCredential {
            reference: "pending".to_owned(),
        };
        draft.model.as_mut().unwrap().1.max_output_tokens = 0;
        assert!(
            manager
                .execute_with_credentials(Command::SaveProvider(Box::new(draft)), &credentials)
                .is_err()
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
        assert!(credentials.0.borrow().is_empty());
    }

    #[test]
    fn automatic_budget_adoption_refresh_and_reload_preserve_manual_and_frozen_values() {
        use crate::app_config::BudgetMode;
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("budget-key".into(), "fake-budget-key".into());
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        service.extra_body = serde_json::json!({});
        service.auth = Authentication::LocalCredential {
            reference: "budget-key".into(),
        };
        let profile = document.models.profiles.get_mut("deepseek").unwrap();
        profile.model = "gpt-6.1-sol".into();
        profile.protocol = "responses".into();
        manager.save_document(&document).unwrap();
        let frozen = manager.resolve("deepseek").unwrap();
        let legacy = manager.document().unwrap().models.profiles["deepseek"].clone();
        let missing =
            crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"gpt-6.1-sol"}]}))
                .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &missing, "budget-scope")
            .unwrap();
        assert!(manager.document().unwrap().models.profiles["deepseek"] == legacy);
        manager
            .execute_with_credentials(Command::UseAutomaticBudget("deepseek".into()), &credentials)
            .unwrap();
        let adopted = manager.document().unwrap().models.profiles["deepseek"].clone();
        assert_eq!(adopted.context_window_tokens, 1_050_000);
        assert_eq!(adopted.context_mode, BudgetMode::Auto);
        assert_eq!(adopted.compact_threshold_mode, BudgetMode::Auto);
        let mut reopened = fixture.management();
        reopened
            .execute_with_credentials(Command::UseAutomaticBudget("deepseek".into()), &credentials)
            .unwrap();
        assert!(reopened.document().unwrap().models.profiles["deepseek"] == adopted);
        manager.reload_file().unwrap();
        assert_eq!(adopted.max_output_tokens, legacy.max_output_tokens);
        assert_eq!(frozen.context_window_tokens, legacy.context_window_tokens);
        let metadata = crate::model_catalog::parse(
            &serde_json::json!({"data":[{"id":"gpt-6.1-sol","context_length":900000}]}),
        )
        .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &metadata, "budget-scope")
            .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &missing, "budget-scope")
            .unwrap();
        let updated = manager.document().unwrap().models.profiles["deepseek"].clone();
        assert_eq!(updated.context_window_tokens, 900_000);
        assert_eq!(
            updated.compact_threshold_tokens,
            (900_000 - updated.output_reserve_tokens) * 4 / 5
        );
        let restored = fixture.management();
        assert!(restored.document().unwrap().models.profiles["deepseek"] == updated);
        assert_eq!(
            manager.resolve("deepseek").unwrap().context_window_tokens,
            900_000
        );
    }

    #[test]
    fn openai_working_policy_repairs_legacy_off_without_rewriting_saved_profile() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        service.extra_body = serde_json::json!({});
        let profile = document.models.profiles.get_mut("deepseek").unwrap();
        profile.protocol = "responses".into();
        profile.model = "gpt-6.1-sol".into();
        manager.save_document(&document).unwrap();
        assert_eq!(
            manager.resolve_working("deepseek").unwrap().reasoning,
            clew::ReasoningPolicy::ServiceDefault
        );
        let view = manager.view_with_credentials(&FakeCredentials::default());
        let row = view.rows.iter().find(|row| row.id == "deepseek").unwrap();
        assert!(row.reasoning_available);
        assert_eq!(row.working_reasoning, clew::ReasoningPolicy::ServiceDefault);
        assert_eq!(
            manager.document().unwrap().models.profiles["deepseek"].reasoning,
            clew::ReasoningPolicy::Off
        );
        let mut document = manager.document().unwrap();
        let profile = document.models.profiles.get_mut("deepseek").unwrap();
        profile.model = "unknown-openai-model".into();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        manager.save_document(&document).unwrap();
        let view = manager.view_with_credentials(&FakeCredentials::default());
        let row = view.rows.iter().find(|row| row.id == "deepseek").unwrap();
        assert!(row.reasoning_available);
        assert_eq!(row.working_reasoning, clew::ReasoningPolicy::ServiceDefault);
        assert!(view.capabilities["deepseek"].levels.is_empty());
    }

    #[test]
    fn glm_minimax_sdk_profiles_default_to_service_and_keep_unknown_catalog_members() {
        for (backend, model) in [
            ("glm_sdk", "glm-5.3"),
            ("minimax_sdk", "MiniMax-M3.1-Flash"),
        ] {
            let fixture = Fixture::new(Some(include_str!("../config.example.json")));
            let mut manager = fixture.management();
            let before = manager.document().unwrap();
            let mut document = before.clone();
            document.models.services.insert(
                "sdk".into(),
                serde_json::from_value(serde_json::json!({
                    "backend":backend,"auth":{"type":"bearer_env","variable":"SDK_FIXTURE_KEY"}
                }))
                .unwrap(),
            );
            manager.save_document(&document).unwrap();
            let models = crate::model_catalog::parse(
                &serde_json::json!({"data":[{"id":model},{"id":"unknown-text-id"}]}),
            )
            .unwrap();
            manager
                .populate_sdk_profiles("sdk", &models, "sdk-fixture")
                .unwrap();
            let after = manager.document().unwrap();
            assert!(
                before
                    .models
                    .profiles
                    .iter()
                    .all(|(id, p)| *p == after.models.profiles[id])
            );
            let profiles: Vec<_> = after
                .models
                .profiles
                .values()
                .filter(|p| p.service == "sdk")
                .collect();
            assert_eq!(profiles.len(), 2);
            assert!(profiles.iter().all(|p| p.protocol == "auto"
                && p.effective_protocol_label(&after.models.services["sdk"])
                    == "chat_completions"
                && p.reasoning == clew::ReasoningPolicy::ServiceDefault));
        }
    }

    #[test]
    fn kimi_sdk_profiles_skip_unverified_models_and_use_service_default() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        let mut document = before.clone();
        document.models.services.insert(
            "kimi".into(),
            serde_json::from_value(serde_json::json!({
                "backend":"kimi_sdk","auth":{"type":"bearer_env","variable":"KIMI_TEST_KEY"}
            }))
            .unwrap(),
        );
        manager.save_document(&document).unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"kimi-k3.1-pro"},{"id":"kimi-k3.1-pro-highspeed"},{"id":"kimi-k3"},
            {"id":"unknown-kimi"}
        ]}))
        .unwrap();
        manager
            .populate_sdk_profiles("kimi", &models, "kimi-fixture")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(
            before
                .models
                .profiles
                .iter()
                .all(|(id, p)| *p == after.models.profiles[id])
        );
        let profiles: Vec<_> = after
            .models
            .profiles
            .values()
            .filter(|p| p.service == "kimi")
            .collect();
        assert_eq!(profiles.len(), 3);
        assert!(profiles.iter().all(|p| p.protocol == "auto"
            && p.effective_protocol_label(&after.models.services["kimi"]) == "responses"
            && p.reasoning == clew::ReasoningPolicy::ServiceDefault));
    }

    #[test]
    fn opencode_go_profiles_follow_catalog_and_preserve_other_services() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        let mut document = before.clone();
        document.models.services.insert(
            "go".into(),
            serde_json::from_value(serde_json::json!({
                "backend":"opencode_go", "auth":{"type":"local_credential","reference":"go-fixture"}
            }))
            .unwrap(),
        );
        manager.save_document(&document).unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"catalog-dynamic-text-model"},
            {"id":"catalog-audio-model","input_modalities":["audio"]}
        ]}))
        .unwrap();
        manager
            .populate_sdk_profiles("go", &models, "go-test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(
            before
                .models
                .profiles
                .iter()
                .all(|(id, profile)| *profile == after.models.profiles[id])
        );
        assert_eq!(before.models.default_profile, after.models.default_profile);
        let profile = after
            .models
            .profiles
            .values()
            .find(|p| p.service == "go")
            .unwrap();
        assert_eq!(profile.model, "catalog-dynamic-text-model");
        assert_eq!(profile.protocol, "auto");
        assert_eq!(
            profile.effective_protocol_label(&after.models.services[&profile.service]),
            "responses"
        );
        assert_eq!(profile.reasoning, clew::ReasoningPolicy::ServiceDefault);
        assert_eq!(
            after
                .models
                .profiles
                .values()
                .filter(|p| p.service == "go")
                .count(),
            1
        );
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("go-fixture".into(), "fake-go-key".into());
        let view = manager.view_with_credentials(&credentials);
        let row = view.rows.iter().find(|row| row.service_id == "go").unwrap();
        assert!(row.unavailable.is_none());
        assert!(row.reasoning_available);
        assert_eq!(
            row.metadata.thinking.state,
            crate::model_metadata::Support::Unknown
        );
        assert!(view.capabilities[&row.id].levels.is_empty());
    }

    #[test]
    fn opencode_go_explicit_no_thinking_overrules_contradictory_effort() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::OpencodeGo;
        service.base_url.clear();
        let profile = document.models.profiles.get_mut("deepseek").unwrap();
        profile.protocol = "responses".into();
        let reported = crate::model_catalog::parse_go(&serde_json::json!({"data":[{
            "id":profile.model,
            "capabilities":{"reasoning":{"supported":false,"effort":["high"]}}
        }]}))
        .unwrap();
        let capability = ModelManagement::capability_for(service, profile, Some(&reported[0]));
        assert!(!capability.available);
        assert!(capability.levels.is_empty());
        assert!(capability.default_level.is_none());
    }

    #[test]
    fn mimo_responses_new_profiles_preserve_chat_unknown_models_and_override_defaults() {
        use crate::app_config::ServiceBackend;
        for backend in [ServiceBackend::MimoApiSdk, ServiceBackend::MimoTokenPlanSdk] {
            let fixture = Fixture::new(Some(include_str!("../config.example.json")));
            let mut manager = fixture.management();
            let mut document = manager.document().unwrap();
            let service = document.models.services.get_mut("deepseek").unwrap();
            service.backend = backend;
            service.base_url.clear();
            service.auth = Authentication::LocalCredential {
                reference: "mimo-responses-fixture".into(),
            };
            document.models.profiles.get_mut("deepseek").unwrap().model = "mimo-v2.6-pro".into();
            manager.save_document(&document).unwrap();
            let before = manager.document().unwrap();
            let models = crate::model_catalog::parse(&serde_json::json!({"data":[
                {"id":"mimo-v2.6-pro"}, {"id":"mimo-v2.6-flash"}, {"id":"mimo-v2.6-pro-ultraspeed"},
                {"id":"future-mimo-model"}, {"id":"mimo-v2.5"}
            ]}))
            .unwrap();
            manager
                .populate_sdk_profiles("deepseek", &models, "test-scope")
                .unwrap();
            let after = manager.document().unwrap();
            assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
            for model in ["mimo-v2.6-flash", "mimo-v2.6-pro-ultraspeed"] {
                let profile = after
                    .models
                    .profiles
                    .values()
                    .find(|p| p.model == model)
                    .unwrap();
                assert_eq!(profile.protocol, "auto");
                assert_eq!(
                    profile.effective_protocol_label(&after.models.services[&profile.service]),
                    "responses"
                );
                assert_eq!(profile.reasoning, clew::ReasoningPolicy::Off);
                let reported = crate::model_catalog::parse(&serde_json::json!({"data":[{
                    "id":model, "effort":{"supported_levels":["none","low","high"],"default_level":"high"}
                }]})).unwrap();
                let capability = ModelManagement::capability_for(
                    &after.models.services["deepseek"],
                    profile,
                    Some(&reported[0]),
                );
                assert!(capability.available);
                assert!(capability.levels.is_empty());
                assert!(capability.default_level.is_none());
            }
            for model in ["future-mimo-model", "mimo-v2.5"] {
                assert_eq!(
                    after
                        .models
                        .profiles
                        .values()
                        .find(|p| p.model == model)
                        .unwrap()
                        .effective_protocol_label(&after.models.services["deepseek"]),
                    "chat_completions"
                );
            }
            let credentials = FakeCredentials::default();
            credentials
                .0
                .borrow_mut()
                .insert("mimo-responses-fixture".into(), "fake-mimo-key".into());
            assert!(
                manager
                    .view_with_credentials(&credentials)
                    .rows
                    .iter()
                    .find(|row| row.label == "mimo-v2.6-flash")
                    .unwrap()
                    .reasoning_available
            );
            let mut document = after;
            document
                .models
                .services
                .get_mut("deepseek")
                .unwrap()
                .base_url = "https://example.org/v1".into();
            document
                .models
                .profiles
                .retain(|_, profile| profile.model != "mimo-v2.6-flash");
            manager.save_document(&document).unwrap();
            manager
                .populate_sdk_profiles("deepseek", &models, "override-scope")
                .unwrap();
            let after = manager.document().unwrap();
            assert_eq!(
                after
                    .models
                    .profiles
                    .values()
                    .find(|p| p.model == "mimo-v2.6-flash")
                    .unwrap()
                    .effective_protocol_label(&after.models.services["deepseek"]),
                "chat_completions"
            );
        }
    }

    #[test]
    fn deepseek_responses_new_profiles_preserve_explicit_chat_and_unknown_defaults() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url.clear();
        service.auth = Authentication::LocalCredential {
            reference: "deepseek-responses-fixture".into(),
        };
        document.models.profiles.get_mut("deepseek").unwrap().model = "deepseek-v4-pro".into();
        manager.save_document(&document).unwrap();
        let before = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"deepseek-v4-pro"}, {"id":"deepseek-flash"}, {"id":"unknown-deepseek-model"}
        ]}))
        .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
        let profile = after
            .models
            .profiles
            .values()
            .find(|p| p.model == "deepseek-flash")
            .unwrap();
        assert_eq!(profile.protocol, "auto");
        assert_eq!(
            profile.effective_protocol_label(&after.models.services[&profile.service]),
            "responses"
        );
        assert_eq!(profile.reasoning, clew::ReasoningPolicy::Off);
        assert_eq!(
            after
                .models
                .profiles
                .values()
                .find(|p| p.model == "unknown-deepseek-model")
                .unwrap()
                .effective_protocol_label(&after.models.services["deepseek"]),
            "chat_completions"
        );
        let capability =
            ModelManagement::capability_for(&after.models.services["deepseek"], profile, None);
        assert_eq!(capability.levels, ["none", "low", "high", "max"]);
        let reported = crate::model_catalog::parse(&serde_json::json!({"data":[{
            "id":"deepseek-flash", "effort":{"supported_levels":["medium","high"],"default_level":"medium"}
        }]})).unwrap();
        let capability = ModelManagement::capability_for(
            &after.models.services["deepseek"],
            profile,
            Some(&reported[0]),
        );
        assert_eq!(capability.levels, ["none", "high"]);
        assert!(capability.default_level.is_none());
        let mut chat = profile.clone();
        chat.protocol = "chat_completions".into();
        assert_eq!(
            ModelManagement::capability_for(&after.models.services["deepseek"], &chat, None,)
                .levels,
            ["low", "high", "max"]
        );
        let credentials = FakeCredentials::default();
        credentials.0.borrow_mut().insert(
            "deepseek-responses-fixture".into(),
            "fake-deepseek-key".into(),
        );
        let view = manager.view_with_credentials(&credentials);
        assert!(
            view.rows
                .iter()
                .find(|row| row.label == "deepseek-flash")
                .unwrap()
                .reasoning_available
        );

        let mut document = after;
        document
            .models
            .services
            .get_mut("deepseek")
            .unwrap()
            .base_url = "https://example.org/v1".into();
        document
            .models
            .profiles
            .retain(|_, profile| profile.model != "deepseek-flash");
        manager.save_document(&document).unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "other-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert_eq!(
            after
                .models
                .profiles
                .values()
                .find(|p| p.model == "deepseek-flash")
                .unwrap()
                .effective_protocol_label(&after.models.services["deepseek"]),
            "chat_completions"
        );
    }

    #[test]
    fn openai_sdk_catalog_profiles_use_responses_and_preserve_existing_settings() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        service.extra_body = serde_json::json!({});
        let profile = document.models.profiles.get_mut("deepseek").unwrap();
        profile.protocol = "responses".to_owned();
        profile.model = "gpt-5.4".to_owned();
        manager.save_document(&document).unwrap();
        let before = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":"gpt-5.4", "context_window":8192},
            {"id":"gpt-4.1"},
            {"id":"text-embedding-3-small"},
            {"id":"unknown-openai-model"},
            {"id":"audio-only", "input_modalities":["audio"]}
        ]}))
        .unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
        assert_eq!(before.models.default_profile, after.models.default_profile);
        assert!(
            !after
                .models
                .profiles
                .values()
                .any(|p| matches!(p.model.as_str(), "text-embedding-3-small" | "audio-only"))
        );
        let added = after
            .models
            .profiles
            .values()
            .find(|p| p.model == "gpt-4.1")
            .unwrap();
        assert_eq!(added.protocol, "auto");
        assert_eq!(
            added.effective_protocol_label(&after.models.services[&added.service]),
            "responses"
        );
        assert_eq!(added.context_window_tokens, 1_047_576);
        assert_eq!(added.max_output_tokens, 8192);
        assert_eq!(added.reasoning, clew::ReasoningPolicy::ServiceDefault);
        let unknown = after
            .models
            .profiles
            .values()
            .find(|p| p.model == "unknown-openai-model")
            .unwrap();
        assert_eq!(unknown.protocol, "auto");
        assert_eq!(
            unknown.effective_protocol_label(&after.models.services[&unknown.service]),
            "responses"
        );
        assert_eq!(unknown.reasoning, clew::ReasoningPolicy::ServiceDefault);
        assert_eq!(unknown.context_window_tokens, 262144);
        assert_eq!(
            crate::model_metadata::project(
                &after.models.services["deepseek"],
                &unknown.model,
                None
            )
            .applicability_for("responses"),
            crate::model_metadata::Support::Unknown
        );
    }

    #[test]
    fn sdk_initial_budgets_use_limits_without_overwriting_existing_defaults() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url.clear();
        // The old profile's default-looking values remain user-owned.
        let old = document.models.profiles.get_mut("deepseek").unwrap();
        old.context_window_tokens = DEFAULT_CONTEXT_TOKENS;
        old.max_output_tokens = DEFAULT_OUTPUT_TOKENS;
        old.output_reserve_tokens = DEFAULT_OUTPUT_TOKENS;
        old.compact_threshold_tokens = (DEFAULT_CONTEXT_TOKENS - DEFAULT_OUTPUT_TOKENS) * 4 / 5;
        manager.save_document(&document).unwrap();
        let before = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id":before.models.profiles["deepseek"].model, "context_window":8192, "max_output_tokens":2048},
            {"id":"deepseek-flash"},
            {"id":"small-text", "context_window":8192, "max_output_tokens":2048},
            {"id":"large-text", "context_window":1048576, "max_output_tokens":393216}
        ]})).unwrap();
        manager
            .populate_sdk_profiles("deepseek", &models, "test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(before.models.profiles["deepseek"] == after.models.profiles["deepseek"]);
        assert_eq!(before.models.default_profile, after.models.default_profile);
        for (id, context, output) in [
            ("deepseek-flash", 1_048_576, 8192),
            ("small-text", 8192, 2048),
            ("large-text", 1_048_576, 8192),
        ] {
            let profile = after
                .models
                .profiles
                .values()
                .find(|p| p.model == id)
                .unwrap();
            assert_eq!(
                (profile.context_window_tokens, profile.max_output_tokens),
                (context, output)
            );
            assert_eq!(profile.output_reserve_tokens, output);
            assert_eq!(profile.compact_threshold_tokens, (context - output) * 4 / 5);
        }
        let row = manager
            .view()
            .rows
            .into_iter()
            .find(|row| row.label == "deepseek-flash")
            .unwrap();
        assert_eq!(row.capacity.context, Some(1048576));
        assert!(row.capacity.context_source.contains("官方参考"));
    }

    #[test]
    fn sdk_profile_preparation_uses_catalog_metadata_then_defaults_and_preserves_existing() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = manager.document().unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[
            {"id": before.models.profiles["deepseek"].model, "context_length":999999, "max_output_tokens":1},
            {"id":"catalog-metadata","context_length":131072,"max_output_tokens":8192},
            {"id":"catalog-defaults"}
        ]})).unwrap();
        let service = before.models.profiles["deepseek"].service.clone();
        manager
            .populate_sdk_profiles(&service, &models, "test-scope")
            .unwrap();
        let after = manager.document().unwrap();
        assert!(after.models.profiles["deepseek"] == before.models.profiles["deepseek"]);
        assert_eq!(after.models.default_profile, before.models.default_profile);
        let metadata = after
            .models
            .profiles
            .values()
            .find(|p| p.model == "catalog-metadata")
            .unwrap();
        assert_eq!(
            (metadata.context_window_tokens, metadata.max_output_tokens),
            (131072, 8192)
        );
        let defaults = after
            .models
            .profiles
            .values()
            .find(|p| p.model == "catalog-defaults")
            .unwrap();
        assert_eq!(
            (defaults.context_window_tokens, defaults.max_output_tokens),
            (262144, 8192)
        );
        assert_eq!(defaults.compact_threshold_tokens, (262144 - 8192) * 4 / 5);
        assert_eq!(metadata.compact_threshold_tokens, (131072 - 8192) * 4 / 5);
        assert!(defaults.visible);
        assert_eq!(defaults.reasoning, clew::ReasoningPolicy::Off);
        assert!(manager.current_id.is_none());
        let bytes = fs::read(&fixture.path).unwrap();
        let invalid = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"invalid","context_length":1,"max_output_tokens":200}]})).unwrap();
        assert!(
            manager
                .populate_sdk_profiles(&service, &invalid, "test-scope")
                .is_ok()
        );
        assert!(
            !manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "invalid")
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
    }

    fn local_response(
        body: String,
        content_type: &'static str,
    ) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(std::time::Duration::from_secs(5)))
                .unwrap();
            let mut bytes = Vec::new();
            loop {
                let mut buffer = [0; 4096];
                let count = stream.read(&mut buffer).unwrap();
                assert!(count > 0);
                bytes.extend_from_slice(&buffer[..count]);
                if let Some(offset) = bytes.windows(4).position(|v| v == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&bytes[..offset]);
                    let length = headers
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .and_then(|v| v.trim().parse::<usize>().ok())
                        })
                        .unwrap_or(0);
                    if bytes.len() >= offset + 4 + length {
                        break;
                    }
                }
            }
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
            String::from_utf8(bytes).unwrap()
        });
        (url, handle)
    }

    #[tokio::test]
    async fn draft_probe_uses_ephemeral_key_and_leaves_configuration_and_credentials_untouched() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let before = fs::read(&fixture.path).unwrap();
        let credentials = FakeCredentials::default();
        let answer = format!(
            "data: {}\n\ndata: [DONE]\n\n",
            serde_json::json!({"choices":[{"index":0,"delta":{"content":"391"},"finish_reason":"stop"}]})
        );
        let (url, server) = local_response(answer, "text/event-stream");
        let mut draft = provider_edit(&manager);
        draft.service.service.base_url = url;
        draft.service.service.auth = Authentication::LocalCredential {
            reference: "pending".to_owned(),
        };
        draft.service.secret = Some("only-memory-key".to_owned());
        assert!(
            manager
                .execute_with_credentials(
                    Command::ProbeProvider {
                        edit: Box::new(draft),
                        revision: 42
                    },
                    &credentials
                )
                .is_ok()
        );
        assert!(manager.view().draft_probe.unwrap().running);
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            if manager.collect_draft_probe_with_credentials(&credentials) {
                break;
            }
        }
        let result = manager.view().draft_probe.unwrap();
        assert_eq!(result.revision, 42);
        assert!(!result.running);
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(result.result.as_ref().unwrap())
                .contains("通过"),
            "{:?}",
            result.result
        );
        let request = server.join().unwrap();
        assert!(request.contains("only-memory-key"));
        assert!(!request.contains("read_file"));
        assert_eq!(fs::read(&fixture.path).unwrap(), before);
        assert!(credentials.0.borrow().is_empty());
        assert!(manager.current_id.is_none());
        manager.execute(Command::CancelActivity).unwrap();
        assert!(manager.view().draft_probe.is_none());
    }

    #[tokio::test]
    async fn sdk_provider_save_runs_background_directory_and_adds_profiles_without_apply() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let (url, server) = local_response(
            serde_json::json!({"data":[{"id":"real-directory-id"}]}).to_string(),
            "application/json",
        );
        let mut service = manager.document().unwrap().models.services["deepseek"].clone();
        service.base_url = url;
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.auth = Authentication::LocalCredential {
            reference: "pending".to_owned(),
        };
        assert!(matches!(
            manager
                .execute_with_credentials(
                    Command::SaveProvider(Box::new(ProviderEdit {
                        service: ServiceEdit {
                            expected_version: manager.snapshot.version(),
                            id: Some("deepseek".to_owned()),
                            service,
                            secret: Some("sdk-fake-key".to_owned()),
                            confirm_shared: true
                        },
                        model: None,
                    })),
                    &credentials
                )
                .unwrap(),
            Effect::ProviderSaved
        ));
        assert!(manager.view_with_credentials(&credentials).catalogs["deepseek"].loading);
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            if manager.collect_catalog_with_credentials(&credentials) {
                break;
            }
        }
        assert!(server.join().unwrap().starts_with("GET /v1/models"));
        assert!(
            manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|p| p.model == "real-directory-id")
        );
        assert!(manager.current_id.is_none());
    }

    #[test]
    fn draft_probe_queued_result_is_rejected_after_cancel_version_or_credential_change() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        for change in ["cancel", "version", "credential"] {
            let mut service = manager.document().unwrap().models.services["strata"].clone();
            service.auth = Authentication::LocalCredential {
                reference: "probe-scope".to_owned(),
            };
            credentials
                .0
                .borrow_mut()
                .insert("probe-scope".to_owned(), "captured-key".to_owned());
            let (sender, receiver) = tokio::sync::oneshot::channel();
            sender.send(Ok("测试通过".into())).unwrap();
            manager.draft_probe = Some(DraftProbeView {
                revision: 99,
                running: true,
                result: None,
            });
            manager.draft_probe_job = Some(DraftProbeJob {
                span: tracing::Span::current(),
                auth_service: service,
                auth: clew::ModelAuth::Bearer("captured-key".to_owned()),
                draft_secret: false,
                revision: 99,
                version: manager.snapshot.version(),
                cancellation: TurnCancellation::new(),
                receiver,
            });
            match change {
                "cancel" => {
                    manager.execute(Command::CancelActivity).unwrap();
                    assert!(manager.draft_probe.is_none());
                    assert!(!manager.collect_draft_probe_with_credentials(&credentials));
                }
                "version" => {
                    let mut document = manager.document().unwrap();
                    document
                        .models
                        .profiles
                        .get_mut("strata")
                        .unwrap()
                        .display_name = Some("new name".to_owned());
                    manager.save_document(&document).unwrap();
                    assert!(manager.collect_draft_probe_with_credentials(&credentials));
                    assert!(
                        clew::i18n::LocaleSnapshot::new("zh-Hans")
                            .unwrap()
                            .text(
                                manager
                                    .draft_probe
                                    .as_ref()
                                    .unwrap()
                                    .result
                                    .as_ref()
                                    .unwrap()
                            )
                            .contains("过期")
                    );
                }
                _ => {
                    credentials
                        .0
                        .borrow_mut()
                        .insert("probe-scope".to_owned(), "replacement-key".to_owned());
                    assert!(manager.collect_draft_probe_with_credentials(&credentials));
                    assert!(
                        clew::i18n::LocaleSnapshot::new("zh-Hans")
                            .unwrap()
                            .text(
                                manager
                                    .draft_probe
                                    .as_ref()
                                    .unwrap()
                                    .result
                                    .as_ref()
                                    .unwrap()
                            )
                            .contains("过期")
                    );
                }
            }
        }
    }

    #[test]
    fn background_sdk_directory_rejects_stale_version_and_preserves_saved_service() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.auth = Authentication::LocalCredential {
            reference: "sdk-scope".to_owned(),
        };
        credentials
            .0
            .borrow_mut()
            .insert("sdk-scope".to_owned(), "fake-key".to_owned());
        manager.save_document(&document).unwrap();
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["deepseek"],
            &credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        sender
            .send(Ok(crate::model_catalog::parse(
                &serde_json::json!({"data":[{"id":"late-directory-model"}]}),
            )
            .unwrap()))
            .ok()
            .unwrap();
        manager.background_catalogs.push(CatalogJob {
            span: tracing::Span::current(),
            populate: true,
            service: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        document
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .display_name = Some("outside-update".to_owned());
        manager.save_document(&document).unwrap();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(
            !manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|p| p.model == "late-directory-model")
        );
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&manager.catalog_errors["deepseek"])
                .contains("过期")
        );
        assert!(
            manager.document().unwrap().models.services["deepseek"]
                == document.models.services["deepseek"]
        );
    }

    #[tokio::test]
    async fn draft_probe_freezes_credentials_once_and_binds_scope_to_the_wire_key() {
        struct RotatingCredentials(std::cell::Cell<u32>);
        impl CredentialStore for RotatingCredentials {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                let count = self.0.get() + 1;
                self.0.set(count);
                Ok(Some(format!("wire-key-{count}")))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                panic!("probe must not persist");
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                panic!("probe must not persist");
            }
        }
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = RotatingCredentials(std::cell::Cell::new(0));
        let answer = format!(
            "data: {}\n\ndata: [DONE]\n\n",
            serde_json::json!({"choices":[{"index":0,"delta":{"content":"391"},"finish_reason":"stop"}]})
        );
        let (url, server) = local_response(answer, "text/event-stream");
        let mut draft = provider_edit(&manager);
        draft.service.service.base_url = url;
        draft.service.service.auth = Authentication::LocalCredential {
            reference: "rotating".to_owned(),
        };
        manager
            .execute_with_credentials(
                Command::ProbeProvider {
                    edit: Box::new(draft),
                    revision: 10,
                },
                &credentials,
            )
            .unwrap();
        assert_eq!(credentials.0.get(), 1);
        assert!(
            manager.draft_probe_job.as_ref().unwrap().auth
                == clew::ModelAuth::Bearer("wire-key-1".to_owned())
        );
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            if manager.collect_draft_probe_with_credentials(&credentials) {
                break;
            }
        }
        assert!(server.join().unwrap().contains("wire-key-1"));
        assert!(
            clew::i18n::LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(
                    manager
                        .draft_probe
                        .as_ref()
                        .unwrap()
                        .result
                        .as_ref()
                        .unwrap()
                )
                .contains("过期")
        );
    }

    #[test]
    fn draft_probe_refuses_external_file_change_before_network_start() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let draft = provider_edit(&manager);
        let mut changed = manager.document().unwrap();
        changed
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .display_name = Some("external change".to_owned());
        fs::write(&fixture.path, serde_json::to_vec(&changed).unwrap()).unwrap();
        assert!(
            manager
                .execute_with_credentials(
                    Command::ProbeProvider {
                        edit: Box::new(draft),
                        revision: 5
                    },
                    &FakeCredentials::default()
                )
                .is_err()
        );
        assert!(manager.draft_probe_job.is_none());
    }

    #[tokio::test]
    async fn explicit_sdk_directory_retry_adds_profiles_without_configuration_overlay() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let (url, server) = local_response(
            serde_json::json!({"data":[{"id":"retry-real-model"}]}).to_string(),
            "application/json",
        );
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.base_url = url;
        service.auth = Authentication::LocalCredential {
            reference: "retry-key".to_owned(),
        };
        credentials
            .0
            .borrow_mut()
            .insert("retry-key".to_owned(), "fake-sdk-key".to_owned());
        document
            .models
            .profiles
            .retain(|_, profile| profile.service != "deepseek");
        document.models.default_profile = None;
        manager.save_document(&document).unwrap();
        assert!(
            !manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.service == "deepseek")
        );
        manager
            .execute_with_credentials(
                Command::DiscoverService("deepseek".to_owned()),
                &credentials,
            )
            .unwrap();
        assert!(manager.catalog_job.as_ref().unwrap().populate);
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            if manager.collect_catalog_with_credentials(&credentials) {
                break;
            }
        }
        assert!(server.join().unwrap().starts_with("GET /v1/models"));
        assert!(
            manager
                .document()
                .unwrap()
                .models
                .profiles
                .values()
                .any(|profile| profile.model == "retry-real-model")
        );
        assert!(manager.current_id.is_none());
        assert!(manager.document().unwrap().models.default_profile.is_none());
    }

    #[test]
    fn startup_restores_last_success_without_default_but_explicit_and_default_have_priority() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        document.models.default_profile = None;
        manager.save_document(&document).unwrap();
        assert!(manager.selection(None).unwrap().is_none());
        let snapshot = ModelSnapshot::prepare_with_credentials(
            manager.resolve("strata").unwrap(),
            &FakeCredentials::default(),
        )
        .unwrap();
        manager.remember_selection(&snapshot);
        let bytes = fs::read(&fixture.path).unwrap();
        drop(manager);
        let mut restored = fixture.management();
        assert_eq!(
            restored.selection(None).unwrap().unwrap().profile_name,
            "strata"
        );
        assert_eq!(
            restored
                .selection(Some("deepseek"))
                .unwrap()
                .unwrap()
                .profile_name,
            "deepseek"
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), bytes);
        configure_default(&mut restored, "deepseek").unwrap();
        assert_eq!(
            restored.selection(None).unwrap().unwrap().profile_name,
            "deepseek"
        );
        document.models.profiles.remove("strata");
        restored.save_document(&document).unwrap();
        assert!(restored.selection(None).unwrap().is_none());
    }
    #[test]
    fn custom_responses_capability_prefers_catalog_then_model_declaration_and_keeps_unknown() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let manager = fixture.management();
        let document = manager.accepted.as_ref().unwrap();
        let service = &document.models.services["strata"];
        let mut profile = document.models.profiles["strata-responses"].clone();
        let unknown = ModelManagement::capability_for(service, &profile, None);
        assert!(unknown.available);
        assert!(unknown.levels.is_empty());
        assert!(unknown.note.is_some());
        profile.responses_reasoning_levels = vec!["medium".into(), "high".into()];
        let declared = ModelManagement::capability_for(service, &profile, None);
        assert_eq!(declared.levels, ["medium", "high"]);
        assert!(declared.default_level.is_none());
        let actual = crate::model_catalog::parse(&serde_json::json!({"data":[{
            "id":profile.model, "effort":{"supported_levels":["low","xhigh"],"default_level":"low"}
        }]}))
        .unwrap();
        let catalog = ModelManagement::capability_for(service, &profile, Some(&actual[0]));
        assert_eq!(catalog.levels, ["low", "xhigh"]);
        assert_eq!(catalog.default_level.as_deref(), Some("low"));
        let chat = &document.models.profiles["strata"];
        assert!(!ModelManagement::capability_for(service, chat, None).available);
    }

    #[test]
    fn memory_survives_restart_but_scopes_key_endpoint_backend_source_and_model_identity() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("memory-ref".to_owned(), "fake-memory-secret-123".to_owned());
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        let service = document.models.services.get_mut("strata").unwrap();
        service.auth = Authentication::LocalCredential {
            reference: "memory-ref".to_owned(),
        };
        service.reasoning = Some(clew::ReasoningDeclaration {
            dialect: clew::ReasoningDialect::Mimo,
            supported_levels: Vec::new(),
        });
        manager.save_document(&document).unwrap();
        let config_bytes = fs::read(&fixture.path).unwrap();
        let mut model = manager.resolve("strata").unwrap();
        model.reasoning = clew::ReasoningPolicy::Enabled { effort: None };
        let snapshot =
            ModelSnapshot::prepare_with_credentials(model.clone(), &credentials).unwrap();
        manager.remember_selection(&snapshot);
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["strata"],
            &credentials,
        )
        .unwrap();
        let models=crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"cached-after-restart","context_length":131072,"max_output_tokens":8192}]})).unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: false,
            service: "strata".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender.send(Ok(models)).ok();
        assert!(manager.collect_catalog_with_credentials(&credentials));
        let bytes = manager.store.load_model_state().unwrap().unwrap();
        let encoded = String::from_utf8(bytes.clone()).unwrap();
        assert!(
            !encoded.contains("fake-memory-secret-123")
                && !encoded.contains("memory-ref")
                && !encoded.contains("Bearer")
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), config_bytes);
        drop(manager);
        let mut restarted = fixture.management();
        assert_eq!(
            restarted.remembered_policy("strata", &credentials),
            Some(model.reasoning.clone())
        );
        assert_eq!(
            restarted.memory.catalogs["strata"].models[0].id,
            "cached-after-restart"
        );
        restarted.publish_current(
            Some(&restarted.resolve("strata").unwrap()),
            false,
            Some(&"mock assembly failure".into()),
        );
        assert_eq!(restarted.store.load_model_state().unwrap().unwrap(), bytes);
        let failed = ModelChoice {
            profile: "strata".to_owned(),
            version: restarted.snapshot.version(),
            reasoning: clew::ReasoningPolicy::Enabled {
                effort: Some("high".to_owned()),
            },
            new_thread: false,
        };
        assert!(restarted.resolve_choice(&failed).is_err());
        assert_eq!(restarted.store.load_model_state().unwrap().unwrap(), bytes);
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["strata"],
            &credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let cancellation = TurnCancellation::new();
        cancellation.cancel();
        restarted.catalog_job = Some(CatalogJob {
            span: tracing::Span::current(),
            populate: false,
            service: "strata".to_owned(),
            version: restarted.snapshot.version(),
            scope,
            cancellation,
            receiver,
        });
        sender.send(Ok(Vec::new())).ok();
        assert!(restarted.collect_catalog_with_credentials(&credentials));
        assert_eq!(restarted.store.load_model_state().unwrap().unwrap(), bytes);
        credentials
            .0
            .borrow_mut()
            .insert("memory-ref".to_owned(), "rotated-fake-key".to_owned());
        assert!(
            restarted
                .remembered_policy("strata", &credentials)
                .is_none()
        );
        let rotated_scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["strata"],
            &credentials,
        )
        .unwrap();
        assert_ne!(
            restarted.memory.catalogs["strata"].scope,
            restarted
                .memory
                .catalog_scope(restarted.store.path(), "strata", &rotated_scope)
        );
        credentials
            .0
            .borrow_mut()
            .insert("memory-ref".to_owned(), "fake-memory-secret-123".to_owned());
        for variant in 0..6 {
            let mut changed = document.clone();
            match variant {
                0 => changed
                    .models
                    .services
                    .get_mut("strata")
                    .unwrap()
                    .base_url
                    .push_str("/other"),
                1 => {
                    changed.models.services.get_mut("strata").unwrap().backend =
                        crate::app_config::ServiceBackend::MimoTokenPlanSdk
                }
                2 => changed
                    .models
                    .profiles
                    .get_mut("strata")
                    .unwrap()
                    .model
                    .push_str("-other"),
                3 => {
                    let profile = changed.models.profiles.remove("strata").unwrap();
                    changed
                        .models
                        .profiles
                        .insert("renamed-profile".to_owned(), profile);
                }
                4 => {
                    let service = changed.models.services.remove("strata").unwrap();
                    changed
                        .models
                        .services
                        .insert("renamed-service".to_owned(), service);
                    for profile in changed.models.profiles.values_mut() {
                        if profile.service == "strata" {
                            profile.service = "renamed-service".to_owned();
                        }
                    }
                }
                _ => {
                    changed.models.profiles.get_mut("strata").unwrap().reasoning =
                        clew::ReasoningPolicy::ServiceDefault
                }
            }
            if variant == 1 {
                changed.models.services.get_mut("strata").unwrap().reasoning = None;
                changed
                    .models
                    .services
                    .get_mut("strata")
                    .unwrap()
                    .extra_body = serde_json::json!({});
                for profile in changed
                    .models
                    .profiles
                    .values_mut()
                    .filter(|profile| profile.service == "strata")
                {
                    profile.protocol = "chat_completions".to_owned();
                }
            }
            let mut candidate = fixture.management();
            candidate.save_document(&changed).unwrap();
            assert!(
                candidate
                    .remembered_policy(
                        if variant == 3 {
                            "renamed-profile"
                        } else {
                            "strata"
                        },
                        &credentials
                    )
                    .is_none()
            );
            candidate.save_document(&document).unwrap();
        }
        let other = Fixture::new(Some(std::str::from_utf8(&config_bytes).unwrap()));
        let other_store = ConfigStore::new(&other.path, None).unwrap();
        other_store
            .save_model_state(&other_store.load().unwrap(), None, &bytes)
            .unwrap();
        assert!(
            other
                .management()
                .remembered_policy("strata", &credentials)
                .is_none()
        );
        let mut renamed = document.clone();
        renamed
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .display_name = Some("新展示名".to_owned());
        renamed
            .models
            .services
            .get_mut("strata")
            .unwrap()
            .display_name = Some("新接入名称".to_owned());
        let mut candidate = fixture.management();
        candidate.save_document(&renamed).unwrap();
        assert_eq!(
            candidate.remembered_policy("strata", &credentials),
            Some(model.reasoning)
        );
    }
    #[test]
    fn custom_deletion_rebuilds_corrupt_cache_without_losing_unrelated_state() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.memory.preferences.insert(
            "deepseek".into(),
            crate::model_memory::Preference {
                scope: "scope".into(),
                policy: clew::ReasoningPolicy::Off,
            },
        );
        manager.persist_memory();
        manager
            .store
            .save_model_cache(&manager.snapshot, None, b"broken cache")
            .unwrap();
        manager
            .execute(Command::DisconnectService {
                service: "strata".into(),
            })
            .unwrap();
        assert!(manager.pending_memory_cleanup.is_empty());
        assert!(manager.memory_notice.is_none());
        let restored = fixture.management();
        assert!(restored.memory.preferences.contains_key("deepseek"));
        assert!(restored.memory.catalogs.is_empty());
        assert!(restored.memory_notice.is_none());
    }
    #[test]
    fn catalog_cache_without_its_state_is_not_adopted() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.memory.catalogs.insert(
            "strata".into(),
            crate::model_memory::Catalog {
                scope: "old-salt-scope".into(),
                models: Vec::new(),
                updated_at_unix_seconds: None,
            },
        );
        manager.persist_cache();
        let old_state = manager.memory.encode().unwrap();
        fs::remove_file(fixture.path.with_file_name("config.json.model-state.json")).unwrap();
        let restored = fixture.management();
        assert!(restored.memory.catalogs.is_empty());
        assert_ne!(restored.memory.encode().unwrap(), old_state);
    }
    #[test]
    fn corrupt_or_missing_catalog_cache_preserves_model_state_and_salt() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.memory.preferences.insert(
            "strata".into(),
            crate::model_memory::Preference {
                scope: "scope".into(),
                policy: clew::ReasoningPolicy::Off,
            },
        );
        manager.memory.last_selection = Some(crate::model_memory::LastSelection {
            profile: "strata".into(),
            scope: "scope".into(),
        });
        manager.persist_memory();
        let state = manager.memory.encode().unwrap();
        let value: serde_json::Value = serde_json::from_slice(&state).unwrap();
        assert!(value.get("catalogs").is_none());
        let cache: serde_json::Value =
            serde_json::from_slice(&manager.memory.encode_cache().unwrap()).unwrap();
        assert!(cache.get("salt").is_none());
        assert!(cache.get("preferences").is_none());
        assert!(cache.get("last_selection").is_none());
        manager
            .store
            .save_model_cache(&manager.snapshot, None, b"broken cache")
            .unwrap();
        let restored = fixture.management();
        assert_eq!(restored.memory.encode().unwrap(), state);
        assert!(restored.memory.catalogs.is_empty());
        assert!(restored.memory_notice.is_some());
        fs::remove_file(fixture.path.with_file_name("config.json.model-cache.json")).unwrap();
        let restored = fixture.management();
        assert_eq!(restored.memory.encode().unwrap(), state);
        assert!(restored.memory_notice.is_none());
    }
    #[test]
    fn memory_corruption_and_write_failure_do_not_break_configuration_or_model_selection() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let manager = fixture.management();
        let config = fs::read(&fixture.path).unwrap();
        manager
            .store
            .save_model_state(&manager.snapshot, None, b"broken cache")
            .unwrap();
        drop(manager);
        let mut manager = fixture.management();
        assert!(
            manager
                .view()
                .memory_notice
                .as_ref()
                .map(test_text)
                .as_deref()
                .unwrap()
                .contains("损坏")
        );
        let snapshot = ModelSnapshot::prepare_with_credentials(
            manager.resolve("strata").unwrap(),
            &FakeCredentials::default(),
        )
        .unwrap();
        manager.remember_selection(&snapshot);
        assert!(manager.memory_notice.is_none());
        assert_eq!(fs::read(&fixture.path).unwrap(), config);
        fs::write(
            fixture.path.with_file_name("config.json.model-state.json"),
            b"another instance changed cache",
        )
        .unwrap();
        manager.remember_selection(&snapshot);
        assert_eq!(
            manager.memory_notice.as_ref().map(test_text),
            Some(test_text(messages::management_memory_unsaved()))
        );
        assert!(manager.resolve("strata").is_ok());
        assert_eq!(fs::read(&fixture.path).unwrap(), config);
        let bound = ConfigStore::new(&fixture.path, Some(&fixture.directory)).unwrap();
        let mut readonly = ModelManagement::new(bound, manager.snapshot.clone());
        readonly.remember_selection(&snapshot);
        assert!(readonly.memory_notice.is_some());
        assert!(readonly.resolve("strata").is_ok());
    }

    #[test]
    fn working_thinking_is_committed_only_with_current_and_never_changes_startup_default() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        document
            .models
            .services
            .get_mut("strata")
            .unwrap()
            .reasoning = Some(clew::ReasoningDeclaration {
            dialect: clew::ReasoningDialect::Mimo,
            supported_levels: Vec::new(),
        });
        manager.save_document(&document).unwrap();
        let original = fs::read(&fixture.path).unwrap();
        let default = manager
            .accepted
            .as_ref()
            .unwrap()
            .models
            .default_profile
            .clone();
        let choice = ModelChoice {
            profile: "strata".to_owned(),
            version: manager.snapshot.version(),
            reasoning: clew::ReasoningPolicy::Enabled { effort: None },
            new_thread: false,
        };
        let model = manager.resolve_choice(&choice).unwrap();
        assert!(!manager.memory.preferences.contains_key("strata"));
        let snapshot =
            ModelSnapshot::prepare_with_credentials(model.clone(), &FakeCredentials::default())
                .unwrap();
        manager.remember_selection(&snapshot);
        manager.publish_current(Some(&model), false, None);
        assert_eq!(
            manager
                .view()
                .rows
                .iter()
                .find(|row| row.id == "strata")
                .unwrap()
                .working_reasoning,
            choice.reasoning
        );
        assert_eq!(fs::read(&fixture.path).unwrap(), original);
        assert_eq!(
            manager.accepted.as_ref().unwrap().models.default_profile,
            default
        );
        configure_default(&mut manager, "strata").unwrap();
        assert!(
            manager
                .resolve_choice(&choice)
                .err()
                .map(test_text)
                .unwrap()
                .contains("变化")
        );
    }

    #[test]
    fn sdk_catalog_effort_drives_selector_and_rejects_obsolete_remembered_levels() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("sdk-key".to_owned(), "fake-sdk-key".to_owned());
        let mut document = manager.document().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.auth = Authentication::LocalCredential {
            reference: "sdk-key".to_owned(),
        };
        service.base_url.clear();
        document.models.profiles.get_mut("deepseek").unwrap().model = "deepseek-flash".to_owned();
        manager.save_document(&document).unwrap();
        let mut model = manager.resolve("deepseek").unwrap();
        model.reasoning = clew::ReasoningPolicy::Enabled {
            effort: Some("high".to_owned()),
        };
        let snapshot = ModelSnapshot::prepare_with_credentials(model, &credentials).unwrap();
        manager.remember_selection(&snapshot);
        assert!(
            manager
                .remembered_policy("deepseek", &credentials)
                .is_some()
        );
        let scope = crate::model_catalog::CatalogScope::of(
            &document.models.services["deepseek"],
            &credentials,
        )
        .unwrap();
        let models = crate::model_catalog::parse(&serde_json::json!({"data":[{
            "id": document.models.profiles["deepseek"].model,
            "effort": {"supported_levels":["max","low"],"default_level":"low"}
        }]}))
        .unwrap();
        manager.memory.catalogs.insert(
            "deepseek".to_owned(),
            crate::model_memory::Catalog {
                updated_at_unix_seconds: None,
                scope: manager
                    .memory
                    .catalog_scope(manager.store.path(), "deepseek", &scope),
                models,
            },
        );
        let view = manager.view_with_credentials(&credentials);
        assert_eq!(view.capabilities["deepseek"].levels, ["max", "low"]);
        assert_eq!(
            view.capabilities["deepseek"].default_level.as_deref(),
            Some("low")
        );
        assert!(test_text(&view.capabilities["deepseek"].source).contains("实际effort"));
        assert!(
            manager
                .remembered_policy("deepseek", &credentials)
                .is_none()
        );
        credentials
            .0
            .borrow_mut()
            .insert("sdk-key".to_owned(), "rotated-fake-key".to_owned());
        let view = manager.view_with_credentials(&credentials);
        assert_eq!(view.capabilities["deepseek"].levels, ["low", "high", "max"]);
        assert!(test_text(&view.capabilities["deepseek"].source).contains("文档回退"));
    }

    #[test]
    fn catalog_failure_keeps_cache_and_cancellation_key_endpoint_version_reject_late_results() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let credentials = FakeCredentials::default();
        let original_service = manager.accepted.as_ref().unwrap().models.services["strata"].clone();
        let scope =
            crate::model_catalog::CatalogScope::of(&original_service, &credentials).unwrap();
        let models = crate::model_catalog::parse(
            &serde_json::json!({"data":[{"id":"cached","context_length":90000}]}),
        )
        .unwrap();
        manager.memory.catalogs.insert(
            "strata".to_owned(),
            crate::model_memory::Catalog {
                updated_at_unix_seconds: Some(123),
                scope: manager
                    .memory
                    .catalog_scope(manager.store.path(), "strata", &scope),
                models: models.clone(),
            },
        );
        for variant in 0..5 {
            let (sender, receiver) = tokio::sync::oneshot::channel();
            let token = TurnCancellation::new();
            let mut captured = scope.clone();
            let version = manager.snapshot.version();
            match variant {
                0 => {}
                1 => token.cancel(),
                2 => captured.endpoint.push_str("other"),
                3 => captured.auth = clew::ModelAuth::Bearer("changed-fake-key".to_owned()),
                _ => {
                    configure_default(&mut manager, "strata").unwrap();
                }
            }
            manager.catalog_job = Some(CatalogJob {
                span: tracing::Span::current(),
                populate: false,
                service: "strata".to_owned(),
                version,
                scope: captured,
                cancellation: token,
                receiver,
            });
            sender
                .send(if variant == 0 {
                    Err(Text::from("mock network unavailable").into())
                } else {
                    Ok(Vec::new())
                })
                .ok();
            assert!(manager.collect_catalog_with_credentials(&credentials));
            assert_eq!(manager.memory.catalogs["strata"].models[0].id, "cached");
            assert!(manager.catalog_errors.contains_key("strata"));
            assert_eq!(
                manager.memory.catalogs["strata"].updated_at_unix_seconds,
                Some(123)
            );
        }
        assert_eq!(
            manager.memory.catalogs["strata"].models[0].context,
            Some(90000)
        );
    }

    #[test]
    fn absent_or_broken_configuration_has_no_implicit_cloud_selection() {
        for contents in [None, Some("broken")] {
            let fixture = Fixture::new(contents);
            let mut manager = fixture.management();
            assert!(manager.selection(None).unwrap().is_none());
            assert!(manager.view().rows.is_empty());
            assert!(manager.current_id.is_none());
            assert!(configure_default(&mut manager, "missing").is_err());
            if contents.is_some() {
                assert!(manager.view().file_error.is_some());
                assert_eq!(fs::read_to_string(&fixture.path).unwrap(), "broken");
            } else {
                assert!(!fixture.path.exists());
            }
        }
    }

    #[test]
    fn global_permission_default_save_preserves_configuration_and_rejects_external_changes() {
        use clew::approvals::ApprovalMode;
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("strata".to_owned()));
        let before = manager.document().unwrap();
        manager.set_permission_default(ApprovalMode::Auto).unwrap();
        let saved = fixture.management().document().unwrap();
        let mut expected = before;
        expected.permissions.mode = ApprovalMode::Auto;
        assert_eq!(
            serde_json::to_value(saved).unwrap(),
            serde_json::to_value(expected).unwrap()
        );
        assert_eq!(manager.current_id.as_deref(), Some("strata"));
        fs::write(&fixture.path, "external change").unwrap();
        assert!(
            manager
                .set_permission_default(ApprovalMode::FullAccess)
                .is_err()
        );
        assert_eq!(
            manager.document().unwrap().permissions.mode,
            ApprovalMode::Auto
        );
        assert_eq!(
            fs::read_to_string(&fixture.path).unwrap(),
            "external change"
        );
    }

    #[test]
    fn save_and_default_do_not_publish_current_and_rename_preserves_stable_references() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("strata".to_owned()));
        let mut draft = edit(&manager, "strata");
        draft.profile.display_name = Some("中文重命名 🚀".to_owned());
        manager
            .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
            .unwrap();
        configure_default(&mut manager, "deepseek").unwrap();
        let view = manager.view();
        let current = view.rows.iter().find(|row| row.current).unwrap();
        assert_eq!(current.id, "strata");
        assert_eq!(current.label, "中文重命名 🚀");
        assert_eq!(
            view.document
                .as_ref()
                .unwrap()
                .models
                .default_profile
                .as_deref(),
            Some("deepseek")
        );
        assert_eq!(
            view.document.unwrap().models.profiles["strata"].service,
            "strata"
        );
    }

    #[test]
    fn shared_credential_replacement_requires_confirmation_even_when_service_fields_match() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        document.models.services.get_mut("strata").unwrap().auth =
            Authentication::LocalCredential {
                reference: "old-key".to_owned(),
            };
        manager.save_document(&document).unwrap();
        let mut draft = edit(&manager, "strata");
        draft.secret = Some("fake-replacement-key".to_owned());
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("old-key".to_owned(), "old-fake-key".to_owned());
        assert!(
            manager
                .execute_with_credentials(
                    Command::SaveProvider(Box::new(provider_from_model(draft))),
                    &credentials
                )
                .err()
                .unwrap()
                .kind()
                == ManagementErrorKind::SharedConfirmation
        );
        assert_eq!(credentials.0.borrow().len(), 1);
        let mut draft = edit(&manager, "strata");
        draft.secret = Some("fake-replacement-key".to_owned());
        draft.confirm_shared = true;
        manager
            .execute_with_credentials(
                Command::SaveProvider(Box::new(provider_from_model(draft))),
                &credentials,
            )
            .unwrap();
        assert_eq!(credentials.0.borrow().len(), 2);
        assert!(
            !fs::read_to_string(&fixture.path)
                .unwrap()
                .contains("fake-replacement")
        );
    }

    #[test]
    fn switching_mimo_api_and_token_plan_requires_an_explicit_new_credential() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::MimoApiSdk;
        service.base_url = String::new();
        service.auth = Authentication::LocalCredential {
            reference: "old-api-key-ref".to_owned(),
        };
        manager.save_document(&document).unwrap();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("old-api-key-ref".to_owned(), "fake-api-key".to_owned());
        let mut draft = edit(&manager, "deepseek");
        draft.service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        let mut provider = provider_from_model(draft);
        provider.model = None;
        assert!(
            manager
                .execute_with_credentials(Command::SaveProvider(Box::new(provider)), &credentials)
                .err()
                .unwrap()
                .kind()
                == ManagementErrorKind::InvalidConfiguration
        );
        assert_eq!(credentials.0.borrow().len(), 1);
        let mut draft = edit(&manager, "deepseek");
        draft.service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        draft.secret = Some("fake-token-plan-key".to_owned());
        let mut provider = provider_from_model(draft);
        provider.model = None;
        provider.service.confirm_shared = true;
        manager
            .execute_with_credentials(Command::SaveProvider(Box::new(provider)), &credentials)
            .unwrap();
        assert!(
            manager.accepted.as_ref().unwrap().models.services["deepseek"].backend
                == crate::app_config::ServiceBackend::MimoTokenPlanSdk
        );
        assert!(
            manager.accepted.as_ref().unwrap().models.services["deepseek"].auth
                != Authentication::LocalCredential {
                    reference: "old-api-key-ref".to_owned()
                }
        );
    }

    #[test]
    fn old_form_cannot_overwrite_a_background_accepted_version_and_auth_source_remains_explicit() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut draft = edit(&manager, "strata");
        draft.profile.display_name = Some("my draft".to_owned());
        let external = include_str!("../config.example.json")
            .replace("qwen3.8-flash-next-iq2_xs", "external-model");
        fs::write(&fixture.path, &external).unwrap();
        manager.execute(Command::Reload).unwrap();
        assert!(
            manager
                .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
                .err()
                .unwrap()
                .kind()
                == ManagementErrorKind::VersionConflict
        );
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
        let mut draft = edit(&manager, "strata");
        draft.service.auth = Authentication::BearerEnv {
            variable: "EXPLICIT_ENV".to_owned(),
        };
        draft.secret = Some("residual-fake-key".to_owned());
        assert!(
            manager
                .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
                .err()
                .unwrap()
                .kind()
                == ManagementErrorKind::InvalidConfiguration
        );
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
    }

    #[test]
    fn malformed_reload_preserves_accepted_settings_and_bound_repo_external_editor_is_rejected() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        fs::write(&fixture.path, "bad external change").unwrap();
        assert!(manager.execute(Command::Reload).is_err());
        assert_eq!(
            manager.resolve("strata").unwrap().model,
            "qwen3.8-flash-next-iq2_xs"
        );
        assert!(manager.view().file_error.is_some());
        let store = ConfigStore::new(&fixture.path, Some(&fixture.directory)).unwrap();
        let mut manager = ModelManagement::new(store, fixture.management().snapshot.clone());
        assert!(
            manager.execute(Command::OpenConfig).err().unwrap().kind()
                == ManagementErrorKind::WriteProtected
        );
        assert_eq!(
            fs::read_to_string(&fixture.path).unwrap(),
            "bad external change"
        );
    }

    #[test]
    fn add_custom_model_reuses_schema_without_changing_default_current_or_tool_settings() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("strata".to_owned()));
        let mut draft = edit(&manager, "deepseek");
        draft.profile_id = None;
        draft.service_id = None;
        draft.profile.display_name = Some("通用自定义".to_owned());
        draft.profile.model = "any-vendor-model".to_owned();
        draft.service.base_url = "https://example.test/v1".to_owned();
        draft.service.auth = Authentication::BearerEnv {
            variable: "CUSTOM_PROVIDER_MISSING_KEY".to_owned(),
        };
        manager
            .execute(Command::SaveProvider(Box::new(provider_from_model(draft))))
            .unwrap();
        let view = manager.view();
        let added = view
            .rows
            .iter()
            .find(|row| row.label == "通用自定义")
            .unwrap();
        assert!(added.unavailable.is_some());
        assert!(!added.current);
        assert_eq!(manager.current_id.as_deref(), Some("strata"));
        assert_eq!(
            view.document
                .as_ref()
                .unwrap()
                .models
                .default_profile
                .as_deref(),
            Some("deepseek")
        );
        assert_eq!(manager.config().unwrap().parallel_tools(), None);
        assert_eq!(manager.config().unwrap().execution_capacity(), None);
    }

    #[test]
    fn unreadable_reload_retains_old_view_but_requires_successful_reload_before_any_commit() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        fs::remove_file(&fixture.path).unwrap();
        fs::create_dir(&fixture.path).unwrap();
        assert!(manager.execute(Command::Reload).is_err());
        assert!(
            manager
                .view()
                .file_error
                .as_ref()
                .map(test_text)
                .as_deref()
                .unwrap()
                .contains("无法读取")
        );
        assert_eq!(
            manager.resolve("strata").unwrap().model,
            "qwen3.8-flash-next-iq2_xs"
        );
        assert!(manager.execute(Command::CreateEmpty).is_err());
        assert!(!fixture.path.with_extension("json.lock").exists());
        fs::remove_dir(&fixture.path).unwrap();
        fs::write(&fixture.path, include_str!("../config.example.json")).unwrap();
        assert!(configure_default(&mut manager, "strata").is_err());
        manager.execute(Command::Reload).unwrap();
        configure_default(&mut manager, "strata").unwrap();
        assert!(manager.view().file_error.is_none());
    }

    #[test]
    fn file_poll_accepts_new_valid_settings_without_publishing_a_new_running_model() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let active = manager.resolve("strata").unwrap();
        manager.publish_current(Some(&active), true, None);
        let external = include_str!("../config.example.json")
            .replace("qwen3.8-flash-next-iq2_xs", "saved-new-model");
        fs::write(&fixture.path, external).unwrap();
        assert!(manager.poll());
        assert!(
            !manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&manager.resolve_working("strata").unwrap())
        );
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .model
                .contains("qwen3.8-flash-next-iq2_xs")
        );
        assert_eq!(manager.resolve("strata").unwrap().model, "saved-new-model");
    }

    #[test]
    fn formatting_display_only_and_debug_policy_do_not_mark_runtime_pending() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_debug_compact(true);
        let current = manager.resolve("strata").unwrap();
        assert_eq!(current.max_output_tokens, 4096);
        manager.publish_current(Some(&current), true, None);
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&manager.resolve_working("strata").unwrap())
        );
        let mut document = manager.accepted.clone().unwrap();
        document
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .display_name = Some("new display name".to_owned());
        document.models.default_profile = Some("strata-responses".to_owned());
        fs::write(&fixture.path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(manager.poll());
        let view = manager.view();
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&manager.resolve_working("strata").unwrap())
        );
        assert!(
            view.current_presentation
                .unwrap()
                .name
                .starts_with("new display name")
        );
    }

    #[test]
    fn external_deletion_blocks_next_question_and_stale_confirmation_checks_the_actual_file() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let active = manager.resolve("strata").unwrap();
        manager.publish_current(Some(&active), true, None);
        let version = manager.view().version;
        let mut document = manager.accepted.clone().unwrap();
        document.models.profiles.remove("strata");
        fs::write(&fixture.path, serde_json::to_vec(&document).unwrap()).unwrap();
        assert!(
            manager
                .resolve_choice(&ModelChoice {
                    profile: "strata-responses".to_owned(),
                    version,
                    reasoning: clew::ReasoningPolicy::Off,
                    new_thread: false,
                })
                .is_err()
        );
        assert!(manager.can_submit().is_err());
        assert!(manager.view().current_invalid);
        assert!(
            manager
                .current_model
                .as_ref()
                .unwrap()
                .model
                .contains("qwen3.8")
        );
    }

    #[tokio::test]
    async fn refresh_stale_catalogs_respects_ttl_deduplicates_and_keeps_errors_silent() {
        let fixture = Fixture::new(Some(
            r#"{
                "models": {
                    "services": {
                        "glm": {
                            "backend": "glm_sdk",
                            "auth": { "type": "local_credential", "reference": "glm-ref" }
                        },
                        "custom": {
                            "backend": "custom",
                            "base_url": "https://example.invalid/v1",
                            "auth": { "type": "none" }
                        }
                    },
                    "profiles": {}
                }
            }"#,
        ));
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("glm-ref".to_owned(), "sk-test".to_owned());
        let mut manager = fixture.management();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let service = manager.accepted.as_ref().unwrap().models.services["glm"].clone();
        let scope_obj = crate::model_catalog::CatalogScope::of(&service, &credentials).unwrap();
        let scope = manager
            .memory
            .catalog_scope(manager.store.path(), "glm", &scope_obj);

        // Fresh cache (< TTL) should not trigger refresh.
        manager.memory.catalogs.insert(
            "glm".to_owned(),
            crate::model_memory::Catalog {
                updated_at_unix_seconds: Some(now),
                scope: scope.clone(),
                models: Vec::new(),
            },
        );
        assert_eq!(
            manager.refresh_stale_catalogs_with_credentials(CATALOG_REFRESH_TTL, &credentials),
            0
        );

        // Expired cache (>= TTL) triggers one silent background refresh and deduplicates.
        manager
            .memory
            .catalogs
            .get_mut("glm")
            .unwrap()
            .updated_at_unix_seconds = Some(now.saturating_sub(CATALOG_REFRESH_TTL.as_secs() + 10));
        assert_eq!(
            manager.refresh_stale_catalogs_with_credentials(CATALOG_REFRESH_TTL, &credentials),
            1
        );
        assert_eq!(
            manager.refresh_stale_catalogs_with_credentials(CATALOG_REFRESH_TTL, &credentials),
            0
        );
        assert!(manager.silent_catalog_services.contains("glm"));

        // Wait for GLM bundled catalog job to complete and populate profiles.
        for _ in 0..50 {
            if manager.collect_catalog_with_credentials(&credentials) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        assert!(!manager.silent_catalog_services.contains("glm"));
        assert!(manager.catalog_errors.is_empty());
        assert!(
            !manager
                .accepted
                .as_ref()
                .unwrap()
                .models
                .profiles
                .is_empty()
        );

        // Silent failure does not populate catalog_errors.
        let (tx, rx) = tokio::sync::oneshot::channel();
        let _ = tx.send(Err(crate::access_diagnostics::RequestFailure::new(
            "network down",
            "model_access_network",
        )));
        manager.silent_catalog_services.insert("glm".to_owned());
        manager.background_catalogs.push(CatalogJob {
            span: tracing::Span::none(),
            populate: true,
            service: "glm".to_owned(),
            version: manager.snapshot.version(),
            scope: scope_obj,
            cancellation: TurnCancellation::new(),
            receiver: rx,
        });
        assert!(manager.collect_catalog_with_credentials(&credentials));
        assert!(manager.catalog_errors.is_empty());
    }
}
