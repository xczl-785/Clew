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
use codebase_agent::TurnCancellation;
use std::collections::BTreeMap;
use std::path::PathBuf;
use tracing::Instrument;

pub(crate) const DEBUG_OUTPUT_RESERVE_TOKENS: u64 = 4 * 1024;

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
        message: String,
    },
}
impl ManagementError {
    fn failure(kind: ManagementErrorKind, message: impl Into<String>) -> Self {
        Self::Failure {
            kind,
            message: message.into(),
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
            Self::Failure { message, .. } => write!(f, "{message}"),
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
        Self::failure(kind, error.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelChoice {
    pub profile: String,
    pub version: ConfigVersion,
    pub reasoning: codebase_agent::ReasoningPolicy,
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
    pub result: Option<String>,
}
pub(crate) enum Command {
    Siwc(crate::siwc_management::AccountCommand),
    SaveProvider(Box<ProviderEdit>),
    ProbeProvider {
        edit: Box<ProviderEdit>,
        revision: u64,
    },
    DiscoverService(String),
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
    pub protocol: String,
    pub working_reasoning: codebase_agent::ReasoningPolicy,
    pub reasoning_available: bool,
    pub identity: String,
    pub current: bool,
    pub unavailable: Option<String>,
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
    pub file_error: Option<String>,
    pub write_error: Option<String>,
    pub current_identity: Option<String>,
    pub current_presentation: Option<crate::app_config::ModelPresentation>,
    pub current_invalid: bool,
    pub session_error: Option<String>,
    pub restart_required: bool,
    pub draft_probe: Option<DraftProbeView>,
    pub capabilities: BTreeMap<String, CapabilityView>,
    pub catalogs: BTreeMap<String, crate::model_catalog::CatalogView>,
    pub memory_notice: Option<String>,
}

struct DraftProbeJob {
    span: tracing::Span,
    auth_service: ServiceSettings,
    auth: codebase_agent::ModelAuth,
    draft_secret: bool,
    revision: u64,
    version: ConfigVersion,
    cancellation: TurnCancellation,
    receiver: tokio::sync::oneshot::Receiver<Result<String, String>>,
}
struct CatalogJob {
    span: tracing::Span,
    populate: bool,
    service: String,
    version: ConfigVersion,
    scope: crate::model_catalog::CatalogScope,
    cancellation: TurnCancellation,
    receiver:
        tokio::sync::oneshot::Receiver<Result<Vec<crate::model_catalog::CatalogModel>, String>>,
}
pub(crate) struct ModelManagement {
    accounts: crate::siwc_management::Accounts,
    account_version: Option<ConfigVersion>,
    store: ConfigStore,
    snapshot: ConfigSnapshot,
    accepted: Option<ConfigFile>,
    file_error: Option<String>,
    memory: crate::model_memory::ModelMemory,
    memory_bytes: Option<Vec<u8>>,
    memory_notice: Option<String>,
    catalog_errors: BTreeMap<String, String>,
    catalog_job: Option<CatalogJob>,
    background_catalogs: Vec<CatalogJob>,
    draft_probe: Option<DraftProbeView>,
    draft_probe_job: Option<DraftProbeJob>,
    current_id: Option<String>, // Projection only. The composition root publishes accepted changes.
    current_model: Option<ResolvedModel>,
    current_ready: bool,
    session_error: Option<String>,
    debug_compact: bool,
    startup_tool_settings: (usize, usize),
}

impl ModelManagement {
    pub fn new(store: ConfigStore, snapshot: ConfigSnapshot) -> Self {
        let accepted = snapshot.document.as_ref().ok().cloned();
        let file_error = snapshot.document.as_ref().err().cloned();
        let startup_tool_settings = accepted
            .as_ref()
            .and_then(|document| AppConfig::from_document(document).ok())
            .map_or((2, 2), |config| {
                (config.parallel_tools(), config.execution_capacity())
            });
        let (memory_bytes, mut memory_notice) = match store.load_model_memory() {
            Ok(bytes) => (bytes, None),
            Err(error) => (None, Some(error)),
        };
        let restored = memory_bytes
            .as_deref()
            .map(crate::model_memory::ModelMemory::decode)
            .transpose();
        let memory = match restored {
            Ok(Some(memory)) => memory,
            Ok(None) => crate::model_memory::ModelMemory::empty().unwrap_or_else(|error| {
                memory_notice = Some(error);
                crate::model_memory::ModelMemory::unavailable()
            }),
            Err(error) => {
                memory_notice = Some(error);
                crate::model_memory::ModelMemory::empty()
                    .unwrap_or_else(|_| crate::model_memory::ModelMemory::unavailable())
            }
        };
        Self {
            accounts: crate::siwc_management::Accounts::new(crate::siwc_management::accounts_root(
                store.path(),
            )),
            account_version: None,
            store,
            snapshot,
            accepted,
            file_error,
            memory,
            memory_bytes,
            memory_notice,
            catalog_errors: BTreeMap::new(),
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
        }
    }

    pub fn config(&self) -> Result<AppConfig, String> {
        AppConfig::from_document(
            self.accepted
                .as_ref()
                .ok_or("配置尚未有效；F4打开模型管理修复")?,
        )
    }

    pub fn accounts_root(&self) -> std::path::PathBuf {
        crate::siwc_management::accounts_root(self.store.path())
    }

    pub fn selection(&self, explicit: Option<&str>) -> Result<Option<ResolvedModel>, String> {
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
        let auth = if model.backend() == crate::app_config::ServiceBackend::ChatgptSiwc {
            codebase_agent::ModelAuth::None
        } else {
            let Ok(auth) = model.access_settings().0.resolve_auth(&SystemCredentials) else {
                return Ok(None);
            };
            auth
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

    pub fn resolve(&self, id: &str) -> Result<ResolvedModel, String> {
        let model = self.configured_model(id)?;
        self.guard_account_access(&model)?;
        Ok(model)
    }

    // Metadata presentation is read-only; credential preparation is gated separately.
    fn configured_model(&self, id: &str) -> Result<ResolvedModel, String> {
        self.config()?
            .resolve_model(Some(id))
            .map(|model| {
                model.with_accounts_root(crate::siwc_management::accounts_root(self.store.path()))
            })
            .map(|model| apply_debug_model(model, self.debug_compact))
    }

    fn guard_account_access(&self, model: &ResolvedModel) -> Result<(), String> {
        if model.backend() == crate::app_config::ServiceBackend::ChatgptSiwc {
            self.store
                .ensure_writable()
                .map_err(|error| error.to_string())?;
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
        session_error: Option<&str>,
    ) {
        self.current_id = model.map(|model| model.profile_name.clone());
        self.current_model = model.cloned();
        self.current_ready = ready;
        self.session_error = session_error.map(str::to_owned);
    }

    pub fn can_submit(&self) -> Result<(), String> {
        let id = self
            .current_id
            .as_deref()
            .ok_or("未选择模型；F4添加或选择模型")?;
        if !self
            .accepted
            .as_ref()
            .is_some_and(|document| document.models.profiles.contains_key(id))
        {
            return Err("当前模型已从配置移除；旧实例不能发起新问题，F4选择或修复".to_owned());
        }
        Ok(())
    }

    pub fn resolve_choice(&mut self, choice: &ModelChoice) -> Result<ResolvedModel, String> {
        self.poll();
        if self.snapshot.version() != choice.version {
            return Err("选择期间配置已变化；重新选择，不应用过期地址/凭据".to_owned());
        }
        let mut document = self.document()?;
        let profile = document
            .models
            .profiles
            .get_mut(&choice.profile)
            .ok_or("所选模型已移除")?;
        let metadata = self.metadata(&choice.profile, &SystemCredentials);
        if let Some(error) = metadata.refusal_for(&profile.protocol) {
            return Err(error);
        }
        profile.reasoning = choice.reasoning.clone();
        AppConfig::from_document(&document)?
            .resolve_model(Some(&choice.profile))
            .and_then(|model| {
                self.guard_account_access(&model)?;
                Ok(model)
            })
            .map(|model| {
                model.with_accounts_root(crate::siwc_management::accounts_root(self.store.path()))
            })
            .map(|model| apply_debug_model(model, self.debug_compact))
    }
    fn remembered_policy(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<codebase_agent::ReasoningPolicy> {
        let stored = self.memory.preferences.get(id)?;
        let model = self.resolve(id).ok()?;
        let auth = if model.backend() == crate::app_config::ServiceBackend::ChatgptSiwc {
            codebase_agent::ModelAuth::None
        } else {
            model.access_settings().0.resolve_auth(credentials).ok()?
        };
        if stored.scope
            != self
                .memory
                .preference_scope(self.store.path(), &model, &auth, &model.reasoning)
        {
            return None;
        }
        let mut document = self.accepted.clone()?;
        document.models.profiles.get_mut(id)?.reasoning = stored.policy.clone();
        AppConfig::from_document(&document).ok()?;
        if let Some(effort) = stored.policy.effort()
            && !self
                .capability(id, credentials)
                .levels
                .iter()
                .any(|level| level == effort)
        {
            return None;
        }
        Some(stored.policy.clone())
    }
    fn resolve_working(&self, id: &str) -> Result<ResolvedModel, String> {
        let mut model = self.resolve(id)?;
        if let Some(policy) = self.remembered_policy(id, &SystemCredentials) {
            model.reasoning = policy;
        }
        Ok(model)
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
            snapshot.config.catalog_target().1,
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
                .save_model_memory(&self.snapshot, self.memory_bytes.as_deref(), &bytes)?;
            self.memory_bytes = Some(bytes);
            Ok(())
        });
        if result.is_err() {
            tracing::warn!(event = "model_memory_save_failed", reason = "cache_commit");
        }
        self.memory_notice=result.err().map(|_|"模型记忆未保存（文件冲突、路径保护或写入失败）；模型仍可使用，重启后可能需重新选择/发现".to_owned());
    }

    pub fn poll(&mut self) -> bool {
        let version = self.snapshot.version();
        let error = self.file_error.clone();
        let _ = self.reload_file();
        if version != self.snapshot.version() || error != self.file_error {
            let operation = codebase_agent::logging::new_operation_id();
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
        let completed =
            self.collect_draft_probe() | self.collect_catalog() | self.collect_accounts();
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
                    "配置文件无法读取；旧有效设置和草稿保留，成功重新加载前禁止提交",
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
                "配置文件内容无效；旧有效设置和草稿保留，请修复后重新加载",
            ));
        }
        Ok(())
    }

    pub fn view(&self) -> View {
        self.view_with_credentials(&SystemCredentials)
    }

    fn view_with_credentials(&self, credentials: &impl CredentialStore) -> View {
        let mut rows = Vec::new();
        let mut capabilities = BTreeMap::new();
        if let Some(document) = &self.accepted {
            for (id, profile) in &document.models.profiles {
                let service = &document.models.services[&profile.service];
                let unavailable = match &service.auth {
                    Authentication::SiwcAccount { registration } => {
                        match self.accounts.status(registration) {
                            Some(codebase_agent::siwc_auth::ConnectionStatus::Ready) => None,
                            Some(status) => Some(format!(
                                "ChatGPT连接：{}；请在/configure管理账号",
                                crate::siwc_management::status_labels(status).1
                            )),
                            None => Some("正在检查ChatGPT连接；请在/configure管理账号".to_owned()),
                        }
                    }
                    Authentication::None => None,
                    Authentication::BearerEnv { variable } => std::env::var(variable)
                        .ok()
                        .filter(|key| !key.trim().is_empty())
                        .is_none()
                        .then(|| format!("缺少环境凭据：{variable}")),
                    Authentication::LocalCredential { reference } => {
                        match credentials.read(reference) {
                            Ok(Some(key)) if !key.trim().is_empty() => None,
                            Ok(_) => Some("缺少本机凭据；编辑服务补充密钥".to_owned()),
                            Err(_) => Some("本机凭据读取失败；检查系统凭据存储".to_owned()),
                        }
                    }
                };
                let metadata = self.metadata(id, credentials);
                let unavailable = unavailable.or_else(|| metadata.refusal_for(&profile.protocol));
                let capability = self.capability(id, credentials);
                let reasoning_available = capability.available
                    && (profile.protocol == "chat_completions"
                        || service.backend == crate::app_config::ServiceBackend::ChatgptSiwc);
                capabilities.insert(id.clone(), capability);
                rows.push(ModelRow {
                    field_issues: crate::model_metadata::field_issues(
                        service,
                        &profile.model,
                        self.catalog_model(id, credentials),
                    ),
                    capacity: crate::model_budget::capacity(
                        service,
                        &profile.model,
                        self.catalog_model(id, credentials),
                    ),
                    id: id.clone(),
                    visible: profile.visible,
                    label: profile.display_name.clone().unwrap_or_else(|| id.clone()),
                    service_label: service
                        .display_name
                        .clone()
                        .unwrap_or_else(|| profile.service.clone()),
                    service_id: profile.service.clone(),
                    uses_chatgpt_plan: service.backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc,
                    directory_order: if service.backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc
                    {
                        self.catalog_model(id, credentials).and_then(|model| {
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
                    protocol: profile.protocol.clone(),
                    working_reasoning: self
                        .remembered_policy(id, credentials)
                        .unwrap_or_else(|| profile.reasoning.clone()),
                    reasoning_available,
                    identity: format!(
                        "{} · {} · {} [{}]",
                        service.display_name.as_deref().unwrap_or(&profile.service),
                        profile.model,
                        profile.protocol,
                        service.backend.label()
                    ),
                    current: self.current_id.as_ref() == Some(id),
                    unavailable,
                    metadata,
                    pending_update: self.current_id.as_ref() == Some(id)
                        && self.current_model.as_ref().is_some_and(|active| {
                            self.resolve_working(id)
                                .is_ok_and(|saved| !active.same_runtime_settings(&saved))
                        }),
                });
            }
        }

        let mut catalogs = BTreeMap::new();
        if let Some(document) = &self.accepted {
            for (id, service) in &document.models.services {
                catalogs.insert(
                    id.clone(),
                    crate::model_catalog::CatalogView {
                        insufficient_models: crate::model_catalog::CatalogScope::of_at(
                            service,
                            credentials,
                            crate::siwc_management::accounts_root(self.store.path()),
                        )
                        .ok()
                        .and_then(|scope| {
                            self.memory.catalogs.get(id).filter(|record| {
                                record.scope
                                    == self.memory.catalog_scope(self.store.path(), id, &scope)
                            })
                        })
                        .map_or(0, |record| {
                            record
                                .models
                                .iter()
                                .filter(|model| model.context == Some(1))
                                .count()
                        }),
                        updated_at_unix_seconds: crate::model_catalog::CatalogScope::of_at(
                            service,
                            credentials,
                            crate::siwc_management::accounts_root(self.store.path()),
                        )
                        .ok()
                        .and_then(|scope| {
                            self.memory.catalogs.get(id).filter(|record| {
                                record.scope
                                    == self.memory.catalog_scope(self.store.path(), id, &scope)
                            })
                        })
                        .and_then(|record| record.updated_at_unix_seconds),
                        error: self.catalog_errors.get(id).cloned(),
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
            siwc: self.accounts.view(),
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
                .map(|error| error.to_string()),
            current_identity: self.current_identity(),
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
                if model.backend() == crate::app_config::ServiceBackend::ChatgptSiwc {
                    presentation.name.push_str(" · 使用ChatGPT计划");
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

    fn current_identity(&self) -> Option<String> {
        self.current_model.as_ref().map(|active| {
            let display = self
                .accepted
                .as_ref()
                .and_then(|document| document.models.profiles.get(&active.profile_name))
                .and_then(|profile| profile.display_name.as_deref());
            let identity = active.identity_with_display_name(display);
            if self.current_ready {
                identity
            } else {
                format!("{identity}（尚未启动运行实例）")
            }
        })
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
                "配置版本已变化；保留草稿，请重新加载并确认修改",
            ));
        }
        self.execute(command)
    }

    fn execute_with_credentials(
        &mut self,
        command: Command,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, ManagementError> {
        let operation = codebase_agent::logging::new_operation_id();
        let command_name = match &command {
            Command::Siwc(_) => "account",
            Command::SaveProvider(_) => "save_provider",
            Command::ProbeProvider { .. } => "probe_provider",
            Command::DiscoverService(_) => "discover_service",
            Command::CancelActivity => "cancel_activity",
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
            Command::Siwc(command) => self.execute_siwc(command, credentials),
            Command::SaveProvider(edit) => {
                if edit.service.service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "SIWC请使用账号连接页面；不接受API key表单保存",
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
                    let id = self.save_service(service, credentials)?;
                    // Preparation runs independently of the configuration overlay.
                    if let Err(error) = self.start_background_catalog(&id, credentials) {
                        self.catalog_errors.insert(id, error);
                    }
                }
                Ok(Effect::ProviderSaved)
            }
            Command::ProbeProvider { edit, revision } => {
                if edit.service.service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "SIWC通过账号授权和目录确认接入；不运行普通API key草稿探针",
                    ));
                }
                self.reload_file()?;
                self.validate_provider_target(&edit)?;
                if edit.service.expected_version != self.snapshot.version() {
                    return Err(ManagementError::failure(
                        ManagementErrorKind::VersionConflict,
                        "配置版本已变化；测试未启动",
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
                let model = AppConfig::from_document(&document)
                    .map_err(|_| {
                        ManagementError::failure(
                            ManagementErrorKind::InvalidConfiguration,
                            "配置字段无效；检查协议、地址和容量",
                        )
                    })?
                    .resolve_model(Some(&profile_id))
                    .map(|model| {
                        model.with_accounts_root(crate::siwc_management::accounts_root(
                            self.store.path(),
                        ))
                    })
                    .map_err(|_| {
                        ManagementError::failure(
                            ManagementErrorKind::InvalidConfiguration,
                            "模型配置无效；检查模型名称和协议",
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
                        "测试准备失败；检查认证来源、环境变量或本机凭据，测试未启动",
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
                        "已有获取/验证；先取消或等待",
                    ));
                }
                let document = self.document().map_err(|_| {
                    ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "配置文件无效；先修复、恢复或明确新建配置",
                    )
                })?;
                let service = document.models.services.get(&id).ok_or_else(|| {
                    ManagementError::failure(
                        ManagementErrorKind::InvalidConfiguration,
                        "接入已移除；重新加载后再操作",
                    )
                })?;
                if service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
                    self.store.ensure_writable()?;
                }
                let scope = crate::model_catalog::CatalogScope::of_at(
                    service,
                    credentials,
                    crate::siwc_management::accounts_root(self.store.path()),
                )
                .map_err(|_| {
                    ManagementError::failure(
                        ManagementErrorKind::CredentialPreparation,
                        "目录准备失败；检查接入地址和认证来源，获取未启动",
                    )
                })?;
                let cancellation = TurnCancellation::new();
                let token = cancellation.clone();
                let captured = scope.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(
                    async move {
                        if sender
                            .send(crate::model_catalog::fetch(captured, token).await)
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
                        "无法打开系统编辑器；可按显示位置自行查看",
                    )
                })?;
                Ok(Effect::Opened)
            }
        }
    }

    fn save_service(
        &mut self,
        edit: ServiceEdit,
        credentials: &impl CredentialStore,
    ) -> Result<String, ManagementError> {
        if edit.expected_version != self.snapshot.version() {
            return Err(ManagementError::failure(
                ManagementErrorKind::VersionConflict,
                "接入表单版本冲突；草稿保留",
            ));
        }
        if edit.secret.is_some()
            && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                "密钥输入仅用于本机认证",
            ));
        }
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                "配置文件无效；先修复、恢复或明确新建配置",
            )
        })?;
        let id = edit
            .id
            .clone()
            .unwrap_or_else(|| fresh_id("service", document.models.services.keys()));
        if let Some(old) = document.models.services.get(&id) {
            use crate::app_config::ServiceBackend::{MimoApiSdk, MimoTokenPlanSdk};
            if matches!(
                (old.backend, edit.service.backend),
                (MimoApiSdk, MimoTokenPlanSdk) | (MimoTokenPlanSdk, MimoApiSdk)
            ) && old.auth == edit.service.auth
                && edit.secret.is_none()
            {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    "MiMo API与Token Plan密钥不通用；请明确更换认证或新密钥",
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
                "表单打开后配置版本已变化；草稿保留，请重新加载并确认修改",
            ));
        }
        if edit.secret.is_some()
            && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
        {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                "密钥输入只适用于本机认证；更换来源后不保存残留密钥",
            ));
        }
        let mut document = self.document().map_err(|_| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                "配置文件无效；先修复、恢复或明确新建配置",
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
        if let Some(previous) = document.models.services.get(&service_id) {
            use crate::app_config::ServiceBackend::{MimoApiSdk, MimoTokenPlanSdk};
            if matches!(
                (previous.backend, edit.service.backend),
                (MimoApiSdk, MimoTokenPlanSdk) | (MimoTokenPlanSdk, MimoApiSdk)
            ) && previous.auth == edit.service.auth
                && edit.secret.is_none()
            {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    "MiMo API 与 Token Plan 的密钥不通用；草稿保留，请录入新密钥或明确更换认证来源/引用",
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
                "编辑模型已被移除；重新加载后再添加",
            ));
        }
        let mut profile = edit.profile.clone();
        profile.service = service_id.clone();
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
            Err(_) => Err("目录未返回结果".to_owned()),
        };
        let _span = job.span.clone().entered();
        // Re-read before accepting a completed result. This change is external
        // and must never be propagated as an owned population version advance.
        if self.reload_file().is_err() {
            tracing::warn!(
                event = "catalog_result_discarded",
                reason = "configuration_unavailable"
            );
            self.catalog_errors.insert(
                job.service,
                "配置文件当前不可用；目录结果未接受，已有资料保留".to_owned(),
            );
            return Ok(None);
        }
        let mut advance = None;
        let current = self
            .accepted
            .as_ref()
            .and_then(|document| document.models.services.get(&job.service))
            .and_then(|service| {
                crate::model_catalog::CatalogScope::of_at(
                    service,
                    credentials,
                    crate::siwc_management::accounts_root(self.store.path()),
                )
                .ok()
            });
        if job.cancellation.is_cancelled() {
            tracing::info!(event = "catalog_result_discarded", reason = "cancelled");
            self.catalog_errors
                .insert(job.service, "目录已取消，迟到结果未接受".to_owned());
        } else if self.snapshot.version() != job.version || current.as_ref() != Some(&job.scope) {
            tracing::info!(event = "catalog_result_discarded", reason = "scope_changed");
            self.catalog_errors
                .insert(job.service, "目录过期；配置/凭据作用域变化".to_owned());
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
                    if job.populate {
                        let before = self.snapshot.version();
                        if let Err(error) = self.populate_sdk_profiles(&job.service, &models) {
                            tracing::error!(
                                event = "catalog_result_commit_failed",
                                reason = "configuration_commit"
                            );
                            self.catalog_errors.insert(job.service, error);
                            return Ok(None);
                        }
                        let after = self.snapshot.version();
                        if after != before {
                            advance = Some((before, after));
                        }
                    }
                    self.catalog_errors.remove(&job.service);
                    let scope =
                        self.memory
                            .catalog_scope(self.store.path(), &job.service, &job.scope);
                    self.memory.catalogs.insert(
                        job.service,
                        crate::model_memory::Catalog {
                            updated_at_unix_seconds: std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .ok()
                                .map(|duration| duration.as_secs()),
                            scope,
                            models,
                        },
                    );
                    self.persist_memory();
                    tracing::info!(event = "catalog_result_accepted");
                }
                Err(error) => {
                    self.catalog_errors.insert(job.service, error);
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
        let service = document.models.services.get(&profile.service)?;
        let scope = crate::model_catalog::CatalogScope::of_at(
            service,
            credentials,
            crate::siwc_management::accounts_root(self.store.path()),
        )
        .ok()?;
        self.memory
            .catalogs
            .get(&profile.service)
            .filter(|record| {
                record.scope
                    == self
                        .memory
                        .catalog_scope(self.store.path(), &profile.service, &scope)
            })?
            .models
            .iter()
            .find(|item| item.id == profile.model)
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
        crate::model_metadata::project(
            &document.models.services[&profile.service],
            &profile.model,
            self.catalog_model(id, credentials),
        )
    }
    fn capability(&self, id: &str, credentials: &impl CredentialStore) -> CapabilityView {
        use crate::model_metadata::Support;
        let model = self.configured_model(id).expect("accepted model");
        let metadata = self.metadata(id, credentials);
        let mut view = CapabilityView {
            available: metadata.thinking.state == Support::Supported,
            levels: Vec::new(),
            default_level: None,
            source: if metadata.thinking.source.is_empty() {
                "未知：模型思考能力未确认".to_owned()
            } else {
                metadata.thinking.source.clone()
            },
            note: None,
        };
        if view.available
            && let Some(reference) = crate::model_metadata::reference_effort(
                &self.accepted.as_ref().unwrap().models.services[&model.service_id],
                &model.model,
            )
        {
            view.levels = reference.levels;
            view.default_level = reference.default_level;
        }
        if let Some(actual) = self.catalog_model(id, credentials)
            && let Some(effort) = &actual.effort
        {
            view.available = !effort.levels.is_empty();
            view.levels = effort.levels.clone();
            view.default_level = effort.default_level.clone();
            view.source = "当前端点目录实际effort（认证/地址作用域已核对）".to_owned();
        }
        if self
            .catalog_model(id, credentials)
            .is_some_and(|model| model.has_issue(crate::model_catalog::CatalogField::EffortDefault))
        {
            view.default_level = None;
        }
        if model.backend() == crate::app_config::ServiceBackend::Custom {
            let declaration = self.accepted.as_ref().unwrap().models.services[&model.service_id]
                .reasoning
                .as_ref();
            if let Some(declaration) = declaration {
                view.available = true;
                view.levels = declaration.supported_levels.clone();
                view.default_level = None;
                view.source = format!(
                    "用户声明 {:?}：thinking.type / reasoning_content 回传",
                    declaration.dialect
                );
            } else {
                // Metadata does not supply the custom wire dialect needed for execution.
                view.available = false;
                view.source = "未知：自定义Chat须在配置文件声明方言与字段映射".to_owned();
            }
        }
        view
    }
    fn document(&self) -> Result<ConfigFile, String> {
        self.accepted
            .clone()
            .ok_or_else(|| "配置文件无效；先修复、恢复或明确新建配置".to_owned())
    }
    fn save_document(&mut self, document: &ConfigFile) -> Result<(), String> {
        let saved = self
            .store
            .save(&self.snapshot, document)
            .map_err(|error| error.to_string())?;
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
    fn execute_siwc(
        &mut self,
        command: crate::siwc_management::AccountCommand,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, ManagementError> {
        use crate::siwc_management::AccountCommand;
        let failure = |message: String| {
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
                self.account_version = Some(self.snapshot.version());
                self.accounts.login(registration).map_err(failure)?;
            }
            AccountCommand::Disconnect(registration) => {
                self.store.ensure_writable()?;
                self.account_version = Some(self.snapshot.version());
                self.accounts.disconnect(registration).map_err(failure)?;
            }
            AccountCommand::Select(registration) => {
                if self.accounts.status(&registration).is_none() {
                    return Err(failure("连接尚未验证或已移除；请刷新连接列表".to_owned()));
                }
                let service = self.bind_siwc_registration(&registration, credentials)?;
                return Ok(Effect::SiwcBound(service));
            }
            AccountCommand::ManageUsage => {
                crate::siwc_management::open_url(codebase_agent::siwc_auth::MANAGE_USAGE_URL)
                    .map_err(failure)?
            }
            AccountCommand::OpenLoginUrl => {
                let view = self.accounts.view();
                let url = view
                    .authorization_url
                    .as_deref()
                    .ok_or_else(|| failure("当前没有待完成授权链接".to_owned()))?;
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
                Some(codebase_agent::siwc_auth::ConnectionStatus::Ready)
            ) {
                let _ = self.start_background_catalog(&id, credentials);
            }
            return Ok(id);
        }
        let id = fresh_id("chatgpt", document.models.services.keys());
        let label = format!(
            "ChatGPT · 连接 {}",
            registration.chars().take(8).collect::<String>()
        );
        document.models.services.insert(
            id.clone(),
            ServiceSettings {
                display_name: Some(label),
                backend: crate::app_config::ServiceBackend::ChatgptSiwc,
                base_url: String::new(),
                auth,
                extra_body: serde_json::json!({}),
                reasoning: None,
            },
        );
        self.save_document(&document).map_err(|message| {
            ManagementError::failure(ManagementErrorKind::ConfigurationWrite, message)
        })?;
        // Account authentication commit and config binding have separate owners.
        // Directory discovery does not publish a working model or change defaults.
        if matches!(
            self.accounts.status(registration),
            Some(codebase_agent::siwc_auth::ConnectionStatus::Ready)
        ) && let Err(error) = self.start_background_catalog(&id, credentials)
        {
            self.catalog_errors.insert(id.clone(), error);
        }
        Ok(id)
    }

    fn collect_accounts(&mut self) -> bool {
        if self.accounts.busy() && self.account_version.as_ref() != Some(&self.snapshot.version()) {
            self.accounts.cancel();
            self.accounts
                .message("配置版本已变化；授权等待取消，迟到结果不绑定配置，已有有效账号认证保留");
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
                        .message("配置版本已变化；连接结果未绑定，已有配置与账号认证保留");
                } else {
                    if let Err(error) =
                        self.bind_siwc_registration(&registration, &SystemCredentials)
                    {
                        self.accounts.message(error.to_string());
                    }
                    if status != codebase_agent::siwc_auth::ConnectionStatus::Ready {
                        self.accounts
                            .message("身份已保存，但计划使用未授权；请重新登录授权");
                    }
                }
            }
        }
        changed
    }

    fn validate_provider_target(&self, edit: &ProviderEdit) -> Result<(), ManagementError> {
        if let Some((Some(profile_id), _)) = &edit.model {
            let document = self.document().map_err(|_| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    "配置文件无效；先修复、恢复或明确新建配置",
                )
            })?;
            let old = document.models.profiles.get(profile_id).ok_or_else(|| {
                ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    "编辑模型已移除",
                )
            })?;
            if edit.service.id.as_deref() != Some(old.service.as_str()) {
                return Err(ManagementError::failure(
                    ManagementErrorKind::InvalidConfiguration,
                    "模型不属于当前接入；草稿保留",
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
                "密钥输入仅用于本机认证",
            ));
        }
        if edit.model.is_some() != edit.service.service.backend.is_custom() {
            return Err(ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                "Custom必须配置模型；SDK仅配置接入",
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
                "配置文件无效；先修复、恢复或明确新建配置",
            )
        })?;
        let (profile_id, mut profile) = edit.model.clone().ok_or_else(|| {
            ManagementError::failure(
                ManagementErrorKind::InvalidConfiguration,
                "SDK不提供草稿模型测试",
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
            Err(_) => Err("测试未返回结果".to_owned()),
        };
        let job = self.draft_probe_job.take().unwrap();
        let _span = job.span.clone().entered();
        let result = if job.cancellation.is_cancelled() {
            tracing::info!(event = "probe_result_discarded", reason = "cancelled");
            Err("测试已取消，迟到结果未接受".to_owned())
        } else if job.version != self.snapshot.version()
            || (!job.draft_secret
                && job.auth_service.resolve_auth(credentials).ok().as_ref() != Some(&job.auth))
        {
            tracing::info!(event = "probe_result_discarded", reason = "scope_changed");
            Err("配置或凭据已变化，测试结果过期".to_owned())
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
    fn start_background_catalog(
        &mut self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Result<(), String> {
        let operation = codebase_agent::logging::new_operation_id();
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
        let service = document.models.services.get(id).ok_or("接入已移除")?;
        if service.backend == crate::app_config::ServiceBackend::ChatgptSiwc {
            self.store
                .ensure_writable()
                .map_err(|error| error.to_string())?;
        }
        let scope = crate::model_catalog::CatalogScope::of_at(
            service,
            credentials,
            crate::siwc_management::accounts_root(self.store.path()),
        )
        .map_err(|_| "目录准备失败；接入已保存，请检查地址和认证后在/models中重试".to_owned())?;
        // Configuration saves remain available outside a running TUI / Tokio runtime.
        let runtime =
            tokio::runtime::Handle::try_current().map_err(|_| "模型目录待获取；在/models中重试")?;
        let cancellation = TurnCancellation::new();
        let token = cancellation.clone();
        let captured = scope.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        runtime.spawn(
            async move {
                if sender
                    .send(crate::model_catalog::fetch(captured, token).await)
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
    ) -> Result<(), String> {
        let mut document = self.document()?;
        let before = document.models.profiles.len();
        for model in models {
            if crate::model_metadata::project(
                &document.models.services[service],
                &model.id,
                Some(model),
            )
            .refusal_for(
                if document.models.services[service].backend
                    == crate::app_config::ServiceBackend::OpenaiSdk
                    || document.models.services[service].backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc
                {
                    "responses"
                } else {
                    "chat_completions"
                },
            )
            .is_some()
            {
                continue;
            }
            if document
                .models
                .profiles
                .values()
                .any(|profile| profile.service == service && profile.model == model.id)
            {
                continue;
            }
            let capacity = crate::model_budget::capacity(
                &document.models.services[service],
                &model.id,
                Some(model),
            );
            if capacity.context.is_some_and(|context| context < 2) {
                continue;
            }
            let budget = crate::model_budget::initial_sdk(
                &document.models.services[service],
                &model.id,
                &capacity,
            )?;
            let profile = ProfileSettings {
                visible: true,
                display_name: Some(model.label.clone()),
                service: service.to_owned(),
                model: model.id.clone(),
                protocol: if document.models.services[service].backend
                    == crate::app_config::ServiceBackend::OpenaiSdk
                    || document.models.services[service].backend
                        == crate::app_config::ServiceBackend::ChatgptSiwc
                {
                    "responses".to_owned()
                } else {
                    "chat_completions".to_owned()
                },
                reasoning: if document.models.services[service].backend
                    == crate::app_config::ServiceBackend::ChatgptSiwc
                {
                    codebase_agent::ReasoningPolicy::ServiceDefault
                } else {
                    codebase_agent::ReasoningPolicy::Off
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
        if document.models.profiles.len() != before {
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
    let mut index = 1;
    loop {
        let id = format!("{prefix}-{index}");
        if !ids.contains(&&id) {
            return id;
        }
        index += 1;
    }
}

#[cfg(test)]
mod tests {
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
        profile.reasoning = codebase_agent::ReasoningPolicy::ServiceDefault;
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
                    reasoning: codebase_agent::ReasoningPolicy::ServiceDefault,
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
            codebase_agent::siwc_auth::ConnectionStatus::Ready,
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
        assert!(manager.accounts.view().message.contains("配置版本已变化"));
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
            codebase_agent::siwc_auth::ConnectionStatus::IdentityOnly,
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
        assert!(manager.accounts.view().message.contains("未授权"));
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
        sender.send(crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"small-one","context_window":1},{"id":"small-two","context_window":1}]}))).ok();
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
            sender.send(crate::model_catalog::parse(&body)).ok();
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
        assert!(manager.catalog_errors["deepseek"].contains("重复"));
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
                        .send(crate::model_catalog::parse(
                            &serde_json::json!({"data":[{"id":format!("new-{service}")}]}),
                        ))
                        .ok();
                }
            }
            assert!(manager.collect_catalog_with_credentials(&credentials));
            if let Some(sender) = second_sender {
                sender
                    .send(crate::model_catalog::parse(
                        &serde_json::json!({"data":[{"id":"new-strata"}]}),
                    ))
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
                .send(crate::model_catalog::parse(
                    &serde_json::json!({"data":[{"id":format!("new-{service}")}]}),
                ))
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
        assert!(manager.catalog_errors["strata"].contains("过期"));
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
                .send(crate::model_catalog::parse(
                    &serde_json::json!({"data":data}),
                ))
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
            .send(crate::model_catalog::parse(
                &serde_json::json!({"data":[{"id":"late-model"}]}),
            ))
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
        assert!(manager.catalog_errors["strata"].contains("过期"));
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
                .send(crate::model_catalog::parse(
                    &serde_json::json!({"data":[{"id":"late-model"}]}),
                ))
                .ok();
            assert!(manager.collect_catalog_with_credentials(&credentials));
            assert!(!manager.memory.catalogs.contains_key("strata"));
            assert!(manager.catalog_errors["strata"].contains("不可用"));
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
        manager.populate_sdk_profiles("deepseek", &models).unwrap();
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
        assert!(audio.unavailable.as_deref().unwrap().contains("文本输入"));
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
                reasoning: codebase_agent::ReasoningPolicy::Off,
                new_thread: false,
            })
            .unwrap();
        assert_eq!(selected.model, "future-model");
        assert!(
            manager
                .resolve_choice(&ModelChoice {
                    profile: "deepseek".to_owned(),
                    version: view.version,
                    reasoning: codebase_agent::ReasoningPolicy::Off,
                    new_thread: false
                })
                .err()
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
                .as_deref()
                .unwrap()
                .contains("已保存")
        );
        assert!(
            !view.catalogs["deepseek"]
                .error
                .as_deref()
                .unwrap()
                .contains("fake-secret")
        );
        assert!(!view.rows.iter().any(|row| {
            row.unavailable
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
    fn configure_default(manager: &mut ModelManagement, id: &str) -> Result<(), String> {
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
        manager.populate_sdk_profiles("deepseek", &models).unwrap();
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
        assert_eq!(added.protocol, "responses");
        assert_eq!(added.context_window_tokens, 1_047_576);
        assert_eq!(added.max_output_tokens, 8192);
        assert_eq!(added.reasoning, codebase_agent::ReasoningPolicy::Off);
        let unknown = after
            .models
            .profiles
            .values()
            .find(|p| p.model == "unknown-openai-model")
            .unwrap();
        assert_eq!(unknown.protocol, "responses");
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
        manager.populate_sdk_profiles("deepseek", &models).unwrap();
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
        manager.populate_sdk_profiles(&service, &models).unwrap();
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
        assert_eq!(defaults.reasoning, codebase_agent::ReasoningPolicy::Off);
        assert!(manager.current_id.is_none());
        let bytes = fs::read(&fixture.path).unwrap();
        let invalid = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"invalid","context_length":1,"max_output_tokens":200}]})).unwrap();
        assert!(manager.populate_sdk_profiles(&service, &invalid).is_ok());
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
            result.result.as_deref().unwrap().contains("通过"),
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
            sender.send(Ok("测试通过".to_owned())).unwrap();
            manager.draft_probe = Some(DraftProbeView {
                revision: 99,
                running: true,
                result: None,
            });
            manager.draft_probe_job = Some(DraftProbeJob {
                span: tracing::Span::current(),
                auth_service: service,
                auth: codebase_agent::ModelAuth::Bearer("captured-key".to_owned()),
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
                        manager
                            .draft_probe
                            .as_ref()
                            .unwrap()
                            .result
                            .as_deref()
                            .unwrap()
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
                        manager
                            .draft_probe
                            .as_ref()
                            .unwrap()
                            .result
                            .as_deref()
                            .unwrap()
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
        assert!(manager.catalog_errors["deepseek"].contains("过期"));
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
                == codebase_agent::ModelAuth::Bearer("wire-key-1".to_owned())
        );
        for _ in 0..100 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            if manager.collect_draft_probe_with_credentials(&credentials) {
                break;
            }
        }
        assert!(server.join().unwrap().contains("wire-key-1"));
        assert!(
            manager
                .draft_probe
                .as_ref()
                .unwrap()
                .result
                .as_deref()
                .unwrap()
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
        service.reasoning = Some(codebase_agent::ReasoningDeclaration {
            dialect: codebase_agent::ReasoningDialect::Mimo,
            supported_levels: Vec::new(),
        });
        manager.save_document(&document).unwrap();
        let config_bytes = fs::read(&fixture.path).unwrap();
        let mut model = manager.resolve("strata").unwrap();
        model.reasoning = codebase_agent::ReasoningPolicy::Enabled { effort: None };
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
        let bytes = manager.store.load_model_memory().unwrap().unwrap();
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
            Some("mock assembly failure"),
        );
        assert_eq!(restarted.store.load_model_memory().unwrap().unwrap(), bytes);
        let failed = ModelChoice {
            profile: "strata".to_owned(),
            version: restarted.snapshot.version(),
            reasoning: codebase_agent::ReasoningPolicy::Enabled {
                effort: Some("high".to_owned()),
            },
            new_thread: false,
        };
        assert!(restarted.resolve_choice(&failed).is_err());
        assert_eq!(restarted.store.load_model_memory().unwrap().unwrap(), bytes);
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
        assert_eq!(restarted.store.load_model_memory().unwrap().unwrap(), bytes);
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
                        codebase_agent::ReasoningPolicy::ServiceDefault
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
            .save_model_memory(&other_store.load().unwrap(), None, &bytes)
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
    fn memory_corruption_and_write_failure_do_not_break_configuration_or_model_selection() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let manager = fixture.management();
        let config = fs::read(&fixture.path).unwrap();
        manager
            .store
            .save_model_memory(&manager.snapshot, None, b"broken cache")
            .unwrap();
        drop(manager);
        let mut manager = fixture.management();
        assert!(
            manager
                .view()
                .memory_notice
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
            fixture.path.with_file_name("config.json.model-memory.json"),
            b"another instance changed cache",
        )
        .unwrap();
        manager.remember_selection(&snapshot);
        assert!(manager.memory_notice.as_deref().unwrap().contains("未保存"));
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
            .reasoning = Some(codebase_agent::ReasoningDeclaration {
            dialect: codebase_agent::ReasoningDialect::Mimo,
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
            reasoning: codebase_agent::ReasoningPolicy::Enabled { effort: None },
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
        model.reasoning = codebase_agent::ReasoningPolicy::Enabled {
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
        assert!(view.capabilities["deepseek"].source.contains("实际effort"));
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
        assert!(view.capabilities["deepseek"].source.contains("文档回退"));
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
                3 => {
                    captured.auth = codebase_agent::ModelAuth::Bearer("changed-fake-key".to_owned())
                }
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
                    Err("mock network unavailable".to_owned())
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
        assert_eq!(manager.config().unwrap().parallel_tools(), 2);
        assert_eq!(manager.config().unwrap().execution_capacity(), 2);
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
                .as_deref()
                .unwrap()
                .contains("cannot read")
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
        let view = manager.view();
        assert!(
            !manager
                .current_model
                .as_ref()
                .unwrap()
                .same_runtime_settings(&manager.resolve_working("strata").unwrap())
        );
        assert!(
            view.current_identity
                .unwrap()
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
            view.current_identity
                .unwrap()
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
                    reasoning: codebase_agent::ReasoningPolicy::Off,
                    new_thread: false,
                })
                .is_err()
        );
        assert!(manager.can_submit().is_err());
        assert!(manager.view().current_invalid);
        assert!(manager.current_identity().unwrap().contains("qwen3.8"));
    }
}
