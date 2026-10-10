//! Application commands for model management; UI drafts do not own configuration or credentials.

use crate::app_config::{
    AppConfig, Authentication, ConfigFile, ProfileSettings, ResolvedModel, ServiceSettings,
};
use crate::config_store::{ConfigSnapshot, ConfigStore, ConfigVersion};
use crate::credentials::{CredentialStore, SystemCredentials};
use crate::model_capabilities::{CapabilityMetadata, CapabilityScope, CapabilityView};
use crate::model_probe::ProbeKind;
use crate::model_runtime::ModelSnapshot;
use codebase_agent::{ProductionModelConfig, TurnCancellation};
use std::collections::BTreeMap;
use std::path::PathBuf;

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
pub(crate) struct ModelEdit {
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
    SaveProvider(Box<ProviderEdit>),
    ProbeProvider {
        edit: Box<ProviderEdit>,
        revision: u64,
    },
    SaveModel(Box<ModelEdit>),
    SaveService(Box<ServiceEdit>),
    DiscoverService(String),
    SetVisibility {
        service: String,
        profiles: Vec<(String, bool)>,
    },
    RemoveService(String),
    SetDefault(String),
    RemoveModel {
        id: String,
        stop_current: bool,
        clear_default: bool,
    },
    Reload,
    Restore,
    OpenConfig,
    CreateEmpty,
    StartProbe {
        profile: String,
        kind: ProbeKind,
    },
    CancelActivity,
    RefreshCapabilities(String),
}

pub(crate) enum Effect {
    Saved,
    Stopped,
    Reloaded,
    Opened,
    ServiceSaved(String),
    ProviderSaved,
}

#[derive(Clone)]
pub(crate) struct ModelRow {
    pub id: String,
    pub visible: bool,
    pub label: String,
    pub service_label: String,
    pub service_id: String,
    pub working_reasoning: codebase_agent::ReasoningPolicy,
    pub reasoning_available: bool,
    pub identity: String,
    pub current: bool,
    pub default: bool,
    pub unavailable: Option<String>,
    pub pending_update: bool,
    pub running_identity: Option<String>,
    pub settings_summary: String,
    pub capability_summary: String,
    pub text_probe: Option<String>,
    pub tool_probe: Option<String>,
}

#[derive(Clone)]
pub(crate) struct View {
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
    pub testing: Option<String>,
    pub draft_probe: Option<DraftProbeView>,
    pub capabilities: BTreeMap<String, CapabilityView>,
    pub catalogs: BTreeMap<String, crate::model_catalog::CatalogView>,
    pub memory_notice: Option<String>,
}

struct RunningProbe {
    profile: String,
    kind: ProbeKind,
    version: ConfigVersion,
    config: ProductionModelConfig,
    cancellation: TurnCancellation,
    receiver: tokio::sync::oneshot::Receiver<Result<String, String>>,
}
struct DraftProbeJob {
    auth_service: ServiceSettings,
    auth: codebase_agent::ModelAuth,
    draft_secret: bool,
    revision: u64,
    version: ConfigVersion,
    cancellation: TurnCancellation,
    receiver: tokio::sync::oneshot::Receiver<Result<String, String>>,
}
struct CatalogJob {
    populate: bool,
    service: String,
    version: ConfigVersion,
    scope: crate::model_catalog::CatalogScope,
    cancellation: TurnCancellation,
    receiver:
        tokio::sync::oneshot::Receiver<Result<Vec<crate::model_catalog::CatalogModel>, String>>,
}
struct CapabilityRecord {
    scope: CapabilityScope,
    metadata: CapabilityMetadata,
}
struct RunningCapabilities {
    profile: String,
    version: ConfigVersion,
    scope: CapabilityScope,
    cancellation: TurnCancellation,
    receiver: tokio::sync::oneshot::Receiver<Result<CapabilityMetadata, String>>,
}
struct ProbeRecord {
    version: ConfigVersion,
    config: ProductionModelConfig,
    status: String,
}

