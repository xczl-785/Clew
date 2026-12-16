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
mod tests;
