//! Application-owned startup configuration; never loaded from the target repository.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;
use std::time::Duration;

#[derive(Clone)]
pub(crate) struct AppConfig {
    parallel_tools: usize,
    execution_capacity: usize,
    max_subagents: usize,
    models: ModelSettings,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ConfigFile {
    pub tools: ToolSettings,
    pub subagents: SubagentSettings,
    pub models: ModelSettings,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct SubagentSettings {
    /// Zero disables creation; the parent does not consume a child slot.
    pub max_agents: usize,
}

impl Default for SubagentSettings {
    fn default() -> Self {
        Self { max_agents: 4 }
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ModelSettings {
    pub default_profile: Option<String>,
    pub services: BTreeMap<String, ServiceSettings>,
    pub profiles: BTreeMap<String, ProfileSettings>,
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServiceSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default, skip_serializing_if = "ServiceBackend::is_custom")]
    pub backend: ServiceBackend,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub auth: Authentication,
    #[serde(default = "empty_body")]
    pub extra_body: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<codebase_agent::ReasoningDeclaration>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ServiceBackend {
    #[default]
    Custom,
    OpenaiSdk,
    ChatgptSiwc,
    DeepseekSdk,
    MimoApiSdk,
    MimoTokenPlanSdk,
}
impl ServiceBackend {
    pub fn is_custom(&self) -> bool {
        *self == Self::Custom
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenaiSdk => "OpenAI API SDK",
            Self::ChatgptSiwc => "ChatGPT账号(SIWC)",
            Self::Custom => "custom",
            Self::DeepseekSdk => "DeepSeek SDK",
            Self::MimoApiSdk => "MiMo API SDK",
            Self::MimoTokenPlanSdk => "MiMo Token Plan SDK",
        }
    }
    pub fn provider(self) -> Option<codebase_agent::SdkProvider> {
        match self {
            Self::OpenaiSdk => Some(codebase_agent::SdkProvider::OpenAI),
            Self::Custom | Self::ChatgptSiwc => None,
            Self::DeepseekSdk => Some(codebase_agent::SdkProvider::DeepSeek),
            Self::MimoApiSdk => Some(codebase_agent::SdkProvider::MimoApi),
            Self::MimoTokenPlanSdk => Some(codebase_agent::SdkProvider::MimoTokenPlan),
        }
    }
}
impl ServiceSettings {
    pub fn resolve_auth(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<codebase_agent::ModelAuth, String> {
        match &self.auth {
            Authentication::SiwcAccount { .. } => {
                Err("ChatGPT账号凭据必须由账号连接按请求取得".to_owned())
            }
            Authentication::None => Ok(codebase_agent::ModelAuth::None),
            Authentication::BearerEnv { variable } => std::env::var(variable)
                .ok()
                .filter(|key| !key.trim().is_empty())
                .map(codebase_agent::ModelAuth::Bearer)
                .ok_or_else(|| format!("缺少环境变量凭据：{variable}")),
            Authentication::LocalCredential { reference } => credentials
                .read(reference)?
                .filter(|key| !key.trim().is_empty())
                .map(codebase_agent::ModelAuth::Bearer)
                .ok_or_else(|| "缺少本机凭据；编辑接入补充密钥".to_owned()),
        }
    }
    pub fn effective_url(&self) -> &str {
        if self.backend == ServiceBackend::ChatgptSiwc {
            return "https://api.openai.com/v1/";
        }
        if self.base_url.is_empty() {
            self.backend
                .provider()
                .map_or("", codebase_agent::SdkProvider::endpoint)
        } else {
            &self.base_url
        }
    }
}

fn empty_body() -> Value {
    json!({})
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Authentication {
    #[default]
    None,
    SiwcAccount {
        registration: String,
    },
    BearerEnv {
        variable: String,
    },
    LocalCredential {
        reference: String,
    },
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProfileSettings {
    #[serde(default = "visible_profile")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub service: String,
    pub model: String,
    #[serde(default = "chat_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub reasoning: codebase_agent::ReasoningPolicy,
    pub context_window_tokens: u64,
    pub max_output_tokens: u64,
    pub output_reserve_tokens: u64,
    pub compact_threshold_tokens: u64,
    #[serde(default = "connect_timeout")]
    pub connect_timeout_seconds: u64,
    #[serde(default = "read_timeout")]
    pub read_timeout_seconds: u64,
    #[serde(default = "wait_notice")]
    pub wait_notice_seconds: u64,
    #[serde(default = "read_timeout")]
    pub request_deadline_seconds: u64,
}
fn chat_protocol() -> String {
    "chat_completions".to_owned()
}
fn visible_profile() -> bool {
    true
}
fn connect_timeout() -> u64 {
    15
}
fn read_timeout() -> u64 {
    300
}
fn wait_notice() -> u64 {
    30
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ModelPresentation {
    pub name: String,
    pub reasoning: codebase_agent::ReasoningPolicy,
}

#[derive(Clone)]
pub(crate) struct ResolvedModel {
    pub profile_name: String,
    pub display_name: String,
    pub service_id: String,
    pub model: String,
    protocol: codebase_agent::ModelProtocol,
    pub reasoning: codebase_agent::ReasoningPolicy,
    service: ServiceSettings,
    pub context_window_tokens: u64,
    pub max_output_tokens: u64,
    pub output_reserve_tokens: u64,
    pub compact_threshold_tokens: u64,
    connect_timeout_seconds: u64,
    read_timeout_seconds: u64,
    wait_notice_seconds: u64,
    request_deadline_seconds: u64,
    accounts_root: Option<std::path::PathBuf>,
}

impl ResolvedModel {
    pub(crate) fn with_accounts_root(mut self, root: std::path::PathBuf) -> Self {
        self.accounts_root = Some(root);
        self
    }
    pub fn presentation(&self) -> ModelPresentation {
        ModelPresentation {
            name: self.display_name.clone(),
            reasoning: self.reasoning.clone(),
        }
    }
    pub fn backend(&self) -> ServiceBackend {
        self.service.backend
    }
    pub fn endpoint(&self) -> &str {
        self.service.effective_url()
    }
    pub(crate) fn access_settings(&self) -> (&ServiceSettings, codebase_agent::ModelProtocol) {
        (&self.service, self.protocol)
    }
    pub fn reasoning_options(&self) -> codebase_agent::ReasoningOptions {
        if self.protocol == codebase_agent::ModelProtocol::Responses {
            return codebase_agent::ReasoningOptions {
                dialect: None,
                policy: self.reasoning.clone(),
            };
        }
        codebase_agent::ReasoningOptions {
            dialect: self
                .service
                .backend
                .provider()
                .and_then(codebase_agent::SdkProvider::reasoning_dialect)
                .or_else(|| {
                    self.service
                        .reasoning
                        .as_ref()
                        .map(|declaration| declaration.dialect)
                }),
            policy: self.reasoning.clone(),
        }
    }

    pub fn same_runtime_settings(&self, other: &Self) -> bool {
        self.profile_name == other.profile_name
            && self.service_id == other.service_id
            && self.model == other.model
            && self.protocol == other.protocol
            && self.reasoning == other.reasoning
            && self.service.reasoning == other.service.reasoning
            && self.service.backend == other.service.backend
            && self.service.effective_url() == other.service.effective_url()
            && self.service.auth == other.service.auth
            && self.accounts_root == other.accounts_root
            && self.service.extra_body == other.service.extra_body
            && self.context_window_tokens == other.context_window_tokens
            && self.max_output_tokens == other.max_output_tokens
            && self.output_reserve_tokens == other.output_reserve_tokens
            && self.compact_threshold_tokens == other.compact_threshold_tokens
            && self.connect_timeout_seconds == other.connect_timeout_seconds
            && self.read_timeout_seconds == other.read_timeout_seconds
            && self.wait_notice_seconds == other.wait_notice_seconds
            && self.request_deadline_seconds == other.request_deadline_seconds
    }

    pub fn identity_with_display_name(&self, display_name: Option<&str>) -> String {
        let mut model = self.clone();
        if let Some(display_name) = display_name {
            model.display_name = display_name.to_owned();
        }
        model.identity()
    }

    pub(crate) fn identity(&self) -> String {
        let protocol = match self.protocol {
            codebase_agent::ModelProtocol::ChatCompletions => "chat_completions",
            codebase_agent::ModelProtocol::Responses => "responses",
        };
        format!(
            "{} · {} · {protocol} [{}]",
            self.display_name,
            self.model,
            self.service.backend.label()
        )
    }
    #[cfg(test)]
    pub(crate) fn validate_auth(&self) -> Result<(), String> {
        self.resolve_auth(&crate::credentials::SystemCredentials)
            .map(|_| ())
    }
    fn resolve_auth(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<codebase_agent::ModelAuth, String> {
        match &self.service.auth {
            Authentication::SiwcAccount { .. } => Err("ChatGPT账号使用动态授权连接".to_owned()),
            Authentication::None => Ok(codebase_agent::ModelAuth::None),
            Authentication::BearerEnv { variable } => {
                let key = std::env::var(variable)
                    .ok()
                    .filter(|key| !key.trim().is_empty())
                    .ok_or_else(|| {
                        format!(
                            "model profile {} requires environment variable {variable}",
                            self.profile_name
                        )
                    })?;
                Ok(codebase_agent::ModelAuth::Bearer(key))
            }
            Authentication::LocalCredential { reference } => {
                let key = credentials
                    .read(reference)?
                    .filter(|key| !key.trim().is_empty())
                    .ok_or_else(|| {
                        format!(
                            "model profile {} requires a local credential",
                            self.profile_name
                        )
                    })?;
                Ok(codebase_agent::ModelAuth::Bearer(key))
            }
        }
    }
    pub(crate) fn model_config(&self) -> Result<codebase_agent::ProductionModelConfig, String> {
        self.model_config_with_credentials(&crate::credentials::SystemCredentials)
    }
    pub(crate) fn model_config_with_credentials(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<codebase_agent::ProductionModelConfig, String> {
        if self.backend() == ServiceBackend::ChatgptSiwc {
            let Authentication::SiwcAccount { registration } = &self.service.auth else {
                return Err("ChatGPT接入缺少账号注册".to_owned());
            };
            let root = self
                .accounts_root
                .clone()
                .ok_or("ChatGPT账号存储路径未绑定")?;
            let connection = std::sync::Arc::new(
                codebase_agent::siwc_auth::SiwcConnection::new(root, registration.clone())
                    .map_err(|e| e.to_string())?,
            );
            let effort = match &self.reasoning {
                codebase_agent::ReasoningPolicy::Off => Some("none".to_owned()),
                codebase_agent::ReasoningPolicy::ServiceDefault => None,
                codebase_agent::ReasoningPolicy::Enabled { effort } => effort.clone(),
            };
            return codebase_agent::SiwcModelConfig::new(
                self.model.clone(),
                connection,
                effort,
                Duration::from_secs(self.connect_timeout_seconds),
                Duration::from_secs(self.read_timeout_seconds),
            )
            .map(codebase_agent::ProductionModelConfig::Siwc)
            .map_err(str::to_owned);
        }
        let auth = self.resolve_auth(credentials)?;
        codebase_agent::ConfiguredModelConfig::new(
            self.model.clone(),
            self.service.effective_url().to_owned(),
            auth,
            Duration::from_secs(self.connect_timeout_seconds),
            Duration::from_secs(self.read_timeout_seconds),
            self.max_output_tokens,
            self.service.extra_body.clone(),
        )
        .map(|config| config.with_protocol(self.protocol))
        .map_err(|error| format!("invalid model configuration: {error:?}"))
        .and_then(|config| {
            config
                .with_reasoning(self.reasoning_options())
                .map_err(str::to_owned)
        })
        .and_then(|config| match self.service.backend.provider() {
            None => Ok(codebase_agent::ProductionModelConfig::Custom(config)),
            Some(provider) => codebase_agent::SdkModelConfig::new(provider, config)
                .map(codebase_agent::ProductionModelConfig::Sdk)
                .map_err(str::to_owned),
        })
        .map_err(|error| format!("invalid model configuration: {error:?}"))
    }
    pub(crate) fn timing(&self) -> codebase_agent::ModelRequestTiming {
        codebase_agent::ModelRequestTiming::new(
            Duration::from_secs(self.wait_notice_seconds),
            Duration::from_secs(self.request_deadline_seconds),
        )
        .expect("validated model timing")
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ToolSettings {
    pub parallel_limit: usize,
    pub execution_capacity: Option<usize>,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            parallel_limit: 2,
            execution_capacity: None,
        }
    }
}

impl AppConfig {
    pub(crate) fn from_document(document: &ConfigFile) -> Result<Self, String> {
        Self::parse(
            &serde_json::to_string(document).map_err(|_| "cannot serialize application config")?,
        )
    }
    #[cfg(test)]
    pub(crate) fn load(path: impl AsRef<Path>) -> Result<Self, String> {
        let path = path.as_ref();
        let contents = match std::fs::read_to_string(path) {
            Ok(contents) => contents,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => "{}".to_owned(),
            Err(error) => {
                return Err(format!(
                    "cannot read application config {}: {error}",
                    path.display()
                ));
            }
        };
        Self::parse(&contents)
            .map_err(|error| format!("invalid application config {}: {error}", path.display()))
    }

    pub(crate) fn parse(contents: &str) -> Result<Self, String> {
        let file: ConfigFile = serde_json::from_str(contents).map_err(|error| error.to_string())?;
        let parallel_tools = file.tools.parallel_limit;
        let execution_capacity = file
            .tools
            .execution_capacity
            .unwrap_or(parallel_tools.max(2));
        if parallel_tools == 0 || execution_capacity == 0 {
            return Err(
                "tools.parallel_limit and tools.execution_capacity must be positive integers"
                    .to_owned(),
            );
        }
        if execution_capacity < parallel_tools {
            return Err(
                "tools.execution_capacity must be at least tools.parallel_limit".to_owned(),
            );
        }
        for (name, service) in &file.models.services {
            if service.backend == ServiceBackend::ChatgptSiwc {
                if !matches!(&service.auth, Authentication::SiwcAccount { registration } if crate::credentials::valid_reference(registration))
                    || !service.base_url.is_empty()
                    || service.extra_body != json!({})
                    || service.reasoning.is_some()
                {
                    return Err(format!(
                        "service {name}: SIWC requires its own account registration, fixed endpoint and no API options"
                    ));
                }
            } else if matches!(service.auth, Authentication::SiwcAccount { .. }) {
                return Err(format!(
                    "service {name}: account registration is only valid for SIWC"
                ));
            }
            if service
                .display_name
                .as_ref()
                .is_some_and(|name| name.trim().is_empty())
            {
                return Err(format!("service {name}: display_name cannot be empty"));
            }
            if let Authentication::LocalCredential { reference } = &service.auth
                && !crate::credentials::valid_reference(reference)
            {
                return Err(format!(
                    "service {name}: invalid local credential reference"
                ));
            }
            let url = reqwest::Url::parse(service.effective_url())
                .map_err(|_| format!("service {name}: base_url must be an absolute HTTP URL"))?;
            if name.trim().is_empty()
                || !matches!(url.scheme(), "http" | "https")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(format!(
                    "service {name}: invalid base_url (HTTP URL without credentials/query/fragment required)"
                ));
            }
            if let Authentication::BearerEnv { variable } = &service.auth
                && (variable.is_empty()
                    || !variable.bytes().enumerate().all(|(index, byte)| {
                        byte == b'_'
                            || byte.is_ascii_alphabetic()
                            || (index > 0 && byte.is_ascii_digit())
                    }))
            {
                return Err(format!("service {name}: invalid auth environment variable"));
            }
            if service.backend.provider().is_some() {
                if matches!(service.auth, Authentication::None) {
                    return Err(format!("service {name}: SDK requires a key source"));
                }
                if service.extra_body != json!({})
                    && service.extra_body != json!({"thinking":{"type":"disabled"}})
                {
                    return Err(format!(
                        "service {name}: SDK disables thinking; custom service options are unsupported"
                    ));
                }
                if service.backend == ServiceBackend::OpenaiSdk && service.extra_body != json!({}) {
                    return Err(format!(
                        "service {name}: OpenAI SDK does not accept custom service options"
                    ));
                }
            }
            if let Some(declaration) = &service.reasoning {
                if !service.backend.is_custom() {
                    return Err(format!(
                        "service {name}: SDK reasoning declaration comes from its provider"
                    ));
                }
                declaration
                    .validate()
                    .map_err(|error| format!("service {name}: {error}"))?;
            }
            let body = service
                .extra_body
                .as_object()
                .ok_or_else(|| format!("service {name}: extra_body must be an object"))?;
            for (key, value) in body {
                let valid = match key.as_str() {
                    "reasoning_effort" => value.as_str() == Some("none"),
                    "thinking" => *value == json!({"type":"disabled"}),
                    _ => false,
                };
                if !valid {
                    return Err(format!(
                        "service {name}: unsupported extra_body option {key}; only disabled thinking/reasoning are supported"
                    ));
                }
            }
        }
        for (name, profile) in &file.models.profiles {
            if profile
                .display_name
                .as_ref()
                .is_some_and(|name| name.trim().is_empty())
            {
                return Err(format!("profile {name}: display_name cannot be empty"));
            }
            if name.trim().is_empty()
                || profile.model.trim().is_empty()
                || !file.models.services.contains_key(&profile.service)
            {
                return Err(format!(
                    "profile {name}: nonempty name/model and an existing service are required"
                ));
            }
            if !matches!(profile.protocol.as_str(), "chat_completions" | "responses") {
                return Err(format!(
                    "profile {name}: unsupported protocol {}; use chat_completions or responses",
                    profile.protocol
                ));
            }
            if let Some(provider) = file.models.services[&profile.service].backend.provider()
                && (profile.protocol == "responses")
                    != (provider.protocol() == codebase_agent::ModelProtocol::Responses)
            {
                return Err(format!(
                    "profile {name}: SDK protocol does not match its provider"
                ));
            }
            let service = &file.models.services[&profile.service];
            let dialect = service
                .backend
                .provider()
                .and_then(codebase_agent::SdkProvider::reasoning_dialect)
                .or_else(|| {
                    service
                        .reasoning
                        .as_ref()
                        .map(|declaration| declaration.dialect)
                });
            let options = codebase_agent::ReasoningOptions {
                dialect,
                policy: profile.reasoning.clone(),
            };
            if service.backend == ServiceBackend::ChatgptSiwc {
                if profile.protocol != "responses"
                    || profile.reasoning.effort().is_some_and(|e| {
                        e.is_empty()
                            || e.len() > 32
                            || !e.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    })
                {
                    return Err(format!(
                        "profile {name}: invalid SIWC Responses/effort setting"
                    ));
                }
            } else {
                options
                    .validate()
                    .map_err(|error| format!("profile {name}: {error}"))?;
            }
            if service.backend != ServiceBackend::ChatgptSiwc
                && profile.protocol == "responses"
                && profile.reasoning.may_reason()
            {
                return Err(format!(
                    "profile {name}: Responses reasoning/replay is unsupported"
                ));
            }
            if let Some(effort) = profile.reasoning.effort()
                && service.backend.is_custom()
                && !service.reasoning.as_ref().is_some_and(|declaration| {
                    declaration
                        .supported_levels
                        .iter()
                        .any(|level| level == effort)
                })
            {
                return Err(format!(
                    "profile {name}: custom effort requires an explicit supported_levels declaration"
                ));
            }
            if profile.max_output_tokens == 0
                || profile.max_output_tokens > u32::MAX as u64
                || profile.output_reserve_tokens < profile.max_output_tokens
                || codebase_agent::TokenContextPolicy::new(
                    profile.context_window_tokens,
                    profile.output_reserve_tokens,
                    profile.compact_threshold_tokens,
                )
                .is_err()
            {
                return Err(format!(
                    "profile {name}: invalid token capacity (output reserve must cover max output; compact threshold must fit input capacity)"
                ));
            }
            if profile.connect_timeout_seconds == 0
                || profile.read_timeout_seconds == 0
                || profile.connect_timeout_seconds > profile.request_deadline_seconds
                || codebase_agent::ModelRequestTiming::new(
                    Duration::from_secs(profile.wait_notice_seconds),
                    Duration::from_secs(profile.request_deadline_seconds),
                )
                .is_err()
            {
                return Err(format!("profile {name}: invalid request timing"));
            }
        }
        if file
            .models
            .default_profile
            .as_ref()
            .is_some_and(|name| !file.models.profiles.contains_key(name))
        {
            return Err("models.default_profile must reference an existing profile".to_owned());
        }
        Ok(Self {
            parallel_tools,
            execution_capacity,
            max_subagents: file.subagents.max_agents,
            models: file.models,
        })
    }

    /// Revalidate an effective policy against the current service without changing disk config.
    pub(crate) fn resolve_model_with_reasoning(
        &self,
        profile: &str,
        reasoning: &codebase_agent::ReasoningPolicy,
    ) -> Result<ResolvedModel, String> {
        let mut models = self.models.clone();
        models
            .profiles
            .get_mut(profile)
            .ok_or_else(|| format!("unknown model profile: {profile}"))?
            .reasoning = reasoning.clone();
        Self::from_document(&ConfigFile {
            models,
            ..ConfigFile::default()
        })?
        .resolve_model(Some(profile))
    }

    pub(crate) fn resolve_model(&self, selection: Option<&str>) -> Result<ResolvedModel, String> {
        let selection = selection.or(self.models.default_profile.as_deref());
        if let Some(name) = selection {
            let profile = self
                .models
                .profiles
                .get(name)
                .ok_or_else(|| format!("unknown model profile: {name}"))?;
            return Ok(ResolvedModel {
                profile_name: name.to_owned(),
                display_name: profile
                    .display_name
                    .clone()
                    .unwrap_or_else(|| name.to_owned()),
                service_id: profile.service.clone(),
                model: profile.model.clone(),
                protocol: match profile.protocol.as_str() {
                    "chat_completions" => codebase_agent::ModelProtocol::ChatCompletions,
                    "responses" => codebase_agent::ModelProtocol::Responses,
                    _ => unreachable!("profile protocol validated while loading"),
                },
                service: self.models.services[&profile.service].clone(),
                reasoning: profile.reasoning.clone(),
                context_window_tokens: profile.context_window_tokens,
                max_output_tokens: profile.max_output_tokens,
                output_reserve_tokens: profile.output_reserve_tokens,
                compact_threshold_tokens: profile.compact_threshold_tokens,
                connect_timeout_seconds: profile.connect_timeout_seconds,
                read_timeout_seconds: profile.read_timeout_seconds,
                wait_notice_seconds: profile.wait_notice_seconds,
                request_deadline_seconds: profile.request_deadline_seconds,
                accounts_root: None,
            });
        }
        Err("no default model configured; select --profile or add/set a default in model management".to_owned())
    }

    pub(crate) fn parallel_tools(&self) -> usize {
        self.parallel_tools
    }
    pub(crate) fn execution_capacity(&self) -> usize {
        self.execution_capacity
    }
    /// Startup value; reloading the editable document does not mutate this snapshot.
    #[allow(dead_code)] // Consumed when the subagent runtime is connected.
    pub(crate) fn max_subagents(&self) -> usize {
        self.max_subagents
    }
    pub(crate) fn execution_runtime(&self) -> codebase_agent::ToolExecutionRuntime {
        codebase_agent::ToolExecutionRuntime::new(self.execution_capacity())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subagent_limits_default_and_round_trip_without_changing_tool_limits() {
        for (input, expected) in [
            ("{}", 4),
            (r#"{"subagents":{}}"#, 4),
            (r#"{"subagents":{"max_agents":0}}"#, 0),
            (r#"{"subagents":{"max_agents":7}}"#, 7),
        ] {
            let document: ConfigFile = serde_json::from_str(input).unwrap();
            let saved = serde_json::to_value(&document).unwrap();
            assert_eq!(saved["subagents"]["max_agents"], json!(expected));
            let config = AppConfig::from_document(&document).unwrap();
            assert_eq!(config.max_subagents(), expected);
            assert_eq!(
                (config.parallel_tools(), config.execution_capacity()),
                (2, 2)
            );
        }
    }

    #[test]
    fn invalid_subagent_limits_fail_instead_of_silently_using_defaults() {
        for input in [
            r#"{"subagents":{"max_agents":-1}}"#,
            r#"{"subagents":{"max_agents":1.5}}"#,
            r#"{"subagents":{"max_agents":"4"}}"#,
            r#"{"subagents":{"max_agents":null}}"#,
            r#"{"subagents":{"max_agents":99999999999999999999999999}}"#,
            r#"{"subagents":{"max_agent":4}}"#,
        ] {
            assert!(AppConfig::parse(input).is_err(), "accepted {input}");
        }
    }

    #[test]
    fn config_store_edits_preserve_subagent_limits_and_startup_snapshot() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("subagent-config-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.json");
        let mut input: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        input["subagents"] = json!({"max_agents": 7});
        std::fs::write(&path, input.to_string()).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let base = store.load().unwrap();
        let startup = AppConfig::from_document(base.document.as_ref().unwrap()).unwrap();
        let mut edited = base.document.as_ref().unwrap().clone();
        edited.models.default_profile = Some("strata".to_owned());
        store.save(&base, &edited).unwrap();
        let reloaded = store.load().unwrap();
        assert_eq!(reloaded.document.as_ref().unwrap().subagents.max_agents, 7);
        let mut edited = reloaded.document.as_ref().unwrap().clone();
        edited.subagents.max_agents = 0;
        let updated = store.save(&reloaded, &edited).unwrap();
        assert_eq!(
            AppConfig::from_document(updated.document.as_ref().unwrap())
                .unwrap()
                .max_subagents(),
            0
        );
        assert_eq!(startup.max_subagents(), 7);
        let restored = store.restore(&updated).unwrap();
        assert_eq!(restored.document.unwrap().subagents.max_agents, 7);
        std::fs::remove_dir_all(directory).unwrap();
    }
    #[test]
    fn siwc_configuration_is_account_bound_and_supports_thinking_without_changing_api() {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"] = json!({"backend":"chatgpt_siwc","auth":{"type":"siwc_account","registration":"fixture-registration"}});
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        document["models"]["profiles"]["deepseek"]["reasoning"] =
            json!({"mode":"enabled","effort":"high"});
        let parsed = AppConfig::parse(&document.to_string()).unwrap();
        let model = parsed.resolve_model(Some("deepseek")).unwrap();
        assert_eq!(model.endpoint(), "https://api.openai.com/v1/");
        assert!(model.reasoning.may_reason());
        assert!(model.model_config().is_err()); // The application must bind its config-owned account root.
        document["models"]["services"]["deepseek"]["base_url"] = json!("https://example.org/");
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["services"]["deepseek"]["base_url"] = json!("");
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("chat_completions");
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        document["models"]["services"]["deepseek"]["backend"] = json!("openai_sdk");
        assert!(AppConfig::parse(&document.to_string()).is_err());
    }

    #[test]
    fn openai_sdk_uses_responses_and_keeps_explicit_auth_and_reasoning_boundary() {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"]["backend"] = json!("openai_sdk");
        document["models"]["services"]["deepseek"]["base_url"] = json!("");
        document["models"]["services"]["deepseek"]["extra_body"] = json!({});
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        document["models"]["profiles"]["deepseek"]["model"] = json!("gpt-5.4");
        let model = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        assert_eq!(model.endpoint(), "https://api.openai.com/v1/");
        assert!(model.identity().contains("responses"));
        assert_eq!(model.reasoning_options().dialect, None);
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("chat_completions");
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        document["models"]["profiles"]["deepseek"]["reasoning"] = json!({"mode":"service_default"});
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["profiles"]["deepseek"]["reasoning"] = json!({"mode":"off"});
        document["models"]["services"]["deepseek"]["auth"] = json!({"type":"none"});
        assert!(AppConfig::parse(&document.to_string()).is_err());
    }

    #[test]
    fn sdk_and_custom_are_explicit_and_old_custom_documents_keep_their_backend() {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        assert!(
            AppConfig::parse(&document.to_string())
                .unwrap()
                .resolve_model(Some("strata"))
                .unwrap()
                .identity()
                .contains("custom")
        );
        document["models"]["services"]["deepseek"]["backend"] = json!("deepseek_sdk");
        assert!(
            AppConfig::parse(&document.to_string())
                .unwrap()
                .resolve_model(Some("deepseek"))
                .unwrap()
                .identity()
                .contains("DeepSeek SDK")
        );
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        assert!(
            AppConfig::parse(&document.to_string())
                .err()
                .unwrap()
                .contains("SDK")
        );
    }

    #[test]
    fn mimo_api_and_token_plan_have_distinct_defaults_and_frozen_probe_scopes() {
        struct Fake;
        impl crate::credentials::CredentialStore for Fake {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(Some("fake-scoped-key".to_owned()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"]["base_url"] = json!("");
        document["models"]["services"]["deepseek"]["auth"] =
            json!({"type":"local_credential","reference":"fake-key-ref"});
        document["models"]["services"]["deepseek"]["backend"] = json!("mimo_api_sdk");
        let api = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        assert_eq!(
            api.endpoint(),
            codebase_agent::SdkProvider::MimoApi.endpoint()
        );
        document["models"]["services"]["deepseek"]["backend"] = json!("mimo_token_plan_sdk");
        let plan = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        assert!(plan.identity().contains("MiMo Token Plan SDK"));
        assert_eq!(
            plan.endpoint(),
            codebase_agent::SdkProvider::MimoTokenPlan.endpoint()
        );
        assert!(!api.same_runtime_settings(&plan));
        assert_ne!(
            api.model_config_with_credentials(&Fake).unwrap(),
            plan.model_config_with_credentials(&Fake).unwrap()
        );
        document["models"]["services"]["deepseek"]["base_url"] =
            json!("https://token-plan-proxy.example/v1");
        assert!(AppConfig::parse(&document.to_string()).is_ok());
        document["models"]["services"]["deepseek"]["backend"] = json!("mimo_sdk");
        assert!(AppConfig::parse(&document.to_string()).is_err());
    }

    #[test]
    fn profile_selection_is_explicit_and_capacity_is_validated() {
        let config = AppConfig::parse(r#"{"models":{"default_profile":"local","services":{"strata":{"base_url":"http://127.0.0.1:8081/v1","auth":{"type":"none"},"extra_body":{"reasoning_effort":"none"}}},"profiles":{"local":{"service":"strata","model":"qwen","protocol":"chat_completions","context_window_tokens":262144,"max_output_tokens":8192,"output_reserve_tokens":8192,"compact_threshold_tokens":200000}}}}"#).unwrap();
        let profile = config.resolve_model(None).unwrap();
        assert_eq!(profile.model, "qwen");
        assert_eq!(profile.context_window_tokens, 262144);
        assert!(config.resolve_model(Some("missing")).is_err());

        let bad = r#"{"models":{"services":{"s":{"base_url":"http://localhost/v1"}},"profiles":{"p":{"service":"s","model":"q","context_window_tokens":100,"max_output_tokens":80,"output_reserve_tokens":20,"compact_threshold_tokens":70}}}}"#;
        assert!(AppConfig::parse(bad).is_err());
    }

    #[test]
    fn empty_selection_and_invalid_profiles_fail_early() {
        assert!(AppConfig::parse("{}").unwrap().resolve_model(None).is_err());
        let example = include_str!("../config.example.json");
        for (from, to) in [
            ("\"chat_completions\"", "\"unknown_protocol\""),
            (
                "\"request_deadline_seconds\": 600",
                "\"request_deadline_seconds\": 0",
            ),
            (
                "\"context_window_tokens\": 262144",
                "\"context_window_tokens\": 8000",
            ),
            (
                "\"max_output_tokens\": 8192",
                "\"max_output_tokens\": 16384",
            ),
            ("\"reasoning_effort\": \"none\"", "\"messages\": []"),
            (
                "http://127.0.0.1:8081/v1",
                "http://user:secret@localhost/v1",
            ),
            (
                "\"default_profile\": \"deepseek\"",
                "\"default_profile\": \"missing\"",
            ),
        ] {
            assert!(
                AppConfig::parse(&example.replace(from, to)).is_err(),
                "accepted {to}"
            );
        }
        let local = AppConfig::parse(example)
            .unwrap()
            .resolve_model(Some("strata"))
            .unwrap();
        assert!(local.validate_auth().is_ok());
        assert_eq!(
            local.identity(),
            "strata · qwen3.8-flash-next-iq2_xs · chat_completions [custom]"
        );
    }

    #[test]
    fn protocol_selection_reaches_identity_and_both_model_instances() {
        let example = include_str!("../config.example.json");
        let config =
            AppConfig::parse(&example.replace("\"chat_completions\"", "\"responses\"")).unwrap();
        let selected = config.resolve_model(Some("strata")).unwrap();
        assert_eq!(
            selected.identity(),
            "strata · qwen3.8-flash-next-iq2_xs · responses [custom]"
        );
        let main = selected.model_config().unwrap();
        let compact = selected.model_config().unwrap();
        assert_eq!(main.protocol(), codebase_agent::ModelProtocol::Responses);
        assert_eq!(compact.protocol(), codebase_agent::ModelProtocol::Responses);
        assert_eq!(main, compact);
    }

    #[test]
    fn defaults_and_explicit_tool_limits_are_validated() {
        let defaults = AppConfig::parse("{}").unwrap();
        assert_eq!(
            (defaults.parallel_tools(), defaults.execution_capacity()),
            (2, 2)
        );
        let serial = AppConfig::parse(r#"{"tools":{"parallel_limit":1}}"#).unwrap();
        assert_eq!(
            (serial.parallel_tools(), serial.execution_capacity()),
            (1, 2)
        );
        let parallel =
            AppConfig::parse(r#"{"tools":{"parallel_limit":3,"execution_capacity":4}}"#).unwrap();
        assert_eq!(
            (parallel.parallel_tools(), parallel.execution_capacity()),
            (3, 4)
        );
        for invalid in [
            "not json",
            r#"{"tools":{"parallel_limit":0}}"#,
            r#"{"tools":{"parallel_limit":-1}}"#,
            r#"{"tools":{"parallel_limit":1.5}}"#,
            r#"{"tools":{"parallel_limit":"2"}}"#,
            r#"{"tools":{"parallel_limit":999999999999999999999999999}}"#,
            r#"{"tools":{"parallel_limit":3,"execution_capacity":2}}"#,
            r#"{"tools":{"execution_capacity":0}}"#,
            r#"{"tools":{"paralel_limit":2}}"#,
            r#"{"tool":{}}"#,
        ] {
            assert!(AppConfig::parse(invalid).is_err(), "accepted {invalid}");
        }
    }

    #[test]
    fn example_configuration_is_loadable() {
        let config = AppConfig::parse(include_str!("../config.example.json")).unwrap();
        assert_eq!(config.parallel_tools(), 2);
        assert_eq!(config.execution_capacity(), 2);
    }

    #[test]
    fn loading_distinguishes_missing_invalid_and_unreadable_files() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let directory =
            std::env::temp_dir().join(format!("app-config-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.json");
        assert_eq!(AppConfig::load(&path).unwrap().parallel_tools(), 2);
        std::fs::write(&path, r#"{"tools":{"parallel_limit":3}}"#).unwrap();
        let config = AppConfig::load(&path).unwrap();
        assert_eq!(
            (config.parallel_tools(), config.execution_capacity()),
            (3, 3)
        );
        std::fs::write(&path, "broken").unwrap();
        assert!(
            AppConfig::load(&path)
                .err()
                .unwrap()
                .contains("invalid application config")
        );
        assert!(
            AppConfig::load(&directory)
                .err()
                .unwrap()
                .contains("cannot read application config")
        );
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }
}
