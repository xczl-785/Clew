//! Application-owned startup configuration; never loaded from the target repository.

use clew::i18n::{LocaleSnapshot, Text, messages};
use serde::{Deserialize, Serialize};
fn english(error: Text) -> String {
    LocaleSnapshot::new("en")
        .expect("fallback locale")
        .text(&error)
}
use serde_json::{Value, json};
use std::collections::BTreeMap;
#[cfg(test)]
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Clone)]
pub(crate) struct AppConfig {
    parallel_tools: Option<usize>,
    execution_capacity: Option<usize>,
    max_subagents: usize,
    models: ModelSettings,
    skills: SkillSettings,
    mcp: clew::mcp::McpConfig,
    permissions: clew::permissions::PermissionSettings,
    project_instructions: clew::project_instructions::InstructionDiscovery,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ConfigFile {
    pub tools: ToolSettings,
    pub subagents: SubagentSettings,
    pub models: ModelSettings,
    pub skills: SkillSettings,
    #[serde(skip_serializing_if = "clew::plugins::PluginSettings::is_empty")]
    pub plugins: clew::plugins::PluginSettings,
    #[serde(skip_serializing_if = "empty_mcp")]
    pub mcp: clew::mcp::McpConfig,
    pub permissions: clew::permissions::PermissionSettings,
    pub project_instructions: clew::project_instructions::InstructionDiscovery,
}

fn empty_mcp(config: &clew::mcp::McpConfig) -> bool {
    config.servers.is_empty()
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct SkillSettings {
    pub extra_roots: Vec<PathBuf>,
    pub disabled: Vec<PathBuf>,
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

impl ModelSettings {
    /// Existing service-wide discovery cannot claim one Custom protocol when
    /// profiles disagree. Prefer the safe legacy path for mixed services.
    pub(crate) fn native_catalog_protocol(&self, service: &str) -> Option<clew::ModelProtocol> {
        let target = self.services.get(service)?;
        if !target.backend.is_custom() {
            return None;
        }
        let mut profiles = self
            .profiles
            .values()
            .filter(|profile| profile.service == service);
        (profiles.next()?.effective_protocol(target)
            == Some(clew::ModelProtocol::AnthropicMessages)
            && profiles.all(|profile| {
                profile.effective_protocol(target) == Some(clew::ModelProtocol::AnthropicMessages)
            }))
        .then_some(clew::ModelProtocol::AnthropicMessages)
    }

    /// Presentation only: an endpoint hint is not access permission, and
    /// neither a name nor its disambiguator is accepted as a service ID.
    /// A Custom Messages opt-in belongs to its endpoint, not the service name.
    /// Replacing a shared URL must not silently carry the old decision to a new relay.
    pub(crate) fn reset_anthropic_tool_images_for_new_endpoint(
        &mut self,
        id: &str,
        proposed: &ServiceSettings,
    ) {
        let Some(previous) = self.services.get(id) else {
            return;
        };
        if !previous.backend.is_custom() || previous.effective_url() == proposed.effective_url() {
            return;
        }
        for profile in self
            .profiles
            .values_mut()
            .filter(|profile| profile.service == id)
        {
            if profile.effective_protocol(previous) == Some(clew::ModelProtocol::AnthropicMessages)
            {
                profile.tool_image_input = false;
            }
        }
    }

    pub(crate) fn service_labels(&self) -> BTreeMap<&str, String> {
        let mut groups: BTreeMap<String, Vec<(&str, Option<String>)>> = BTreeMap::new();
        for (id, service) in &self.services {
            let host = endpoint_label(service.effective_url());
            let label = service
                .display_name
                .clone()
                .unwrap_or_else(|| match service.backend {
                    ServiceBackend::Custom => legacy_label(id, "service")
                        .map(str::to_owned)
                        .or_else(|| host.clone())
                        .unwrap_or_else(|| "Custom".to_owned()),
                    ServiceBackend::ChatgptSiwc => "ChatGPT".to_owned(),
                    backend => backend.label().trim_end_matches(" SDK").to_owned(),
                });
            groups.entry(label).or_default().push((id.as_str(), host));
        }
        let mut labels = BTreeMap::new();
        for (name, group) in groups {
            let mut counts = BTreeMap::new();
            for (_, host) in &group {
                *counts.entry(host.as_deref()).or_insert(0) += 1;
            }
            for (id, host) in &group {
                let mut label = name.clone();
                if group.len() > 1
                    && let Some(host) = host
                    && host != &name
                {
                    label.push_str(" · ");
                    label.push_str(host);
                }
                if counts[&host.as_deref()] > 1 {
                    let hash = ring::digest::digest(&ring::digest::SHA256, id.as_bytes());
                    let mark = &hash.as_ref()[..4];
                    label.push_str(&format!(
                        " · {:02x}{:02x}{:02x}{:02x}",
                        mark[0], mark[1], mark[2], mark[3]
                    ));
                }
                labels.insert(*id, label);
            }
        }
        labels
    }
}

/// Older hand-written configurations can use a short name as the map key.
fn legacy_label<'a>(id: &'a str, prefix: &str) -> Option<&'a str> {
    let generated = id
        .strip_prefix(prefix)
        .and_then(|tail| tail.strip_prefix('-'))
        .is_some_and(|parts| {
            let mut numeric = parts.split('-');
            numeric.clone().count() == 3
                && numeric.all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        });
    (!generated && id.chars().count() <= 32).then_some(id)
}

impl ProfileSettings {
    pub(crate) fn effective_protocol(
        &self,
        service: &ServiceSettings,
    ) -> Option<clew::ModelProtocol> {
        use clew::ModelProtocol::*;
        Some(match self.protocol.as_str() {
            "chat_completions" => ChatCompletions,
            "responses" => Responses,
            "gemini_generate_content" => GeminiGenerateContent,
            "anthropic_messages" => AnthropicMessages,
            "auto" => match service.backend.provider() {
                Some(provider) => provider.automatic_protocol(&self.model, service.effective_url()),
                None if service.backend.is_google() => GeminiGenerateContent,
                None if service.backend == ServiceBackend::ChatgptSiwc => Responses,
                None => ChatCompletions,
            },
            _ => return None,
        })
    }

    pub(crate) fn effective_protocol_label(&self, service: &ServiceSettings) -> &str {
        self.effective_protocol(service)
            .map(clew::ModelProtocol::as_str)
            .unwrap_or(&self.protocol)
    }

    pub(crate) fn label<'a>(&'a self, id: &'a str) -> &'a str {
        self.display_name
            .as_deref()
            .or_else(|| legacy_label(id, "model"))
            .unwrap_or(&self.model)
    }
}

fn endpoint_label(endpoint: &str) -> Option<String> {
    let url = url::Url::parse(endpoint).ok()?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || endpoint.chars().any(char::is_control)
    {
        return None;
    }
    let host = url.host_str()?;
    Some(
        url.port()
            .map_or_else(|| host.to_owned(), |port| format!("{host}:{port}")),
    )
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ServiceSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(default = "visible_profile")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "ServiceBackend::is_custom")]
    pub backend: ServiceBackend,
    #[serde(default)]
    pub base_url: String,
    #[serde(default)]
    pub auth: Authentication,
    #[serde(default = "empty_body")]
    pub extra_body: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<clew::ReasoningDeclaration>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vertex: Option<VertexSettings>,
    /// Custom endpoint explicitly supports Responses developer additional_tools.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub additional_tools: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VertexSettings {
    pub project: String,
    pub location: String,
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
    OpencodeGo,
    KimiSdk,
    GlmSdk,
    MinimaxSdk,
    GeminiDeveloper,
    GoogleVertex,
    AnthropicSdk,
}
impl ServiceBackend {
    pub fn is_google(self) -> bool {
        matches!(self, Self::GeminiDeveloper | Self::GoogleVertex)
    }
    pub fn is_custom(&self) -> bool {
        *self == Self::Custom
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::OpenaiSdk => "OpenAI API SDK",
            Self::ChatgptSiwc => "ChatGPT (SIWC)",
            Self::Custom => "custom",
            Self::DeepseekSdk => "DeepSeek SDK",
            Self::MimoApiSdk => "MiMo API SDK",
            Self::MimoTokenPlanSdk => "MiMo Token Plan SDK",
            Self::OpencodeGo => "OpenCode Go",
            Self::KimiSdk => "Kimi SDK",
            Self::GlmSdk => "GLM SDK",
            Self::MinimaxSdk => "MiniMax SDK",
            Self::GeminiDeveloper => "Gemini Developer API",
            Self::GoogleVertex => "Google Vertex AI",
            Self::AnthropicSdk => "Anthropic API SDK",
        }
    }
    pub fn provider(self) -> Option<clew::SdkProvider> {
        match self {
            Self::OpenaiSdk => Some(clew::SdkProvider::OpenAI),
            Self::Custom | Self::ChatgptSiwc | Self::GeminiDeveloper | Self::GoogleVertex => None,
            Self::DeepseekSdk => Some(clew::SdkProvider::DeepSeek),
            Self::MimoApiSdk => Some(clew::SdkProvider::MimoApi),
            Self::MimoTokenPlanSdk => Some(clew::SdkProvider::MimoTokenPlan),
            Self::OpencodeGo => Some(clew::SdkProvider::OpenCodeGo),
            Self::KimiSdk => Some(clew::SdkProvider::Kimi),
            Self::GlmSdk => Some(clew::SdkProvider::Glm),
            Self::MinimaxSdk => Some(clew::SdkProvider::MiniMax),
            Self::AnthropicSdk => Some(clew::SdkProvider::Anthropic),
        }
    }
}
impl ServiceSettings {
    // A key can be rotated (or changed to an explicit environment source)
    // within its service. ADC is a different sign-in method with its own ID.
    pub fn changes_vertex_auth_method(&self, proposed: &Self) -> bool {
        self.backend == ServiceBackend::GoogleVertex
            && proposed.backend == ServiceBackend::GoogleVertex
            && (matches!(self.auth, Authentication::GoogleAdc)
                != matches!(proposed.auth, Authentication::GoogleAdc))
    }