pub(crate) struct ModelManagement {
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
    running_probe: Option<RunningProbe>,
    probe_results: BTreeMap<(String, u8), ProbeRecord>,
    capability_records: BTreeMap<String, CapabilityRecord>,
    capability_errors: BTreeMap<String, String>,
    running_capabilities: Option<RunningCapabilities>,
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
            running_probe: None,
            probe_results: BTreeMap::new(),
            capability_records: BTreeMap::new(),
            capability_errors: BTreeMap::new(),
            running_capabilities: None,
        }
    }

    pub fn config(&self) -> Result<AppConfig, String> {
        AppConfig::from_document(
            self.accepted
                .as_ref()
                .ok_or("配置尚未有效；F4打开模型管理修复")?,
        )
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
        let Ok(auth) = model.access_settings().0.resolve_auth(&SystemCredentials) else {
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

    pub fn resolve(&self, id: &str) -> Result<ResolvedModel, String> {
        self.config()?
            .resolve_model(Some(id))
            .map(|model| crate::apply_debug_model(model, self.debug_compact))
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
        profile.reasoning = choice.reasoning.clone();
        AppConfig::from_document(&document)?
            .resolve_model(Some(&choice.profile))
            .map(|model| crate::apply_debug_model(model, self.debug_compact))
    }
    fn remembered_policy(
        &self,
        id: &str,
        credentials: &impl CredentialStore,
    ) -> Option<codebase_agent::ReasoningPolicy> {
        let stored = self.memory.preferences.get(id)?;
        let model = self.resolve(id).ok()?;
        let auth = model.access_settings().0.resolve_auth(credentials).ok()?;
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
        self.memory_notice=result.err().map(|_|"模型记忆未保存（文件冲突、路径保护或写入失败）；模型仍可使用，重启后可能需重新选择/发现".to_owned());
    }

    pub fn resolve_at(
        &mut self,
        id: &str,
        expected: &ConfigVersion,
    ) -> Result<ResolvedModel, String> {
        self.poll();
        if &self.snapshot.version() != expected {
            return Err("选择后的配置版本已变化；重新打开模型管理并确认".to_owned());
        }
        self.resolve(id)
    }

    pub fn poll(&mut self) -> bool {
        let version = self.snapshot.version();
        let error = self.file_error.clone();
        let _ = self.reload_file();
        let completed = self.collect_draft_probe()
            | self.collect_probe()
            | self.collect_capabilities()
            | self.collect_catalog();
        completed || version != self.snapshot.version() || error != self.file_error
    }

    fn reload_file(&mut self) -> Result<(), String> {
        let snapshot = match self.store.load() {
            Ok(snapshot) => snapshot,
            Err(error) => {
                self.file_error = Some(error.clone());
                self.snapshot = ConfigSnapshot::unreadable(error.clone());
                return Err(format!(
                    "文件读取失败，旧有效设置保留；成功重新加载前禁止提交：{error}"
                ));
            }
        };
        let error = snapshot.document.as_ref().err().cloned();
        if let Ok(document) = &snapshot.document {
            self.accepted = Some(document.clone());
        }
        self.snapshot = snapshot;
        self.file_error = error;
        if let Some(error) = &self.file_error {
            return Err(format!("文件未接受；旧有效设置保留：{error}"));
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
                            Err(error) => Some(error),
                        }
                    }
                };
                let capability = self.capability(id, credentials);
                let capability_summary = capability.summary();
                let reasoning_available =
                    capability.available && profile.protocol == "chat_completions";
                capabilities.insert(id.clone(), capability);
                rows.push(ModelRow {
                    id: id.clone(),
                    visible: profile.visible,
                    label: profile.display_name.clone().unwrap_or_else(|| id.clone()),
                    service_label: service
                        .display_name
                        .clone()
                        .unwrap_or_else(|| profile.service.clone()),
                    service_id: profile.service.clone(),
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
                    default: document.models.default_profile.as_ref() == Some(id),
                    unavailable,
                    pending_update: self.current_id.as_ref() == Some(id)
                        && self.current_model.as_ref().is_some_and(|active| {
                            self.resolve_working(id)
                                .is_ok_and(|saved| !active.same_runtime_settings(&saved))
                        }),
                    running_identity: if self.current_id.as_ref() == Some(id) {
                        self.current_identity()
                    } else {
                        None
                    },
                    settings_summary: self
                        .resolve(id)
                        .expect("validated profile")
                        .details_with_display_name(None),
                    capability_summary,
                    text_probe: self.probe_status(id, ProbeKind::Text, credentials),
                    tool_probe: self.probe_status(id, ProbeKind::Tools, credentials),
                });
            }
        }

        let mut catalogs = BTreeMap::new();
        if let Some(document) = &self.accepted {
            for (id, service) in &document.models.services {
                let scope = crate::model_catalog::CatalogScope::of(service, credentials).ok();
                let record = self.memory.catalogs.get(id).filter(|record| {
                    scope.as_ref().is_some_and(|scope| {
                        record.scope == self.memory.catalog_scope(self.store.path(), id, scope)
                    })
                });
                catalogs.insert(
                    id.clone(),
                    crate::model_catalog::CatalogView {
                        models: record.map_or(Vec::new(), |record| record.models.clone()),
                        source: if record.is_some() {
                            "端点目录缓存（可跨重启；认证/地址作用域已核对）"
                        } else {
                            "尚未发现；已有模型来自用户配置"
                        }
                        .to_owned(),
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
            capabilities,
            catalogs,
            draft_probe: self.draft_probe.clone(),
            memory_notice: self.memory_notice.clone(),
            testing: self
                .running_probe
                .as_ref()
                .map(|probe| format!("{}：{}（Esc取消）", probe.profile, probe.kind.label()))
                .or_else(|| {
                    self.running_capabilities
                        .as_ref()
                        .map(|job| format!("{}：能力获取（20秒，Esc取消）", job.profile))
                })
                .or_else(|| {
                    self.catalog_job
                        .as_ref()
                        .map(|job| format!("{}：目录获取（20秒，Esc取消）", job.service))
                }),
            version: self.snapshot.version(),
            path: self.store.path().to_owned(),
            document: self.accepted.clone(),
            rows,
            file_error: self.file_error.clone(),
            write_error: self.store.ensure_writable().err(),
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

    pub fn execute(&mut self, command: Command) -> Result<Effect, String> {
        self.execute_with_credentials(command, &SystemCredentials)
    }

    pub fn execute_at(
        &mut self,
        command: Command,
        expected: &ConfigVersion,
    ) -> Result<Effect, String> {
        if matches!(
            command,
            Command::StartProbe { .. }
                | Command::ProbeProvider { .. }
                | Command::RefreshCapabilities(_)
                | Command::DiscoverService(_)
        ) {
            self.poll();
        }
        if !matches!(
            command,
            Command::Reload | Command::OpenConfig | Command::CancelActivity
        ) && &self.snapshot.version() != expected
        {
            return Err("配置版本已变化；保留草稿，请重新加载并确认修改".to_owned());
        }
        self.execute(command)
    }

    fn execute_with_credentials(
        &mut self,
        command: Command,
        credentials: &impl CredentialStore,
    ) -> Result<Effect, String> {
        match command {
            Command::SaveProvider(edit) => {
                self.cancel_draft_probe();
                self.validate_provider_target(&edit)?;
                let ProviderEdit { service, model } = *edit;
                if let Some((profile_id, profile)) = model {
                    self.execute_with_credentials(
                        Command::SaveModel(Box::new(ModelEdit {
                            expected_version: service.expected_version,
                            profile_id,
                            service_id: service.id,
                            profile,
                            service: service.service,
                            secret: service.secret,
                            confirm_shared: service.confirm_shared,
                        })),
                        credentials,
                    )?;
                } else {
                    let effect = self.execute_with_credentials(
                        Command::SaveService(Box::new(service)),
                        credentials,
                    )?;
                    if let Effect::ServiceSaved(id) = effect {
                        // Preparation runs independently of the configuration overlay.
                        if let Err(error) = self.start_background_catalog(&id, credentials) {
                            self.catalog_errors.insert(id, error);
                        }
                    }
                }
                Ok(Effect::ProviderSaved)
            }
            Command::ProbeProvider { edit, revision } => {
                self.reload_file()?;
                self.validate_provider_target(&edit)?;
                if edit.service.expected_version != self.snapshot.version() {
                    return Err("配置版本已变化；测试未启动".to_owned());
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
                let model =
                    AppConfig::from_document(&document)?.resolve_model(Some(&profile_id))?;
                let auth_service = document.models.services[&service_id].clone();
                let snapshot = ModelSnapshot::prepare_with_credentials(model, &draft_credentials)?;
                let auth = snapshot.config.catalog_target().1.clone();
                self.cancel_draft_probe();
                let cancellation = TurnCancellation::new();
                let token = cancellation.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(async move {
                    let _ = sender
                        .send(crate::model_probe::run(snapshot, ProbeKind::Text, token).await);
                });
                self.draft_probe_job = Some(DraftProbeJob {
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
            Command::SaveService(edit) => {
                if edit.expected_version != self.snapshot.version() {
                    return Err("接入表单版本冲突；草稿保留".to_owned());
                }
                if edit.secret.is_some()
                    && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
                {
                    return Err("密钥输入仅用于本机认证".to_owned());
                }
                let mut document = self.document()?;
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
                        return Err(
                            "MiMo API与Token Plan密钥不通用；请明确更换认证或新密钥".to_owned()
                        );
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
                        return Err(format!(
                            "共享接入修改影响：{}；确认后保存",
                            affected.join("、")
                        ));
                    }
                }
                document
                    .models
                    .services
                    .insert(id.clone(), edit.service.clone());
                let saved = if let Some(secret) = edit.secret {
                    self.store.save_with_secret(
                        &self.snapshot,
                        document,
                        &id,
                        &secret,
                        credentials,
                    )?
                } else {
                    self.store.save(&self.snapshot, &document)?
                };
                self.accept(saved);
                Ok(Effect::ServiceSaved(id))
            }
            Command::DiscoverService(id) => {
                self.poll();
                if self.catalog_job.is_some()
                    || self.running_probe.is_some()
                    || self.running_capabilities.is_some()
                {
                    return Err("已有获取/验证；先取消或等待".to_owned());
                }
                let document = self.document()?;
                let service = document.models.services.get(&id).ok_or("接入已移除")?;
                let scope = crate::model_catalog::CatalogScope::of(service, credentials)?;
                let cancellation = TurnCancellation::new();
                let token = cancellation.clone();
                let captured = scope.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(async move {
                    let _ = sender.send(crate::model_catalog::fetch(captured, token).await);
                });
                self.catalog_job = Some(CatalogJob {
                    populate: !service.backend.is_custom(),
                    service: id,
                    version: self.snapshot.version(),
                    scope,
                    cancellation,
                    receiver,
                });
                Ok(Effect::Opened)
            }
            Command::SetVisibility { service, profiles } => {
                let mut document = self.document()?;
                for (id, visible) in profiles {
                    let profile = document.models.profiles.get_mut(&id).ok_or("模型已移除")?;
                    if profile.service != service {
                        return Err("模型接入引用已变化".to_owned());
                    }
                    profile.visible = visible;
                }
                self.save_document(&document)?;
                Ok(Effect::Saved)
            }
            Command::RemoveService(id) => {
                let mut document = self.document()?;
                let removed = document
                    .models
                    .profiles
                    .iter()
                    .filter(|(_, profile)| profile.service == id)
                    .map(|(id, _)| id.clone())
                    .collect::<Vec<_>>();
                let stopped = self
                    .current_id
                    .as_ref()
                    .is_some_and(|id| removed.contains(id));
                document
                    .models
                    .profiles
                    .retain(|_, profile| profile.service != id);
                if document
                    .models
                    .default_profile
                    .as_ref()
                    .is_some_and(|id| removed.contains(id))
                {
                    document.models.default_profile = None;
                }
                document.models.services.remove(&id).ok_or("接入已移除")?;
                self.save_document(&document)?;
                Ok(if stopped {
                    Effect::Stopped
                } else {
                    Effect::Saved
                })
            }
            Command::CancelActivity => {
                self.cancel_draft_probe();
                if let Some(probe) = &self.running_probe {
                    probe.cancellation.cancel();
                }
                if let Some(job) = &self.catalog_job {
                    job.cancellation.cancel();
                }
                if let Some(job) = &self.running_capabilities {
                    job.cancellation.cancel();
                }
                Ok(Effect::Opened)
            }
            Command::RefreshCapabilities(profile) => {
                self.poll();
                if self.running_probe.is_some()
                    || self.running_capabilities.is_some()
                    || self.catalog_job.is_some()
                {
                    return Err("已有验证/能力获取；先取消或等待".to_owned());
                }
                if self.file_error.is_some() {
                    return Err("文件无效；先修复再获取能力".to_owned());
                }
                let model = self.resolve(&profile)?;
                if model.backend() != crate::app_config::ServiceBackend::DeepseekSdk {
                    return Err("只有DeepSeek SDK获取effort元数据；MiMo仅声明启停，自定义须明确声明兼容能力".to_owned());
                }
                let snapshot = ModelSnapshot::prepare_with_credentials(model, credentials)?;
                let scope = CapabilityScope::of(&snapshot);
                let cancellation = TurnCancellation::new();
                let token = cancellation.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(async move {
                    let _ = sender.send(crate::model_capabilities::fetch(snapshot, token).await);
                });
                self.running_capabilities = Some(RunningCapabilities {
                    profile,
                    version: self.snapshot.version(),
                    scope,
                    cancellation,
                    receiver,
                });
                Ok(Effect::Opened)
            }
            Command::StartProbe { profile, kind } => {
                self.poll();
                if self.running_probe.is_some() || self.running_capabilities.is_some() {
                    return Err("已有测试；先取消或等待完成".to_owned());
                }
                if self.file_error.is_some() {
                    return Err("配置文件无效；先修复再测试".to_owned());
                }
                let snapshot =
                    ModelSnapshot::prepare_with_credentials(self.resolve(&profile)?, credentials)?;
                let config = snapshot.config.clone();
                let cancellation = TurnCancellation::new();
                let task_cancellation = cancellation.clone();
                let (sender, receiver) = tokio::sync::oneshot::channel();
                tokio::spawn(async move {
                    let _ = sender
                        .send(crate::model_probe::run(snapshot, kind, task_cancellation).await);
                });
                self.running_probe = Some(RunningProbe {
                    profile,
                    kind,
                    version: self.snapshot.version(),
                    config,
                    cancellation,
                    receiver,
                });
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
                editor
                    .arg(self.store.path())
                    .spawn()
                    .map_err(|_| "无法打开系统编辑器；可按显示位置自行查看")?;
                Ok(Effect::Opened)
            }
            Command::SetDefault(id) => {
                let mut document = self.document()?;
                if !document.models.profiles.contains_key(&id) {
                    return Err("默认模型必须是已保存的模型".to_owned());
                }
                document.models.default_profile = Some(id);
                self.save_document(&document)?;
                Ok(Effect::Saved)
            }
            Command::RemoveModel {
                id,
                stop_current,
                clear_default,
            } => {
                let mut document = self.document()?;
                if !document.models.profiles.contains_key(&id) {
                    return Err("模型不存在；重新加载后再操作".to_owned());
                }
                let is_current = self.current_id.as_ref() == Some(&id);
                let is_default = document.models.default_profile.as_ref() == Some(&id);
                if is_current && !stop_current {
                    return Err("移除当前模型必须确认停止使用".to_owned());
                }
                if is_default && !clear_default {
                    return Err("移除默认模型必须确认清空默认".to_owned());
                }
                document.models.profiles.remove(&id);
                if is_default {
                    document.models.default_profile = None;
                }
                self.save_document(&document)?;
                Ok(if is_current {
                    Effect::Stopped
                } else {
                    Effect::Saved
                })
            }
            Command::SaveModel(edit) => {
                if edit.expected_version != self.snapshot.version() {
                    return Err(
                        "表单打开后配置版本已变化；草稿保留，请重新加载并确认修改".to_owned()
                    );
                }
                if edit.secret.is_some()
                    && !matches!(edit.service.auth, Authentication::LocalCredential { .. })
                {
                    return Err("密钥输入只适用于本机认证；更换来源后不保存残留密钥".to_owned());
                }
                let mut document = self.document()?;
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
                        return Err("MiMo API 与 Token Plan 的密钥不通用；草稿保留，请录入新密钥或明确更换认证来源/引用".to_owned());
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
                    return Err(format!(
                        "共享服务修改影响：{}；请确认后保存",
                        affected.join("、")
                    ));
                }
                if edit
                    .profile_id
                    .as_ref()
                    .is_some_and(|id| !document.models.profiles.contains_key(id))
                {
                    return Err("编辑模型已被移除；重新加载后再添加".to_owned());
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
                Ok(Effect::Saved)
            }
        }
    }

    fn collect_catalog(&mut self) -> bool {
        self.collect_catalog_with_credentials(&SystemCredentials)
    }
    fn collect_catalog_with_credentials(&mut self, credentials: &impl CredentialStore) -> bool {
        let mut completed = false;
        if let Some(job) = self.catalog_job.take() {
            match self.finish_catalog_job(job, credentials) {
                Ok(()) => completed = true,
                Err(job) => self.catalog_job = Some(job),
            }
        }
        let jobs = std::mem::take(&mut self.background_catalogs);
        for job in jobs {
            match self.finish_catalog_job(job, credentials) {
                Ok(()) => completed = true,
                Err(job) => self.background_catalogs.push(job),
            }
        }
        completed
    }

    fn finish_catalog_job(
        &mut self,
        mut job: CatalogJob,
        credentials: &impl CredentialStore,
    ) -> Result<(), CatalogJob> {
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return Err(job),
            Err(_) => Err("目录未返回结果".to_owned()),
        };
        let current = self
            .accepted
            .as_ref()
            .and_then(|document| document.models.services.get(&job.service))
            .and_then(|service| crate::model_catalog::CatalogScope::of(service, credentials).ok());
        if job.cancellation.is_cancelled() {
            self.catalog_errors
                .insert(job.service, "目录已取消，迟到结果未接受".to_owned());
        } else if self.snapshot.version() != job.version || current.as_ref() != Some(&job.scope) {
            self.catalog_errors
                .insert(job.service, "目录过期；配置/凭据作用域变化".to_owned());
        } else {
            match result {
                Ok(models) => {
                    if job.populate {
                        if let Err(error) = self.populate_sdk_profiles(&job.service, &models) {
                            self.catalog_errors.insert(job.service, error);
                            return Ok(());
                        }
                    }
                    self.catalog_errors.remove(&job.service);
                    let scope =
                        self.memory
                            .catalog_scope(self.store.path(), &job.service, &job.scope);
                    self.memory
                        .catalogs
                        .insert(job.service, crate::model_memory::Catalog { scope, models });
                    self.persist_memory();
                }
                Err(error) => {
                    self.catalog_errors.insert(job.service, error);
                }
            }
        }
        Ok(())
    }
    fn capability(&self, id: &str, credentials: &impl CredentialStore) -> CapabilityView {
        let model = self.resolve(id).expect("accepted model");
        let (available, levels, default_level, source) = match model.backend() {
            crate::app_config::ServiceBackend::DeepseekSdk => (
                true,
                vec!["low".to_owned(), "high".to_owned(), "max".to_owned()],
                Some("high".to_owned()),
                "DeepSeek官方文档回退（非实时API）".to_owned(),
            ),
            crate::app_config::ServiceBackend::MimoApiSdk => (
                true,
                Vec::new(),
                None,
                "MiMo API官方文档：仅启停，无强度档位".to_owned(),
            ),
            crate::app_config::ServiceBackend::MimoTokenPlanSdk => (
                true,
                Vec::new(),
                None,
                "MiMo Token Plan：按MiMo兼容启停，不共用API发现缓存".to_owned(),
            ),
            crate::app_config::ServiceBackend::Custom => {
                let declaration = self.accepted.as_ref().unwrap().models.services
                    [&model.service_id]
                    .reasoning
                    .as_ref();
                declaration.map_or(
                    (
                        false,
                        Vec::new(),
                        None,
                        "未知：自定义Chat须高级/文件声明方言与字段映射".to_owned(),
                    ),
                    |declaration| {
                        (
                            true,
                            declaration.supported_levels.clone(),
                            None,
                            format!(
                                "用户声明 {:?}：thinking.type / reasoning_content 回传",
                                declaration.dialect
                            ),
                        )
                    },
                )
            }
        };
        let mut view = CapabilityView {
            available,
            levels,
            default_level,
            source,
            note: self.capability_errors.get(id).cloned(),
            model: model.model.clone(),
            backend: model.backend(),
            endpoint: model.endpoint().to_owned(),
        };
        if let Some(service) = self
            .accepted
            .as_ref()
            .and_then(|document| document.models.services.get(&model.service_id))
            && let Ok(scope) = crate::model_catalog::CatalogScope::of(service, credentials)
            && let Some(record) = self
                .memory
                .catalogs
                .get(&model.service_id)
                .filter(|record| {
                    record.scope
                        == self
                            .memory
                            .catalog_scope(self.store.path(), &model.service_id, &scope)
                })
            && let Some(metadata) = record
                .models
                .iter()
                .find(|item| item.id == model.model)
                .and_then(|item| item.effort.as_ref())
            && view.available
        {
            view.levels = metadata.levels.clone();
            view.default_level = metadata.default_level.clone();
            view.source = "当前端点目录实际effort（认证/地址作用域已核对）".to_owned();
        }
        if let Some(record) = self.capability_records.get(id)
            && let Ok(config) = model.model_config_with_credentials(credentials)
        {
            let snapshot = ModelSnapshot { model, config };
            if record.scope == CapabilityScope::of(&snapshot) {
                view.levels = record.metadata.levels.clone();
                view.default_level = record.metadata.default_level.clone();
                view.source = "DeepSeek /models实际元数据（作用域已核对）".to_owned();
            }
        }
        view
    }
    fn collect_capabilities(&mut self) -> bool {
        self.collect_capabilities_with_credentials(&SystemCredentials)
    }
    fn collect_capabilities_with_credentials(
        &mut self,
        credentials: &impl CredentialStore,
    ) -> bool {
        let Some(job) = self.running_capabilities.as_mut() else {
            return false;
        };
        let result = match job.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return false,
            Err(_) => Err("能力获取未返回结果".to_owned()),
        };
        let job = self
            .running_capabilities
            .take()
            .expect("running capabilities");
        let current = self
            .resolve(&job.profile)
            .and_then(|model| ModelSnapshot::prepare_with_credentials(model, credentials))
            .map(|snapshot| CapabilityScope::of(&snapshot));
        if job.cancellation.is_cancelled() {
            self.capability_errors
                .insert(job.profile, "能力获取已取消，迟到结果未接受".to_owned());
        } else if job.version != self.snapshot.version()
            || current.as_ref().ok() != Some(&job.scope)
        {
            self.capability_errors.insert(
                job.profile,
                "能力获取结果过期；配置/凭据作用域已变化".to_owned(),
            );
        } else {
            match result {
                Ok(metadata) => {
                    self.capability_errors.remove(&job.profile);
                    self.capability_records.insert(
                        job.profile,
                        CapabilityRecord {
                            scope: job.scope,
                            metadata,
                        },
                    );
                }
                Err(error) => {
                    self.capability_errors.insert(job.profile, error);
                }
            }
        }
        true
    }

    fn probe_status(
        &self,
        id: &str,
        kind: ProbeKind,
        credentials: &impl CredentialStore,
    ) -> Option<String> {
        let record = self.probe_results.get(&(id.to_owned(), kind as u8))?;
        if record.version != self.snapshot.version()
            || !self
                .resolve(id)
                .and_then(|model| model.model_config_with_credentials(credentials))
                .is_ok_and(|config| config == record.config)
        {
            Some("已过期；重新测试".to_owned())
        } else {
            Some(record.status.clone())
        }
    }

    fn collect_probe(&mut self) -> bool {
        let Some(probe) = self.running_probe.as_mut() else {
            return false;
        };
        let result = match probe.receiver.try_recv() {
            Ok(result) => result,
            Err(tokio::sync::oneshot::error::TryRecvError::Empty) => return false,
            Err(_) => Err("测试任务结束但没有结果".to_owned()),
        };
        let probe = self.running_probe.take().expect("running probe");
        let result = if probe.cancellation.is_cancelled() {
            Err("测试已取消；迟到结果已丢弃，服务端是否停止未确认".to_owned())
        } else {
            result
        };
        self.probe_results.insert(
            (probe.profile, probe.kind as u8),
            ProbeRecord {
                version: probe.version,
                config: probe.config,
                status: result.unwrap_or_else(|error| error),
            },
        );
        true
    }

    fn document(&self) -> Result<ConfigFile, String> {
        self.accepted
            .clone()
            .ok_or_else(|| "配置文件无效；先修复、恢复或明确新建配置".to_owned())
    }
    fn save_document(&mut self, document: &ConfigFile) -> Result<(), String> {
        let saved = self.store.save(&self.snapshot, document)?;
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
    fn validate_provider_target(&self, edit: &ProviderEdit) -> Result<(), String> {
        if let Some((Some(profile_id), _)) = &edit.model {
            let document = self.document()?;
            let old = document
                .models
                .profiles
                .get(profile_id)
                .ok_or("编辑模型已移除")?;
            if edit.service.id.as_deref() != Some(old.service.as_str()) {
                return Err("模型不属于当前接入；草稿保留".to_owned());
            }
        }
        if edit.service.secret.is_some()
            && !matches!(
                edit.service.service.auth,
                Authentication::LocalCredential { .. }
            )
        {
            return Err("密钥输入仅用于本机认证".to_owned());
        }
        if edit.model.is_some() != edit.service.service.backend.is_custom() {
            return Err("Custom必须配置模型；SDK仅配置接入".to_owned());
        }
        Ok(())
    }
    fn provider_draft_document(&self, edit: &ProviderEdit) -> Result<(ConfigFile, String), String> {
        let mut document = self.document()?;
        let (profile_id, mut profile) = edit.model.clone().ok_or("SDK不提供草稿模型测试")?;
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
        let result = if job.cancellation.is_cancelled() {
            Err("测试已取消，迟到结果未接受".to_owned())
        } else if job.version != self.snapshot.version()
            || (!job.draft_secret
                && job.auth_service.resolve_auth(credentials).ok().as_ref() != Some(&job.auth))
        {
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
        let document = self.document()?;
        let service = document.models.services.get(id).ok_or("接入已移除")?;
        let scope = crate::model_catalog::CatalogScope::of(service, credentials)?;
        // Configuration saves remain available outside a running TUI / Tokio runtime.
        let runtime =
            tokio::runtime::Handle::try_current().map_err(|_| "模型目录待获取；在/models中重试")?;
        let cancellation = TurnCancellation::new();
        let token = cancellation.clone();
        let captured = scope.clone();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        runtime.spawn(async move {
            let _ = sender.send(crate::model_catalog::fetch(captured, token).await);
        });
        for job in self
            .background_catalogs
            .iter()
            .filter(|job| job.service == id)
        {
            job.cancellation.cancel();
        }
        self.background_catalogs.retain(|job| job.service != id);
        self.background_catalogs.push(CatalogJob {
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
            if document
                .models
                .profiles
                .values()
                .any(|profile| profile.service == service && profile.model == model.id)
            {
                continue;
            }
            let context = model.context.unwrap_or(DEFAULT_CONTEXT_TOKENS);
            let output = model.output.unwrap_or(DEFAULT_OUTPUT_TOKENS);
            let profile = ProfileSettings {
                visible: true,
                display_name: Some(model.label.clone()),
                service: service.to_owned(),
                model: model.id.clone(),
                protocol: "chat_completions".to_owned(),
                reasoning: codebase_agent::ReasoningPolicy::Off,
                context_window_tokens: context,
                max_output_tokens: output,
                output_reserve_tokens: output,
                compact_threshold_tokens: context.saturating_sub(output).saturating_mul(4) / 5,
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
        if let Some(probe) = &self.running_probe {
            probe.cancellation.cancel();
        }
        if let Some(job) = &self.running_capabilities {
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
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::fs;

    struct Fixture {
        directory: PathBuf,
        path: PathBuf,
    }
    impl Fixture {
        fn new(contents: Option<&str>) -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let directory = std::env::temp_dir()
                .join(format!("model-management-{}-{stamp}", std::process::id()));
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
            (262144, 4096)
        );
        assert_eq!(defaults.compact_threshold_tokens, (262144 - 4096) * 4 / 5);
        assert_eq!(metadata.compact_threshold_tokens, (131072 - 8192) * 4 / 5);
        assert!(defaults.visible);
        assert_eq!(defaults.reasoning, codebase_agent::ReasoningPolicy::Off);
        assert!(manager.current_id.is_none());
        let bytes = fs::read(&fixture.path).unwrap();
        let invalid = crate::model_catalog::parse(&serde_json::json!({"data":[{"id":"invalid","context_length":100,"max_output_tokens":200}]})).unwrap();
        assert!(manager.populate_sdk_profiles(&service, &invalid).is_err());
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
        restored
            .execute(Command::SetDefault("deepseek".to_owned()))
            .unwrap();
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
            restarted.view_with_credentials(&credentials).catalogs["strata"].models[0].id,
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
        assert!(
            restarted.view_with_credentials(&credentials).catalogs["strata"]
                .models
                .is_empty()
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
        manager
            .execute(Command::SetDefault("strata".to_owned()))
            .unwrap();
        assert!(
            manager
                .resolve_choice(&choice)
                .err()
                .unwrap()
                .contains("变化")
        );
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
                    manager
                        .execute(Command::SetDefault("strata".to_owned()))
                        .unwrap();
                }
            }
            manager.catalog_job = Some(CatalogJob {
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
        }
        assert_eq!(
            manager.view().catalogs["strata"].models[0].context,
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
            assert!(
                manager
                    .execute(Command::SetDefault("missing".to_owned()))
                    .is_err()
            );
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
            .execute(Command::SaveModel(Box::new(draft)))
            .unwrap();
        manager
            .execute(Command::SetDefault("deepseek".to_owned()))
            .unwrap();
        let view = manager.view();
        let current = view.rows.iter().find(|row| row.current).unwrap();
        assert_eq!(current.id, "strata");
        assert_eq!(current.label, "中文重命名 🚀");
        assert!(
            view.rows
                .iter()
                .find(|row| row.id == "deepseek")
                .unwrap()
                .default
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
                .execute_with_credentials(Command::SaveModel(Box::new(draft)), &credentials)
                .err()
                .unwrap()
                .contains("共享服务")
        );
        assert_eq!(credentials.0.borrow().len(), 1);
        let mut draft = edit(&manager, "strata");
        draft.secret = Some("fake-replacement-key".to_owned());
        draft.confirm_shared = true;
        manager
            .execute_with_credentials(Command::SaveModel(Box::new(draft)), &credentials)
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
        assert!(
            manager
                .execute_with_credentials(Command::SaveModel(Box::new(draft)), &credentials)
                .err()
                .unwrap()
                .contains("不通用")
        );
        assert_eq!(credentials.0.borrow().len(), 1);
        let mut draft = edit(&manager, "deepseek");
        draft.service.backend = crate::app_config::ServiceBackend::MimoTokenPlanSdk;
        draft.secret = Some("fake-token-plan-key".to_owned());
        manager
            .execute_with_credentials(Command::SaveModel(Box::new(draft)), &credentials)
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
                .execute(Command::SaveModel(Box::new(draft)))
                .err()
                .unwrap()
                .contains("版本已变化")
        );
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
        let mut draft = edit(&manager, "strata");
        draft.service.auth = Authentication::BearerEnv {
            variable: "EXPLICIT_ENV".to_owned(),
        };
        draft.secret = Some("residual-fake-key".to_owned());
        assert!(
            manager
                .execute(Command::SaveModel(Box::new(draft)))
                .err()
                .unwrap()
                .contains("残留密钥")
        );
        assert_eq!(fs::read_to_string(&fixture.path).unwrap(), external);
    }

    #[test]
    fn removing_current_default_requires_both_explicit_decisions_and_only_returns_stop_effect() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("deepseek".to_owned()));
        assert!(
            manager
                .execute(Command::RemoveModel {
                    id: "deepseek".to_owned(),
                    stop_current: false,
                    clear_default: true
                })
                .is_err()
        );
        assert!(
            manager
                .execute(Command::RemoveModel {
                    id: "deepseek".to_owned(),
                    stop_current: true,
                    clear_default: false
                })
                .is_err()
        );
        assert!(matches!(
            manager
                .execute(Command::RemoveModel {
                    id: "deepseek".to_owned(),
                    stop_current: true,
                    clear_default: true
                })
                .unwrap(),
            Effect::Stopped
        ));
        assert_eq!(manager.current_id.as_deref(), Some("deepseek")); // Root has not accepted the stop yet.
        assert!(
            manager
                .accepted
                .as_ref()
                .unwrap()
                .models
                .default_profile
                .is_none()
        );
        assert!(
            !manager
                .accepted
                .as_ref()
                .unwrap()
                .models
                .profiles
                .contains_key("deepseek")
        );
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
            manager
                .execute(Command::OpenConfig)
                .err()
                .unwrap()
                .contains("bound repository")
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
            .execute(Command::SaveModel(Box::new(draft)))
            .unwrap();
        let view = manager.view();
        let added = view
            .rows
            .iter()
            .find(|row| row.label == "通用自定义")
            .unwrap();
        assert!(added.unavailable.is_some());
        assert!(!added.current);
        assert!(!added.default);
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
        assert!(
            manager
                .execute(Command::SetDefault("strata".to_owned()))
                .is_err()
        );
        manager.execute(Command::Reload).unwrap();
        manager
            .execute(Command::SetDefault("strata".to_owned()))
            .unwrap();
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
            view.rows
                .iter()
                .find(|row| row.id == "strata")
                .unwrap()
                .pending_update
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
            !manager
                .view()
                .rows
                .iter()
                .find(|row| row.current)
                .unwrap()
                .pending_update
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
            !view
                .rows
                .iter()
                .find(|row| row.current)
                .unwrap()
                .pending_update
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
        assert!(manager.resolve_at("strata-responses", &version).is_err());
        assert!(manager.can_submit().is_err());
        assert!(manager.view().current_invalid);
        assert!(manager.current_identity().unwrap().contains("qwen3.8"));
    }

    #[test]
    fn capability_failures_keep_valid_metadata_but_changed_credentials_and_versions_reject_late_results()
     {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = crate::app_config::ServiceBackend::DeepseekSdk;
        service.auth = Authentication::LocalCredential {
            reference: "metadata-fake".to_owned(),
        };
        manager.save_document(&document).unwrap();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("metadata-fake".to_owned(), "fake-A".to_owned());
        let snapshot = ModelSnapshot::prepare_with_credentials(
            manager.resolve("deepseek").unwrap(),
            &credentials,
        )
        .unwrap();
        let scope = CapabilityScope::of(&snapshot);
        let original = CapabilityMetadata {
            levels: vec!["max".to_owned(), "low".to_owned()],
            default_level: Some("low".to_owned()),
        };
        manager.capability_records.insert(
            "deepseek".to_owned(),
            CapabilityRecord {
                scope: scope.clone(),
                metadata: original.clone(),
            },
        );
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.running_capabilities = Some(RunningCapabilities {
            profile: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope: scope.clone(),
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender.send(Err("network failure".to_owned())).unwrap();
        assert!(manager.collect_capabilities_with_credentials(&credentials));
        let view = manager.view_with_credentials(&credentials);
        assert_eq!(view.capabilities["deepseek"].levels, ["max", "low"]);
        assert!(view.capabilities["deepseek"].source.contains("实际元数据"));
        assert!(
            view.capabilities["deepseek"]
                .note
                .as_ref()
                .unwrap()
                .contains("network")
        );
        credentials
            .0
            .borrow_mut()
            .insert("metadata-fake".to_owned(), "fake-B".to_owned());
        assert!(
            manager.view_with_credentials(&credentials).capabilities["deepseek"]
                .source
                .contains("文档回退")
        );
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.running_capabilities = Some(RunningCapabilities {
            profile: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        sender
            .send(Ok(CapabilityMetadata {
                levels: vec!["high".to_owned()],
                default_level: None,
            }))
            .unwrap();
        assert!(manager.collect_capabilities_with_credentials(&credentials));
        assert_eq!(manager.capability_records["deepseek"].metadata, original);
        assert!(manager.capability_errors["deepseek"].contains("过期"));
        let snapshot = ModelSnapshot::prepare_with_credentials(
            manager.resolve("deepseek").unwrap(),
            &credentials,
        )
        .unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.running_capabilities = Some(RunningCapabilities {
            profile: "deepseek".to_owned(),
            version: manager.snapshot.version(),
            scope: CapabilityScope::of(&snapshot),
            cancellation: TurnCancellation::new(),
            receiver,
        });
        document.models.profiles.get_mut("deepseek").unwrap().model = "changed-model".to_owned();
        manager.save_document(&document).unwrap();
        sender
            .send(Ok(CapabilityMetadata {
                levels: vec!["high".to_owned()],
                default_level: None,
            }))
            .unwrap();
        manager.collect_capabilities_with_credentials(&credentials);
        assert_eq!(manager.capability_records["deepseek"].metadata, original);
        assert!(manager.capability_errors["deepseek"].contains("过期"));
        assert!(manager.current_id.is_none());
    }
    #[test]
    fn probe_result_is_bound_to_frozen_credentials_and_late_versions() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let mut document = manager.accepted.clone().unwrap();
        document.models.services.get_mut("strata").unwrap().auth =
            Authentication::LocalCredential {
                reference: "probe-fake-key".to_owned(),
            };
        manager.save_document(&document).unwrap();
        let credentials = FakeCredentials::default();
        credentials
            .0
            .borrow_mut()
            .insert("probe-fake-key".to_owned(), "fake-a".to_owned());
        let config = manager
            .resolve("strata")
            .unwrap()
            .model_config_with_credentials(&credentials)
            .unwrap();
        let version = manager.snapshot.version();
        manager.probe_results.insert(
            ("strata".to_owned(), ProbeKind::Text as u8),
            ProbeRecord {
                version: version.clone(),
                config: config.clone(),
                status: "passed".to_owned(),
            },
        );
        assert_eq!(
            manager
                .view_with_credentials(&credentials)
                .rows
                .iter()
                .find(|row| row.id == "strata")
                .unwrap()
                .text_probe
                .as_deref(),
            Some("passed")
        );
        credentials
            .0
            .borrow_mut()
            .insert("probe-fake-key".to_owned(), "fake-b".to_owned());
        assert!(
            manager
                .view_with_credentials(&credentials)
                .rows
                .iter()
                .find(|row| row.id == "strata")
                .unwrap()
                .text_probe
                .as_ref()
                .unwrap()
                .contains("过期")
        );
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.running_probe = Some(RunningProbe {
            profile: "strata".to_owned(),
            kind: ProbeKind::Tools,
            version,
            config,
            cancellation: TurnCancellation::new(),
            receiver,
        });
        document.models.profiles.get_mut("strata").unwrap().model = "external-model".to_owned();
        manager.save_document(&document).unwrap();
        sender.send(Ok("late passed".to_owned())).unwrap();
        assert!(manager.collect_probe());
        assert!(
            manager
                .view_with_credentials(&credentials)
                .rows
                .iter()
                .find(|row| row.id == "strata")
                .unwrap()
                .tool_probe
                .as_ref()
                .unwrap()
                .contains("过期")
        );
    }

    #[test]
    fn cancelling_discards_a_queued_success_and_manager_exit_cancels_the_job() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        manager.set_current(Some("strata".to_owned()));
        let config = manager.resolve("strata").unwrap().model_config().unwrap();
        let cancellation = TurnCancellation::new();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        manager.running_probe = Some(RunningProbe {
            profile: "strata".to_owned(),
            kind: ProbeKind::Text,
            version: manager.snapshot.version(),
            config: config.clone(),
            cancellation: cancellation.clone(),
            receiver,
        });
        sender.send(Ok("late passed".to_owned())).unwrap();
        manager.execute(Command::CancelActivity).unwrap();
        assert!(cancellation.is_cancelled());
        assert!(manager.collect_probe());
        assert!(
            manager
                .view()
                .rows
                .iter()
                .find(|row| row.id == "strata")
                .unwrap()
                .text_probe
                .as_ref()
                .unwrap()
                .contains("迟到结果已丢弃")
        );
        assert_eq!(manager.current_id.as_deref(), Some("strata"));
        let exit_token = TurnCancellation::new();
        let (_sender, receiver) = tokio::sync::oneshot::channel();
        manager.running_probe = Some(RunningProbe {
            profile: "strata".to_owned(),
            kind: ProbeKind::Text,
            version: manager.snapshot.version(),
            config,
            cancellation: exit_token.clone(),
            receiver,
        });
        drop(manager);
        assert!(exit_token.is_cancelled());
    }

    #[tokio::test]
    async fn start_probe_refuses_an_external_change_after_the_shown_version() {
        let fixture = Fixture::new(Some(include_str!("../config.example.json")));
        let mut manager = fixture.management();
        let shown = manager.view().version;
        fs::write(
            &fixture.path,
            include_str!("../config.example.json").replace("127.0.0.1:8081", "127.0.0.1:1"),
        )
        .unwrap();
        assert!(
            manager
                .execute_at(
                    Command::StartProbe {
                        profile: "strata".to_owned(),
                        kind: ProbeKind::Text
                    },
                    &shown
                )
                .is_err()
        );
        assert!(manager.running_probe.is_none());
    }
}