    pub fn resolve_auth_text(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<clew::ModelAuth, Text> {
        match &self.auth {
            Authentication::GoogleAdc => {
                Err("Google ADC is resolved only for a model request".into())
            }
            Authentication::SiwcAccount { .. } => {
                Err(messages::config_account_request_auth().into())
            }
            Authentication::None
                if self.backend.provider().is_some()
                    || self.backend == ServiceBackend::GeminiDeveloper =>
            {
                Err(messages::config_sdk_key(self.backend.label()).into())
            }
            Authentication::None => Ok(clew::ModelAuth::None),
            Authentication::BearerEnv { variable } => std::env::var(variable)
                .ok()
                .filter(|key| !key.trim().is_empty())
                .map(clew::ModelAuth::Bearer)
                .ok_or_else(|| Text::from(messages::config_env_credential(variable))),
            Authentication::LocalCredential { reference } => credentials
                .read(reference)
                .map_err(Text::from)?
                .filter(|key| !key.trim().is_empty())
                .map(clew::ModelAuth::Bearer)
                .ok_or_else(|| messages::config_local_credential().into()),
        }
    }
    pub fn effective_url(&self) -> &str {
        if self.backend == ServiceBackend::AnthropicSdk {
            return clew::SdkProvider::Anthropic.endpoint();
        }
        if self.backend == ServiceBackend::GeminiDeveloper {
            return "https://generativelanguage.googleapis.com/v1beta/";
        }
        if self.backend == ServiceBackend::GoogleVertex {
            return "https://aiplatform.googleapis.com/v1/";
        }
        if self.backend == ServiceBackend::ChatgptSiwc {
            return "https://api.openai.com/v1/";
        }
        if self.base_url.is_empty() {
            self.backend
                .provider()
                .map_or("", clew::SdkProvider::endpoint)
        } else {
            &self.base_url
        }
    }
}

pub(crate) fn valid_google_resource(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 256
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
        && value != "."
        && value != ".."
}

fn empty_body() -> Value {
    json!({})
}

#[derive(Clone, Default, PartialEq, Deserialize, Serialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Authentication {
    #[default]
    None,
    GoogleAdc,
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

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum BudgetMode {
    #[default]
    Manual,
    Auto,
}
impl BudgetMode {
    pub fn is_manual(&self) -> bool {
        *self == Self::Manual
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ImageInputPolicy {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

#[derive(Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProfileSettings {
    #[serde(default)]
    pub image_input: ImageInputPolicy,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tool_image_input: bool,
    #[serde(default = "visible_profile")]
    pub visible: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    pub service: String,
    pub model: String,
    #[serde(default = "automatic_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub reasoning: clew::ReasoningPolicy,
    /// User-declared standard efforts for this custom Responses model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub responses_reasoning_levels: Vec<String>,
    #[serde(default, skip_serializing_if = "BudgetMode::is_manual")]
    pub context_mode: BudgetMode,
    #[serde(default, skip_serializing_if = "BudgetMode::is_manual")]
    pub compact_threshold_mode: BudgetMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub automatic_context_scope: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "crate::model_budget::CapacityOrigin::is_unknown"
    )]
    pub automatic_context_origin: crate::model_budget::CapacityOrigin,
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
pub(crate) const RESPONSES_REASONING_LEVELS: &[&str] =
    &["none", "minimal", "low", "medium", "high", "xhigh", "max"];

fn automatic_protocol() -> String {
    "auto".to_owned()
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
    pub reasoning: clew::ReasoningPolicy,
}

#[derive(Clone)]
pub(crate) struct ResolvedModel {
    pub profile_name: String,
    pub display_name: String,
    pub service_id: String,
    pub model: String,
    protocol: clew::ModelProtocol,
    catalog_protocol: Option<clew::ModelProtocol>,
    pub reasoning: clew::ReasoningPolicy,
    pub(crate) configured_reasoning: clew::ReasoningPolicy,
    responses_reasoning_levels: Vec<String>,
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
    config_source: Option<std::path::PathBuf>,
    image_prepared: Option<bool>,
    image_policy: ImageInputPolicy,
    tool_image_input: bool,
    image_input: Option<clew::ImageInputFormats>,
}

impl ResolvedModel {
    pub(crate) fn with_config_source(mut self, source: &std::path::Path) -> Self {
        self.accounts_root = Some(crate::siwc_management::accounts_root(source));
        self.config_source = Some(source.to_owned());
        self
    }
    pub(crate) fn catalog_protocol(&self) -> Option<clew::ModelProtocol> {
        self.catalog_protocol
            .filter(|protocol| *protocol == self.protocol)
    }
    fn scoped_catalog_model(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
        resolved_auth: Option<&clew::ModelAuth>,
    ) -> Option<crate::model_catalog::CatalogModel> {
        // Native Google catalogs do not declare image or thinking capability.
        // Never use a legacy Custom catalog as Anthropic Messages evidence.
        if self.backend().is_google()
            || self.backend().is_custom()
                && self.protocol == clew::ModelProtocol::AnthropicMessages
                && self.catalog_protocol().is_none()
        {
            return None;
        }
        let source = self.config_source.as_deref()?;
        let store = crate::config_store::ConfigStore::new(source, None).ok()?;
        let memory = store.desktop_model_memory()?;
        if !memory.catalogs.contains_key(&self.service_id) {
            return None;
        }
        let mut scope = crate::model_catalog::CatalogScope::of_with_resolved_auth(
            &self.service,
            credentials,
            resolved_auth,
        )
        .ok()?;
        scope.protocol = self.catalog_protocol();
        memory
            .catalog_model_for_scope(source, self, &scope)
            .cloned()
    }

    pub(crate) fn with_prepared_image_input(
        mut self,
        input: Option<clew::ImageInputFormats>,
        user_images: bool,
    ) -> Self {
        self.image_input = input;
        self.image_prepared = Some(user_images);
        self
    }
    pub(crate) fn image_capability_prepared(&self) -> bool {
        self.image_prepared.is_some()
    }
    pub(crate) fn allows_user_images(&self) -> bool {
        self.allows_user_images_with_credentials(&crate::credentials::SystemCredentials)
    }

    pub(crate) fn allows_user_images_with_credentials(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> bool {
        if let Some(allowed) = self.image_prepared {
            return allowed;
        }
        if self.backend() == ServiceBackend::ChatgptSiwc {
            return self.image_policy != ImageInputPolicy::Disabled
                && clew::SiwcModelConfig::allows_user_images(&self.model);
        }
        let actual = (self.image_policy == ImageInputPolicy::Auto)
            .then(|| self.scoped_catalog_model(credentials, None))
            .flatten()
            .and_then(|model| model.metadata.image_input);
        let input = self.resolved_image_input(actual);
        if self.protocol == clew::ModelProtocol::AnthropicMessages {
            return input.is_some_and(|formats| formats.png && formats.jpeg);
        }
        clew::ImageCapabilities::resolve(
            self.backend().provider(),
            self.protocol,
            self.endpoint(),
            &self.model,
            input,
        )
        .user()
    }
    fn resolved_image_input(
        &self,
        actual: Option<clew::ImageInputFormats>,
    ) -> Option<clew::ImageInputFormats> {
        let snapshot = self
            .config_source
            .as_deref()
            .and_then(crate::models_dev::read_reference);
        crate::model_capabilities::effective_image_input(
            self.image_policy,
            &self.service,
            &self.model,
            actual,
            snapshot.as_ref(),
        )
    }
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
    pub(crate) fn access_settings(&self) -> (&ServiceSettings, clew::ModelProtocol) {
        (&self.service, self.protocol)
    }
    pub fn reasoning_options(&self) -> clew::ReasoningOptions {
        if self.protocol == clew::ModelProtocol::Responses {
            return clew::ReasoningOptions {
                dialect: None,
                policy: self.reasoning.clone(),
            };
        }
        clew::ReasoningOptions {
            dialect: self
                .service
                .backend
                .provider()
                .and_then(clew::SdkProvider::reasoning_dialect)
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
            && self.catalog_protocol == other.catalog_protocol
            && self.reasoning == other.reasoning
            && self.service.reasoning == other.service.reasoning
            && self.service.vertex == other.service.vertex
            && self.service.backend == other.service.backend
            && self.service.effective_url() == other.service.effective_url()
            && self.service.auth == other.service.auth
            && self.accounts_root == other.accounts_root
            && self.image_input == other.image_input
            && self.image_policy == other.image_policy
            && self.tool_image_input == other.tool_image_input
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

    #[cfg(test)]
    pub(crate) fn validate_auth(&self) -> Result<(), String> {
        self.resolve_auth(&crate::credentials::SystemCredentials)
            .map(|_| ())
    }
    #[cfg(test)]
    fn resolve_auth(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<clew::ModelAuth, String> {
        self.resolve_auth_text(credentials).map_err(english)
    }
    fn resolve_auth_text(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<clew::ModelAuth, Text> {
        match &self.service.auth {
            Authentication::SiwcAccount { .. } | Authentication::GoogleAdc => {
                Err(messages::config_dynamic_auth().into())
            }
            Authentication::None
                if self.backend().provider().is_some()
                    || self.backend() == ServiceBackend::GeminiDeveloper =>
            {
                Err(messages::config_sdk_key(&self.service_id).into())
            }
            Authentication::None => Ok(clew::ModelAuth::None),
            Authentication::BearerEnv { variable } => {
                let key = std::env::var(variable)
                    .ok()
                    .filter(|key| !key.trim().is_empty())
                    .ok_or_else(|| {
                        Text::from(messages::config_profile_env(&self.profile_name, variable))
                    })?;
                Ok(clew::ModelAuth::Bearer(key))
            }
            Authentication::LocalCredential { reference } => {
                let key = credentials
                    .read(reference)
                    .map_err(Text::from)?
                    .filter(|key| !key.trim().is_empty())
                    .ok_or_else(|| {
                        Text::from(messages::config_profile_local(&self.profile_name))
                    })?;
                Ok(clew::ModelAuth::Bearer(key))
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn model_config(&self) -> Result<clew::ProductionModelConfig, String> {
        self.model_config_with_credentials(&crate::credentials::SystemCredentials)
    }
    #[cfg(test)]
    pub(crate) fn model_config_with_credentials(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<clew::ProductionModelConfig, String> {
        self.model_config_with_credentials_text(credentials)
            .map_err(english)
    }
    pub(crate) fn model_config_with_credentials_text(
        &self,
        credentials: &impl crate::credentials::CredentialStore,
    ) -> Result<clew::ProductionModelConfig, Text> {
        let resolved_auth = if matches!(
            self.service.auth,
            Authentication::SiwcAccount { .. } | Authentication::GoogleAdc
        ) {
            None
        } else {
            Some(self.resolve_auth_text(credentials)?)
        };
        let unavailable = || Text::from(messages::config_reasoning_reselect(&self.profile_name));
        let mut google_thinking = None;
        let mut anthropic_thinking = clew::AnthropicThinking::ServiceDefault;
        let anthropic = self.protocol == clew::ModelProtocol::AnthropicMessages;
        let actual = (anthropic
            || self.image_policy == ImageInputPolicy::Auto
            || self.reasoning != clew::ReasoningPolicy::ServiceDefault)
            .then(|| self.scoped_catalog_model(credentials, resolved_auth.as_ref()))
            .flatten();
        if self.reasoning != clew::ReasoningPolicy::ServiceDefault {
            let snapshot = self
                .config_source
                .as_deref()
                .and_then(crate::models_dev::read_reference);
            let capability = crate::model_capabilities::effective_reasoning(
                &self.service,
                &self.model,
                Some(self.protocol),
                &self.responses_reasoning_levels,
                actual.as_ref(),
                snapshot.as_ref(),
            );
            if !crate::model_capabilities::admits_reasoning(&capability, &self.reasoning) {
                return Err(unavailable());
            }
            if anthropic {
                anthropic_thinking = capability
                    .native_anthropic_thinking(&self.reasoning, self.max_output_tokens)
                    .ok_or_else(unavailable)?;
            } else if self.backend().is_google() {
                google_thinking = capability
                    .native_google_thinking(&self.reasoning, self.max_output_tokens)
                    .map_err(|_| unavailable())?;
            }
        }
        if self.backend() == ServiceBackend::ChatgptSiwc {
            let Authentication::SiwcAccount { registration } = &self.service.auth else {
                return Err(messages::config_account_registration().into());
            };
            let root = self
                .accounts_root
                .clone()
                .ok_or_else(|| Text::from(messages::config_account_root()))?;
            let connection = std::sync::Arc::new(
                clew::siwc_auth::SiwcConnection::new(root, registration.clone())
                    .map_err(|e| Text::from(messages::config_model_invalid(e.to_string())))?,
            );
            let effort = match &self.reasoning {
                clew::ReasoningPolicy::Off => Some("none".to_owned()),
                clew::ReasoningPolicy::ServiceDefault => None,
                clew::ReasoningPolicy::Enabled { effort } => effort.clone(),
            };
            return clew::SiwcModelConfig::new(
                self.model.clone(),
                connection,
                effort,
                Duration::from_secs(self.connect_timeout_seconds),
                Duration::from_secs(self.read_timeout_seconds),
            )
            .map(|config| {
                config.with_user_images_disabled(self.image_policy == ImageInputPolicy::Disabled)
            })
            .map(clew::ProductionModelConfig::Siwc)
            .map_err(|error| Text::from(messages::config_model_invalid(error)));
        }
        let catalog_images = actual.as_ref().and_then(|entry| entry.metadata.image_input);
        let image_input = self.resolved_image_input(catalog_images);
        if anthropic {
            let auth = resolved_auth.ok_or_else(messages::config_dynamic_auth)?;
            let max_output = self.max_output_tokens as u32;
            let connect = Duration::from_secs(self.connect_timeout_seconds);
            let read = Duration::from_secs(self.read_timeout_seconds);
            let configured = if self.backend() == ServiceBackend::AnthropicSdk {
                let clew::ModelAuth::Bearer(key) = auth else {
                    return Err(messages::config_sdk_key(&self.service_id).into());
                };
                clew::AnthropicModelConfig::new(&self.model, key, max_output, connect, read)
            } else {
                clew::AnthropicModelConfig::custom(
                    self.model.clone(),
                    auth,
                    max_output,
                    connect,
                    read,
                    self.endpoint(),
                )
            };
            // User attachment overrides never authorize the output role.
            // An explicit denial also wins over a Custom tool-image opt-in.
            let catalog_images = catalog_images.map(|formats| formats.png);
            let tool_png = if self.backend().is_custom() {
                self.tool_image_input && catalog_images != Some(false)
            } else {
                catalog_images == Some(true)
            };
            return configured
                .and_then(|cfg| {
                    cfg.with_image_capabilities(image_input, tool_png)
                        .with_prefix_cache(true)
                        .with_thinking(anthropic_thinking)
                })
                .map(clew::ProductionModelConfig::Anthropic)
                .map_err(|error| Text::from(messages::config_model_invalid(error)));
        }
        if self.backend() == ServiceBackend::GeminiDeveloper {
            let Some(clew::ModelAuth::Bearer(key)) = resolved_auth else {
                return Err(messages::config_sdk_key(&self.service_id).into());
            };
            return clew::GeminiProviderConfig::developer(
                &self.service_id,
                &self.model,
                key,
                Duration::from_secs(self.connect_timeout_seconds),
                Duration::from_secs(self.read_timeout_seconds),
                self.max_output_tokens,
            )
            .and_then(|cfg| {
                cfg.with_image_input(image_input)
                    .with_thinking(google_thinking)
            })
            .map(clew::ProductionModelConfig::Gemini)
            .map_err(|error| Text::from(messages::config_model_invalid(error)));
        }
        if self.backend() == ServiceBackend::GoogleVertex {
            if matches!(
                self.service.auth,
                Authentication::LocalCredential { .. } | Authentication::BearerEnv { .. }
            ) {
                let Some(clew::ModelAuth::Bearer(key)) = resolved_auth else {
                    return Err(messages::config_sdk_key(&self.service_id).into());
                };
                return clew::GeminiProviderConfig::vertex_api_key(
                    &self.service_id,
                    &self.model,
                    key,
                    Duration::from_secs(self.connect_timeout_seconds),
                    Duration::from_secs(self.read_timeout_seconds),
                    self.max_output_tokens,
                )
                .and_then(|cfg| {
                    cfg.with_image_input(image_input)
                        .with_thinking(google_thinking)
                })
                .map(clew::ProductionModelConfig::Gemini)
                .map_err(|error| Text::from(messages::config_model_invalid(error)));
            }
            let location = self.service.vertex.as_ref().ok_or_else(|| {
                Text::from(messages::config_model_invalid(
                    "missing Vertex project or location",
                ))
            })?;
            return clew::GeminiProviderConfig::vertex(
                &self.service_id,
                &self.model,
                &location.project,
                &location.location,
                Duration::from_secs(self.connect_timeout_seconds),
                Duration::from_secs(self.read_timeout_seconds),
                self.max_output_tokens,
            )
            .and_then(|cfg| {
                cfg.with_image_input(image_input)
                    .with_thinking(google_thinking)
            })
            .map(clew::ProductionModelConfig::Gemini)
            .map_err(|error| Text::from(messages::config_model_invalid(error)));
        }
        let auth = resolved_auth.ok_or_else(messages::config_dynamic_auth)?;
        clew::ConfiguredModelConfig::new(
            self.model.clone(),
            self.service.effective_url().to_owned(),
            auth,
            Duration::from_secs(self.connect_timeout_seconds),
            Duration::from_secs(self.read_timeout_seconds),
            self.max_output_tokens,
            self.service.extra_body.clone(),
        )
        .map(|config| {
            config
                .with_protocol(self.protocol)
                .with_image_input(image_input)
                .with_tool_image_input(self.service.backend.is_custom() && self.tool_image_input)
                .with_additional_tools(
                    self.service.backend.is_custom() && self.service.additional_tools,
                )
        })
        .map_err(|error| Text::from(messages::config_model_invalid(format!("{error:?}"))))
        .and_then(|config| {
            config
                .with_reasoning(self.reasoning_options())
                .map_err(|error| Text::from(messages::config_model_invalid(error)))
        })
        .and_then(|config| match self.service.backend.provider() {
            None => Ok(clew::ProductionModelConfig::Custom(config)),
            Some(provider) => clew::SdkModelConfig::new(provider, config)
                .map(clew::ProductionModelConfig::Sdk)
                .map_err(|error| Text::from(messages::config_model_invalid(error))),
        })
    }
    pub(crate) fn timing(&self) -> clew::ModelRequestTiming {
        clew::ModelRequestTiming::new(
            Duration::from_secs(self.wait_notice_seconds),
            Duration::from_secs(self.request_deadline_seconds),
        )
        .expect("validated model timing")
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ToolSettings {
    /// Persisted format guard; it never participates in scheduling.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub defaults_version: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parallel_limit: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub execution_capacity: Option<usize>,
}

impl AppConfig {
    #[cfg(test)]
    fn assert_project_instruction_configuration_contract() {
        assert!(Self::parse(r#"{"project_instructions":{"root_markers":[".project-root"],"fallback_filenames":["TEAM_GUIDE.md"]}}"#).is_ok());
        assert!(
            Self::parse(r#"{"project_instructions":{"root_markers":[],"fallback_filenames":[]}}"#)
                .is_ok()
        );
        let mut document: ConfigFile = serde_json::from_str(
            r#"{"project_instructions":{"root_markers":[],"fallback_filenames":["TEAM.md"]}}"#,
        )
        .unwrap();
        document.permissions.mode = clew::approvals::ApprovalMode::Auto;
        let saved = serde_json::to_value(&document).unwrap();
        assert_eq!(
            saved["project_instructions"]["root_markers"],
            serde_json::json!([])
        );
        assert_eq!(
            saved["project_instructions"]["fallback_filenames"],
            serde_json::json!(["TEAM.md"])
        );
        for name in ["", ".", "..", "../rules", "/rules", "nested/rules"] {
            for field in ["root_markers", "fallback_filenames"] {
                let config = serde_json::json!({"project_instructions":{field:[name]}});
                assert!(Self::parse(&config.to_string()).is_err(), "{config}");
            }
        }
        #[cfg(windows)]
        for name in [
            r"nested\rules",
            r"\\server\share",
            "C:rules",
            "rules:stream",
        ] {
            assert!(
                Self::parse(
                    &serde_json::json!({"project_instructions":{"fallback_filenames":[name]}})
                        .to_string()
                )
                .is_err()
            );
        }
    }
    #[cfg(test)]
    fn assert_skill_configuration_contract() {
        let path = std::env::temp_dir().join("skill-config-fixture");
        let document =
            serde_json::json!({"skills":{"extra_roots":[path],"disabled":[path.join("SKILL.md")]}});
        let config = Self::parse(&document.to_string()).unwrap();
        assert_eq!(config.skills().extra_roots, vec![path.clone()]);
        assert_eq!(config.skills().disabled, vec![path.join("SKILL.md")]);
        assert!(Self::parse(r#"{"skills":{"extra_roots":["relative"]}}"#).is_err());
        assert!(Self::parse(r#"{"skills":{"disabled":["relative/SKILL.md"]}}"#).is_err());
        assert!(Self::parse("{}").unwrap().skills().extra_roots.is_empty());
    }
    #[cfg(test)]
    pub(crate) fn from_document(document: &ConfigFile) -> Result<Self, String> {
        Self::from_document_text(document).map_err(english)
    }
    pub(crate) fn from_document_text(document: &ConfigFile) -> Result<Self, Text> {
        Self::parse_text(
            &serde_json::to_string(document)
                .map_err(|_| Text::from(messages::config_serialize()))?,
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
        Self::parse_text(contents).map_err(english)
    }
    pub(crate) fn parse_text(contents: &str) -> Result<Self, Text> {
        let file: ConfigFile = serde_json::from_str(contents)
            .map_err(|error| Text::from(messages::config_json_invalid(error.to_string())))?;
        // Semantic MCP errors disable that optional subsystem at session assembly,
        // where they can be shown without blocking the conversation. JSON shape
        // and permission configuration errors still fail parsing normally.
        file.permissions
            .validate()
            .map_err(|error| Text::from(error.to_string()))?;
        if file
            .skills
            .extra_roots
            .iter()
            .chain(&file.skills.disabled)
            .any(|path| !path.is_absolute())
        {
            return Err(messages::skills_absolute_paths().into());
        }
        let parallel_tools = file.tools.parallel_limit;
        let execution_capacity = file.tools.execution_capacity;
        if parallel_tools == Some(0) || execution_capacity == Some(0) {
            return Err(messages::config_tools_positive().into());
        }
        if let (Some(parallel_tools), Some(execution_capacity)) =
            (parallel_tools, execution_capacity)
            && execution_capacity < parallel_tools
        {
            return Err(messages::config_tools_capacity().into());
        }
        for (name, service) in &file.models.services {
            if service.backend.is_google() {
                if !service.base_url.is_empty()
                    || service.extra_body != json!({})
                    || service.reasoning.is_some()
                {
                    return Err("Google native services require the fixed official endpoint and native options".into());
                }
                match service.backend {
                    ServiceBackend::GeminiDeveloper
                        if service.vertex.is_none()
                            && !matches!(
                                service.auth,
                                Authentication::GoogleAdc | Authentication::SiwcAccount { .. }
                            ) => {}
                    ServiceBackend::GoogleVertex
                        if service.auth == Authentication::GoogleAdc
                            && service.vertex.as_ref().is_some_and(|v| {
                                clew::GeminiProviderConfig::validate_vertex_route(
                                    &v.project,
                                    &v.location,
                                )
                            }) => {}
                    ServiceBackend::GoogleVertex
                        if service.vertex.is_none()
                            && matches!(
                                service.auth,
                                Authentication::LocalCredential { .. }
                                    | Authentication::BearerEnv { .. }
                            ) => {}
                    _ => {
                        return Err(
                            "Google service authentication or project/location is invalid".into(),
                        );
                    }
                }
            } else if service.vertex.is_some() || service.auth == Authentication::GoogleAdc {
                return Err("Google ADC and project/location require Google Vertex".into());
            }
            if service.backend == ServiceBackend::ChatgptSiwc {
                if !matches!(&service.auth, Authentication::SiwcAccount { registration } if crate::credentials::valid_reference(registration))
                    || !service.base_url.is_empty()
                    || service.extra_body != json!({})
                    || service.reasoning.is_some()
                {
                    return Err(Text::from(messages::config_service_siwc(name)));
                }
            } else if matches!(service.auth, Authentication::SiwcAccount { .. }) {
                return Err(Text::from(messages::config_service_account(name)));
            }
            if service
                .display_name
                .as_ref()
                .is_some_and(|name| name.trim().is_empty())
            {
                return Err(Text::from(messages::config_service_display(name)));
            }
            if let Authentication::LocalCredential { reference } = &service.auth
                && !crate::credentials::valid_reference(reference)
            {
                return Err(Text::from(messages::config_service_reference(name)));
            }
            let url = reqwest::Url::parse(service.effective_url())
                .map_err(|_| Text::from(messages::config_service_url(name)))?;
            if name.trim().is_empty()
                || !matches!(url.scheme(), "http" | "https")
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
            {
                return Err(Text::from(messages::config_service_url_invalid(name)));
            }
            if let Authentication::BearerEnv { variable } = &service.auth
                && (variable.is_empty()
                    || !variable.bytes().enumerate().all(|(index, byte)| {
                        byte == b'_'
                            || byte.is_ascii_alphabetic()
                            || (index > 0 && byte.is_ascii_digit())
                    }))
            {
                return Err(Text::from(messages::config_service_env(name)));
            }
            if service.backend == ServiceBackend::AnthropicSdk
                && (!service.base_url.is_empty()
                    && !clew::SdkProvider::Anthropic.matches_official_endpoint(&service.base_url)
                    || service.extra_body != json!({})
                    || service.additional_tools)
            {
                return Err(Text::from(messages::config_sdk_options(name)));
            }
            if service.backend.provider().is_some() {
                if service.extra_body != json!({})
                    && service.extra_body != json!({"thinking":{"type":"disabled"}})
                {
                    return Err(Text::from(messages::config_sdk_thinking(name)));
                }
                if matches!(
                    service.backend,
                    ServiceBackend::OpenaiSdk
                        | ServiceBackend::OpencodeGo
                        | ServiceBackend::KimiSdk
                        | ServiceBackend::GlmSdk
                        | ServiceBackend::MinimaxSdk
                ) && service.extra_body != json!({})
                {
                    return Err(Text::from(messages::config_sdk_options(name)));
                }
            }
            if let Some(declaration) = &service.reasoning {
                if !service.backend.is_custom() {
                    return Err(Text::from(messages::config_sdk_reasoning(name)));
                }
                declaration
                    .validate()
                    .map_err(|error| Text::from(messages::config_service_error(error, name)))?;
            }
            let body = service
                .extra_body
                .as_object()
                .ok_or_else(|| Text::from(messages::config_extra_object(name)))?;
            for (key, value) in body {
                let valid = match key.as_str() {
                    "reasoning_effort" => value.as_str() == Some("none"),
                    "thinking" => *value == json!({"type":"disabled"}),
                    _ => false,
                };
                if !valid {
                    return Err(Text::from(messages::config_extra_unsupported(key, name)));
                }
            }
        }
        for (name, profile) in &file.models.profiles {
            if profile
                .display_name
                .as_ref()
                .is_some_and(|name| name.trim().is_empty())
            {
                return Err(Text::from(messages::config_profile_display(name)));
            }
            if name.trim().is_empty()
                || profile.model.trim().is_empty()
                || !file.models.services.contains_key(&profile.service)
            {
                return Err(Text::from(messages::config_profile_required(name)));
            }
            let service = &file.models.services[&profile.service];
            let backend = service.backend;
            let protocol = profile.effective_protocol(service).ok_or_else(|| {
                Text::from(messages::config_protocol_unsupported(
                    name,
                    &profile.protocol,
                ))
            })?;
            let protocol_label = protocol.as_str();
            if protocol == clew::ModelProtocol::AnthropicMessages
                && (!matches!(
                    backend,
                    ServiceBackend::AnthropicSdk | ServiceBackend::Custom
                ) || profile.model.chars().any(char::is_control)
                    || profile
                        .reasoning
                        .effort()
                        .is_some_and(|effort| !crate::models_dev::valid_effort_token(effort)))
            {
                return Err(Text::from(messages::config_protocol_mismatch(name)));
            }
            if backend.is_google() != (protocol == clew::ModelProtocol::GeminiGenerateContent)
                || backend.is_google()
                    && (!valid_google_resource(&profile.model)
                        || profile.reasoning.effort().is_some_and(|e| {
                            e.is_empty()
                                || e.len() > 32
                                || !e
                                    .bytes()
                                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                        }))
            {
                return Err(Text::from(messages::config_protocol_mismatch(name)));
            }
            if let Some(provider) = backend.provider()
                && !provider.supports_protocol(&profile.model, protocol)
            {
                return Err(Text::from(messages::config_protocol_mismatch(name)));
            }
            let dialect = service
                .backend
                .provider()
                .and_then(clew::SdkProvider::reasoning_dialect)
                .or_else(|| {
                    service
                        .reasoning
                        .as_ref()
                        .map(|declaration| declaration.dialect)
                });
            let options = clew::ReasoningOptions {
                dialect: if protocol_label == "responses" {
                    None
                } else {
                    dialect
                },
                policy: profile.reasoning.clone(),
            };
            if !profile.responses_reasoning_levels.is_empty() {
                let mut seen = std::collections::HashSet::new();
                if !service.backend.is_custom()
                    || protocol_label != "responses"
                    || profile.responses_reasoning_levels.iter().any(|level| {
                        !crate::models_dev::valid_effort_token(level) || !seen.insert(level)
                    })
                {
                    return Err(Text::from(messages::config_profile_error(
                        "responses_reasoning_levels requires distinct valid effort tokens on a custom Responses model",
                        name,
                    )));
                }
            }
            if service.backend == ServiceBackend::ChatgptSiwc {
                if protocol_label != "responses"
                    || profile.reasoning.effort().is_some_and(|e| {
                        e.is_empty()
                            || e.len() > 32
                            || !e
                                .bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    })
                {
                    return Err(Text::from(messages::config_profile_siwc(name)));
                }
            } else if matches!(
                protocol,
                clew::ModelProtocol::GeminiGenerateContent | clew::ModelProtocol::AnthropicMessages
            ) {
                // Native routes validate their own reasoning wire contract.
            } else if protocol_label == "responses" {
                options
                    .validate_responses()
                    .map_err(|error| Text::from(messages::config_profile_error(error, name)))?;
            } else {
                options
                    .validate()
                    .map_err(|error| Text::from(messages::config_profile_error(error, name)))?;
            }
            if let Some(provider) = service.backend.provider() {
                provider
                    .validate_reasoning(&profile.model, protocol, &profile.reasoning)
                    .map_err(|error| Text::from(messages::config_profile_error(error, name)))?;
            }
            if let Some(effort) = profile.reasoning.effort()
                && service.backend.is_custom()
                && protocol_label == "chat_completions"
                && !service.reasoning.as_ref().is_some_and(|declaration| {
                    declaration
                        .supported_levels
                        .iter()
                        .any(|level| level == effort)
                })
            {
                return Err(Text::from(messages::config_effort_declaration(name)));
            }
            if profile.max_output_tokens == 0
                || profile.max_output_tokens > u32::MAX as u64
                || profile.output_reserve_tokens < profile.max_output_tokens
                || clew::TokenContextPolicy::new(
                    profile.context_window_tokens,
                    profile.output_reserve_tokens,
                    profile.compact_threshold_tokens,
                )
                .is_err()
            {
                return Err(Text::from(messages::config_token_capacity(name)));
            }
            if profile.connect_timeout_seconds == 0
                || profile.read_timeout_seconds == 0
                || profile.connect_timeout_seconds > profile.request_deadline_seconds
                || clew::ModelRequestTiming::new(
                    Duration::from_secs(profile.wait_notice_seconds),
                    Duration::from_secs(profile.request_deadline_seconds),
                )
                .is_err()
            {
                return Err(Text::from(messages::config_timing(name)));
            }
        }
        if file
            .models
            .default_profile
            .as_ref()
            .is_some_and(|name| !file.models.profiles.contains_key(name))
        {
            return Err(messages::config_default_reference().into());
        }
        let mcp = crate::plugin_management::effective_mcp(&file, None);
        Ok(Self {
            parallel_tools,
            execution_capacity,
            max_subagents: file.subagents.max_agents,
            models: file.models,
            skills: file.skills,
            mcp,
            permissions: file.permissions,
            project_instructions: file.project_instructions,
        })
    }

    pub(crate) fn skills(&self) -> &SkillSettings {
        &self.skills
    }

    pub(crate) fn mcp(&self) -> &clew::mcp::McpConfig {
        &self.mcp
    }

    pub(crate) fn project_instructions(&self) -> &clew::project_instructions::InstructionDiscovery {
        &self.project_instructions
    }

    pub(crate) fn permissions(&self) -> &clew::permissions::PermissionSettings {
        &self.permissions
    }

    pub(crate) fn models(&self) -> &ModelSettings {
        &self.models
    }

    /// Revalidate an effective policy against the current service without changing disk config.
    #[cfg(test)]
    pub(crate) fn resolve_model_with_reasoning(
        &self,
        profile: &str,
        reasoning: &clew::ReasoningPolicy,
    ) -> Result<ResolvedModel, String> {
        self.resolve_model_with_reasoning_text(profile, reasoning)
            .map_err(english)
    }
    pub(crate) fn resolve_model_with_reasoning_text(
        &self,
        profile: &str,
        reasoning: &clew::ReasoningPolicy,
    ) -> Result<ResolvedModel, Text> {
        let mut models = self.models.clone();
        models
            .profiles
            .get_mut(profile)
            .ok_or_else(|| Text::from(messages::config_profile_unknown(profile)))?
            .reasoning = reasoning.clone();
        let mut resolved = Self::from_document_text(&ConfigFile {
            models,
            ..ConfigFile::default()
        })?
        .resolve_model_text(Some(profile))?;
        resolved.configured_reasoning = self.models.profiles[profile].reasoning.clone();
        Ok(resolved)
    }

    pub(crate) fn resolve_model(&self, selection: Option<&str>) -> Result<ResolvedModel, String> {
        self.resolve_model_text(selection).map_err(english)
    }
    pub(crate) fn resolve_model_text(
        &self,
        selection: Option<&str>,
    ) -> Result<ResolvedModel, Text> {
        let selection = selection.or(self.models.default_profile.as_deref());
        if let Some(name) = selection {
            let profile = self
                .models
                .profiles
                .get(name)
                .ok_or_else(|| Text::from(messages::config_profile_unknown(name)))?;
            return Ok(ResolvedModel {
                profile_name: name.to_owned(),
                display_name: profile.label(name).to_owned(),
                service_id: profile.service.clone(),
                model: profile.model.clone(),
                protocol: profile
                    .effective_protocol(&self.models.services[&profile.service])
                    .expect("profile protocol validated while loading"),
                catalog_protocol: self.models.native_catalog_protocol(&profile.service),
                service: self.models.services[&profile.service].clone(),
                reasoning: profile.reasoning.clone(),
                configured_reasoning: profile.reasoning.clone(),
                responses_reasoning_levels: profile.responses_reasoning_levels.clone(),
                context_window_tokens: profile.context_window_tokens,
                max_output_tokens: profile.max_output_tokens,
                output_reserve_tokens: profile.output_reserve_tokens,
                compact_threshold_tokens: profile.compact_threshold_tokens,
                connect_timeout_seconds: profile.connect_timeout_seconds,
                read_timeout_seconds: profile.read_timeout_seconds,
                wait_notice_seconds: profile.wait_notice_seconds,
                request_deadline_seconds: profile.request_deadline_seconds,
                accounts_root: None,
                config_source: None,
                image_input: None,
                image_policy: profile.image_input,
                tool_image_input: profile.tool_image_input,
                image_prepared: None,
            });
        }
        Err(messages::config_no_default().into())
    }

    pub(crate) fn parallel_tools(&self) -> Option<usize> {
        self.parallel_tools
    }
    pub(crate) fn execution_capacity(&self) -> Option<usize> {
        self.execution_capacity
    }
    /// Startup value; reloading the editable document does not mutate this snapshot.
    #[allow(dead_code)] // Consumed when the subagent runtime is connected.
    pub(crate) fn max_subagents(&self) -> usize {
        self.max_subagents
    }
    pub(crate) fn execution_runtime(&self) -> clew::ToolExecutionRuntime {
        clew::ToolExecutionRuntime::with_capacity(self.execution_capacity())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn mcp_configuration_defaults_to_off_and_round_trips_without_a_legacy_migration() {
        assert!(
            !super::AppConfig::parse("{}")
                .unwrap()
                .mcp()
                .has_enabled_servers()
        );
        let legacy: super::ConfigFile = serde_json::from_str("{}").unwrap();
        assert!(serde_json::to_value(legacy).unwrap().get("mcp").is_none());

        let sane = serde_json::json!({
            "mcp": {"servers": {"local": {
                "enabled": true, "transport": "streamable_http",
                "url": "http://127.0.0.1:8765/mcp", "enabled_tools": ["lookup"]
            }}}
        });
        let config = super::AppConfig::parse(&sane.to_string()).unwrap();
        assert!(config.mcp().has_enabled_servers());
        let mut document: super::ConfigFile = serde_json::from_value(sane.clone()).unwrap();
        document.permissions.mode = clew::approvals::ApprovalMode::Auto;
        assert_eq!(serde_json::to_value(document).unwrap()["mcp"], sane["mcp"]);

        use clew::mcp::oauth::{OAuthBinding, OAuthError};
        let mut unsafe_address = sane.clone();
        unsafe_address["mcp"]["servers"]["local"]["url"] = "http://example.invalid/mcp".into();
        let mut no_allowlist = sane.clone();
        no_allowlist["mcp"]["servers"]["local"]["enabled_tools"] = serde_json::json!([]);
        for mut invalid in [unsafe_address, no_allowlist] {
            invalid["mcp"]["servers"]["healthy"] = sane["mcp"]["servers"]["local"].clone();
            let parsed = super::AppConfig::parse(&invalid.to_string()).unwrap();
            let config = parsed.mcp();
            assert!(config.validate().is_ok());
            // Same per-row validation used by MCP settings inventory. The
            // invalid row remains present for repair without blocking its peer.
            assert!(matches!(
                OAuthBinding::for_server("local", &config.servers["local"]),
                Err(OAuthError::InvalidConfiguration)
            ));
            assert!(matches!(
                OAuthBinding::for_server("healthy", &config.servers["healthy"]),
                Ok(None)
            ));
        }
    }

    #[test]
    fn project_instruction_configuration_contract() {
        super::AppConfig::assert_project_instruction_configuration_contract();
    }
    #[test]
    fn permission_config_is_preserved_and_invalid_or_escalation_fields_are_rejected() {
        let json = r#"{"permissions":{"profile":"workspace_write","include_temp":false,"network":"deny","readonly":[],"readwrite":[],"denied":[]}}"#;
        let document: super::ConfigFile = serde_json::from_str(json).unwrap();
        let roundtrip = serde_json::to_string(&document).unwrap();
        let settings = super::AppConfig::parse(&roundtrip).unwrap();
        assert!(!settings.permissions().include_temp);
        assert!(super::AppConfig::parse(r#"{"permissions":{"readwrite":["relative"]}}"#).is_err());
        assert!(super::AppConfig::parse(r#"{"permissions":{"sandbox":false}}"#).is_err());
        assert!(super::AppConfig::parse(r#"{"permissions":{"profile":"full_access"}}"#).is_err());
    }
    #[test]
    fn skills_paths_are_absolute_and_defaults_remain_compatible() {
        super::AppConfig::assert_skill_configuration_contract();
    }
    #[test]
    fn typed_validation_errors_render_in_each_language_without_changing_config() {
        let error = super::AppConfig::parse_text(r#"{"tools":{"parallel_limit":0}}"#)
            .err()
            .unwrap();
        for (id, expected) in [
            ("en", "positive integers"),
            ("zh-Hans", "正整数"),
            ("zh-Hant", "正整數"),
        ] {
            let locale = clew::i18n::LocaleSnapshot::new(id).unwrap();
            let text = locale.text(&error);
            assert!(text.contains(expected));
            assert!(text.contains("tools.parallel_limit"));
        }
    }

    use super::*;

    #[test]
    fn disconnected_sdk_is_valid_configuration_but_cannot_prepare_requests() {
        struct NoCredentials;
        impl crate::credentials::CredentialStore for NoCredentials {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                panic!("disconnected SDK must not read credentials")
            }
            fn create(&self, _: &str) -> Result<String, String> {
                unreachable!()
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                unreachable!()
            }
        }
        let mut document: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let service = document.models.services.get_mut("deepseek").unwrap();
        service.backend = ServiceBackend::DeepseekSdk;
        service.auth = Authentication::None;
        let config =
            AppConfig::from_document(&document).expect("an unconnected SDK must remain editable");
        let model = config.resolve_model(Some("deepseek")).unwrap();
        assert!(model.model_config_with_credentials(&NoCredentials).is_err());
    }

    #[test]
    fn hidden_service_is_configuration_not_a_runtime_restriction() {
        let mut document: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let mut value = serde_json::to_value(&document).unwrap();
        value["models"]["services"]["strata"]["visible"] = json!(false);
        document = serde_json::from_value(value).expect("service visibility must be preserved");
        let config = AppConfig::from_document(&document).unwrap();
        assert!(config.resolve_model(Some("strata")).is_ok());
        assert_eq!(
            serde_json::to_value(document).unwrap()["models"]["services"]["strata"]["visible"],
            json!(false)
        );
    }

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
                (None, None)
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
    fn protocol_preference_keeps_legacy_and_locked_modes_but_resolves_automatic() {
        use clew::ModelProtocol::{ChatCompletions, Responses};
        let text = r#"{"models":{
            "services":{"sdk":{"backend":"deepseek_sdk","auth":{"type":"bearer_env","variable":"CLEW_FIXTURE_KEY"}}},
            "profiles":{"sdk":{"service":"sdk","model":"deepseek-v4-pro",
            "context_window_tokens":8192,"max_output_tokens":1024,
            "output_reserve_tokens":1024,"compact_threshold_tokens":6000}}
        }}"#;
        for (choice, endpoint, model, expected) in [
            (None, "", "deepseek-v4-pro", Responses),
            (Some("auto"), "", "deepseek-v4-pro", Responses),
            (Some("auto"), "", "unknown-model", ChatCompletions),
            (
                Some("auto"),
                "http://127.0.0.1:9/v1/",
                "deepseek-v4-pro",
                ChatCompletions,
            ),
            (
                Some("chat_completions"),
                "",
                "deepseek-v4-pro",
                ChatCompletions,
            ),
            (Some("responses"), "", "deepseek-v4-pro", Responses),
        ] {
            let mut encoded: Value = serde_json::from_str(text).unwrap();
            encoded["models"]["services"]["sdk"]["base_url"] = json!(endpoint);
            encoded["models"]["profiles"]["sdk"]["model"] = json!(model);
            if let Some(choice) = choice {
                encoded["models"]["profiles"]["sdk"]["protocol"] = json!(choice);
            }
            let document: ConfigFile = serde_json::from_value(encoded).unwrap();
            let resolved = AppConfig::from_document(&document)
                .unwrap()
                .resolve_model(Some("sdk"))
                .unwrap();
            assert_eq!(resolved.protocol, expected, "{choice:?} {endpoint} {model}");
            assert_eq!(
                document.models.profiles["sdk"].protocol,
                choice.unwrap_or("auto")
            );
        }
    }

    #[test]
    fn glm_minimax_sdk_configuration_uses_separate_chat_services() {
        for (backend, model, endpoint, label) in [
            (
                "glm_sdk",
                "glm-5.3",
                "https://open.bigmodel.cn/api/paas/v4/",
                "GLM SDK",
            ),
            (
                "minimax_sdk",
                "MiniMax-M3.1-Flash",
                "https://api.minimax.cn/v1/",
                "MiniMax SDK",
            ),
        ] {
            let mut document = json!({"models":{
                "services":{"sdk":{"backend":backend,"auth":{"type":"bearer_env","variable":"SDK_FIXTURE_KEY"}}},
                "profiles":{"sdk":{"service":"sdk","model":model,"protocol":"chat_completions","reasoning":{"mode":"service_default"},
                    "context_window_tokens":8192,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":6000}}
            }});
            let parsed = AppConfig::parse(&document.to_string()).unwrap();
            let model = parsed.resolve_model(Some("sdk")).unwrap();
            assert_eq!(model.service.backend.label(), label);
            assert_eq!(model.endpoint(), endpoint);
            assert_eq!(model.protocol, clew::ModelProtocol::ChatCompletions);
            assert!(model.reasoning_options().dialect.is_some());
            document["models"]["profiles"]["sdk"]["protocol"] = json!("responses");
            assert!(AppConfig::parse(&document.to_string()).is_err());
            document["models"]["profiles"]["sdk"]["protocol"] = json!("chat_completions");
            document["models"]["services"]["sdk"]["auth"] = json!({"type":"none"});
            let disconnected = AppConfig::parse(&document.to_string()).unwrap();
            assert!(
                disconnected
                    .resolve_model(Some("sdk"))
                    .unwrap()
                    .validate_auth()
                    .is_err()
            );
        }
    }

    #[test]
    fn kimi_sdk_configuration_preserves_explicit_responses_models() {
        let mut document = json!({"models":{
            "services":{"kimi":{"backend":"kimi_sdk","auth":{"type":"bearer_env","variable":"KIMI_API_KEY"}}},
            "profiles":{"kimi":{"service":"kimi","model":"kimi-k3.1-pro","protocol":"responses","reasoning":{"mode":"service_default"},
                "context_window_tokens":8192,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":6000}}
        }});
        for model in [
            "kimi-k3.1-pro",
            "kimi-k3.1-pro-highspeed",
            "kimi-k3",
            "unknown-kimi",
        ] {
            document["models"]["profiles"]["kimi"]["model"] = json!(model);
            let parsed = AppConfig::parse(&document.to_string()).unwrap();
            let model = parsed.resolve_model(Some("kimi")).unwrap();
            assert_eq!(model.service.backend.label(), "Kimi SDK");
            assert_eq!(model.endpoint(), "https://api.moonshot.ai/v1/");
            assert_eq!(model.protocol, clew::ModelProtocol::Responses);
            assert_eq!(model.reasoning_options().dialect, None);
        }
        document["models"]["profiles"]["kimi"]["model"] = json!("kimi-k3");
        for effort in ["low", "high", "max"] {
            document["models"]["profiles"]["kimi"]["reasoning"] =
                json!({"mode":"enabled","effort":effort});
            assert!(AppConfig::parse(&document.to_string()).is_ok());
        }
        for policy in [
            json!({"mode":"off"}),
            json!({"mode":"enabled","effort":"bad level"}),
        ] {
            document["models"]["profiles"]["kimi"]["reasoning"] = policy;
            assert!(AppConfig::parse(&document.to_string()).is_err());
        }
        document["models"]["profiles"]["kimi"]["reasoning"] = json!({"mode":"service_default"});
        document["models"]["profiles"]["kimi"]["protocol"] = json!("chat_completions");
        assert!(AppConfig::parse(&document.to_string()).is_err());
    }

    #[test]
    fn opencode_go_configuration_is_responses_only_and_has_explicit_auth() {
        let mut document = json!({"models":{
            "services":{"go":{"backend":"opencode_go","auth":{"type":"bearer_env","variable":"OPENCODE_GO_API_KEY"}}},
            "profiles":{"go-model":{"service":"go","model":"catalog-text-model","protocol":"responses","reasoning":{"mode":"service_default"},
                "context_window_tokens":8192,"max_output_tokens":1024,"output_reserve_tokens":1024,"compact_threshold_tokens":6000}}
        }});
        let parsed = AppConfig::parse(&document.to_string()).unwrap();
        let model = parsed.resolve_model(Some("go-model")).unwrap();
        assert_eq!(model.service.backend.label(), "OpenCode Go");
        assert_eq!(model.endpoint(), "https://opencode.ai/inference/go/");
        assert_eq!(model.reasoning_options().dialect, None);
        assert_eq!(model.protocol, clew::ModelProtocol::Responses);
        document["models"]["profiles"]["go-model"]["protocol"] = json!("chat_completions");
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["profiles"]["go-model"]["protocol"] = json!("responses");
        document["models"]["services"]["go"]["auth"] = json!({"type":"none"});
        let disconnected = AppConfig::parse(&document.to_string()).unwrap();
        assert!(
            disconnected
                .resolve_model(Some("go-model"))
                .unwrap()
                .validate_auth()
                .is_err()
        );
        document["models"]["services"]["go"]["auth"] =
            json!({"type":"siwc_account","registration":"fixture-account"});
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["services"]["go"]["auth"] =
            json!({"type":"bearer_env","variable":"OPENCODE_GO_API_KEY"});
        document["models"]["services"]["go"]["extra_body"] =
            json!({"thinking":{"type":"disabled"}});
        assert!(AppConfig::parse(&document.to_string()).is_err());
    }

    #[test]
    fn mimo_responses_profiles_preserve_declared_efforts_and_product_identity() {
        for backend in ["mimo_api_sdk", "mimo_token_plan_sdk"] {
            let mut document: Value =
                serde_json::from_str(include_str!("../config.example.json")).unwrap();
            document["models"]["services"]["deepseek"]["backend"] = json!(backend);
            document["models"]["services"]["deepseek"]["base_url"] = json!("");
            document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
            for model in [
                "mimo-v2.6-flash",
                "mimo-v2.6-pro",
                "mimo-v2.6-pro-ultraspeed",
            ] {
                document["models"]["profiles"]["deepseek"]["model"] = json!(model);
                for policy in [
                    json!({"mode":"off"}),
                    json!({"mode":"service_default"}),
                    json!({"mode":"enabled"}),
                ] {
                    document["models"]["profiles"]["deepseek"]["reasoning"] = policy;
                    let resolved = AppConfig::parse(&document.to_string())
                        .unwrap()
                        .resolve_model(Some("deepseek"))
                        .unwrap();
                    assert_eq!(resolved.reasoning_options().dialect, None);
                    assert!(
                        resolved.service.backend
                            == if backend == "mimo_api_sdk" {
                                ServiceBackend::MimoApiSdk
                            } else {
                                ServiceBackend::MimoTokenPlanSdk
                            }
                    );
                }
                for effort in ["low", "medium", "high", "max", "ultra-fast", "adaptive_v2"] {
                    document["models"]["profiles"]["deepseek"]["reasoning"] =
                        json!({"mode":"enabled","effort":effort});
                    assert!(AppConfig::parse(&document.to_string()).is_ok());
                }
            }
            document["models"]["profiles"]["deepseek"]["reasoning"] = json!({"mode":"off"});
            document["models"]["profiles"]["deepseek"]["model"] = json!("mimo-future-explicit");
            let model = AppConfig::parse(&document.to_string())
                .unwrap()
                .resolve_model(Some("deepseek"))
                .unwrap();
            assert_eq!(model.model, "mimo-future-explicit");
            assert_eq!(model.protocol, clew::ModelProtocol::Responses);
            document["models"]["profiles"]["deepseek"]["protocol"] = json!("anthropic_messages");
            assert!(AppConfig::parse(&document.to_string()).is_err());
            document["models"]["profiles"]["deepseek"]["protocol"] = json!("chat_completions");
            assert!(AppConfig::parse(&document.to_string()).is_ok());
        }
    }

    #[test]
    fn deepseek_responses_profiles_preserve_explicit_models_and_native_efforts() {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        document["models"]["services"]["deepseek"]["backend"] = json!("deepseek_sdk");
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        for model in ["deepseek-flash", "deepseek-v4-pro"] {
            document["models"]["profiles"]["deepseek"]["model"] = json!(model);
            for policy in [
                json!({"mode":"off"}),
                json!({"mode":"service_default"}),
                json!({"mode":"enabled","effort":"low"}),
                json!({"mode":"enabled","effort":"high"}),
                json!({"mode":"enabled","effort":"max"}),
            ] {
                document["models"]["profiles"]["deepseek"]["reasoning"] = policy;
                let parsed = AppConfig::parse(&document.to_string()).unwrap();
                let resolved = parsed.resolve_model(Some("deepseek")).unwrap();
                assert_eq!(resolved.reasoning_options().dialect, None);
            }
            for effort in ["medium", "xhigh", "minimal", "ultra-fast", "adaptive_v2"] {
                document["models"]["profiles"]["deepseek"]["reasoning"] =
                    json!({"mode":"enabled","effort":effort});
                assert!(AppConfig::parse(&document.to_string()).is_ok());
            }
        }
        document["models"]["profiles"]["deepseek"]["reasoning"] = json!({"mode":"off"});
        document["models"]["profiles"]["deepseek"]["model"] = json!("unknown-deepseek-model");
        let model = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        assert_eq!(model.model, "unknown-deepseek-model");
        assert_eq!(model.protocol, clew::ModelProtocol::Responses);
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("anthropic_messages");
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("chat_completions");
        assert!(AppConfig::parse(&document.to_string()).is_ok());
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
        assert!(model.protocol == clew::ModelProtocol::Responses);
        assert_eq!(model.reasoning_options().dialect, None);
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("chat_completions");
        assert!(AppConfig::parse(&document.to_string()).is_err());
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        document["models"]["profiles"]["deepseek"]["reasoning"] = json!({"mode":"service_default"});
        assert!(AppConfig::parse(&document.to_string()).is_ok());
        for effort in ["low", "medium", "high", "xhigh", "max"] {
            document["models"]["profiles"]["deepseek"]["reasoning"] =
                json!({"mode":"enabled","effort":effort});
            assert!(AppConfig::parse(&document.to_string()).is_ok());
        }
        document["models"]["profiles"]["deepseek"]["reasoning"] = json!({"mode":"off"});
        document["models"]["services"]["deepseek"]["auth"] = json!({"type":"none"});
        let disconnected = AppConfig::parse(&document.to_string()).unwrap();
        assert!(
            disconnected
                .resolve_model(Some("deepseek"))
                .unwrap()
                .validate_auth()
                .is_err()
        );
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
                .service
                .backend
                .label()
                .contains("custom")
        );
        document["models"]["services"]["deepseek"]["backend"] = json!("deepseek_sdk");
        assert!(
            AppConfig::parse(&document.to_string())
                .unwrap()
                .resolve_model(Some("deepseek"))
                .unwrap()
                .service
                .backend
                .label()
                .contains("DeepSeek SDK")
        );
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("responses");
        let resolved = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        assert_eq!(resolved.protocol, clew::ModelProtocol::Responses);
        assert!(resolved.service.backend == ServiceBackend::DeepseekSdk);
        document["models"]["profiles"]["deepseek"]["protocol"] = json!("anthropic_messages");
        assert!(AppConfig::parse(&document.to_string()).is_err());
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
        assert_eq!(api.endpoint(), clew::SdkProvider::MimoApi.endpoint());
        document["models"]["services"]["deepseek"]["backend"] = json!("mimo_token_plan_sdk");
        let plan = AppConfig::parse(&document.to_string())
            .unwrap()
            .resolve_model(Some("deepseek"))
            .unwrap();
        assert!(plan.service.backend.label().contains("MiMo Token Plan SDK"));
        assert_eq!(plan.endpoint(), clew::SdkProvider::MimoTokenPlan.endpoint());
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
        assert_eq!(local.model, "qwen3.8-flash-next-iq2_xs");
    }

    #[test]
    fn custom_responses_accepts_native_policy_and_model_specific_levels() {
        let mut document: Value =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        for policy in [
            json!({"mode":"service_default"}),
            json!({"mode":"enabled","effort":"medium"}),
            json!({"mode":"off"}),
        ] {
            document["models"]["profiles"]["strata-responses"]["reasoning"] = policy;
            document["models"]["profiles"]["strata-responses"]["responses_reasoning_levels"] =
                json!(["none", "medium", "high"]);
            let config = AppConfig::parse(&document.to_string()).unwrap();
            let model = config.resolve_model(Some("strata-responses")).unwrap();
            assert_eq!(model.reasoning_options().dialect, None);
            assert!(matches!(
                model.model_config().unwrap(),
                clew::ProductionModelConfig::Custom(_)
            ));
        }
        for levels in [json!(["low", "low"]), json!(["bad level"])] {
            document["models"]["profiles"]["strata-responses"]["responses_reasoning_levels"] =
                levels;
            assert!(AppConfig::parse(&document.to_string()).is_err());
        }
        document["models"]["profiles"]["strata-responses"]["responses_reasoning_levels"] =
            json!([]);
        document["models"]["profiles"]["strata"]["responses_reasoning_levels"] = json!(["high"]);
        assert!(AppConfig::parse(&document.to_string()).is_err());
    }

    #[test]
    fn protocol_selection_reaches_both_model_instances() {
        let example = include_str!("../config.example.json");
        let config =
            AppConfig::parse(&example.replace("\"chat_completions\"", "\"responses\"")).unwrap();
        let selected = config.resolve_model(Some("strata")).unwrap();
        assert_eq!(selected.protocol, clew::ModelProtocol::Responses);
        let main = selected.model_config().unwrap();
        let compact = selected.model_config().unwrap();
        assert_eq!(main.protocol(), clew::ModelProtocol::Responses);
        assert_eq!(compact.protocol(), clew::ModelProtocol::Responses);
        assert_eq!(main, compact);
    }

    #[test]
    fn explicit_capacity_one_does_not_inherit_a_hidden_batch_limit() {
        let input = r#"{"tools":{"execution_capacity":1}}"#;
        let source: ConfigFile = serde_json::from_str(input).unwrap();
        let saved = serde_json::to_value(&source).unwrap();
        assert!(saved["tools"].get("parallel_limit").is_none());
        let config = AppConfig::from_document(&source).unwrap();
        assert_eq!(config.parallel_tools(), None);
        assert_eq!(config.execution_capacity(), Some(1));
    }

    #[test]
    fn defaults_and_explicit_tool_limits_are_validated() {
        let defaults = AppConfig::parse("{}").unwrap();
        assert_eq!(
            (defaults.parallel_tools(), defaults.execution_capacity()),
            (None, None)
        );
        let serial = AppConfig::parse(r#"{"tools":{"parallel_limit":1}}"#).unwrap();
        assert_eq!(
            (serial.parallel_tools(), serial.execution_capacity()),
            (Some(1), None)
        );
        let parallel =
            AppConfig::parse(r#"{"tools":{"parallel_limit":3,"execution_capacity":4}}"#).unwrap();
        assert_eq!(
            (parallel.parallel_tools(), parallel.execution_capacity()),
            (Some(3), Some(4))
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
        assert_eq!(config.parallel_tools(), None);
        assert_eq!(config.execution_capacity(), None);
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
        assert_eq!(AppConfig::load(&path).unwrap().parallel_tools(), None);
        std::fs::write(&path, r#"{"tools":{"parallel_limit":3}}"#).unwrap();
        let config = AppConfig::load(&path).unwrap();
        assert_eq!(
            (config.parallel_tools(), config.execution_capacity()),
            (Some(3), None)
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
