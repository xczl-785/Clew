//! Desktop's bounded setup projection. Configuration and credential ownership
//! remain with the existing AppConfig, ConfigStore, and SystemCredentials.
use super::{
    ConfigSnapshot, ConfigStore, ConfigStoreErrorKind, CredentialStatus, LocalDataRoot,
    ProfileSettings, ReasoningPolicy, Reply, ServiceBackend, ServiceSettings, Value, available,
    config_store, credential_statuses, json, view_profiles,
};
use crate::{
    app_config::{AppConfig, Authentication, BudgetMode, ImageInputPolicy},
    credentials::{CredentialStore, SystemCredentials},
    model_management::{
        Command, DEFAULT_CONTEXT_TOKENS, DEFAULT_OUTPUT_TOKENS, ManagementErrorKind,
        ModelManagement,
    },
    model_probe::{self, ProbeKind},
    model_runtime::ModelSnapshot,
};
use clew::{ReasoningDeclaration, ReasoningDialect, TurnCancellation};
use serde::Deserialize;
use std::path::Path;
use url::{Host, Url};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Draft {
    profile_id: Option<String>,
    service_id: Option<String>,
    backend: Option<ServiceBackend>,
    base_url: Option<String>,
    vertex: Option<crate::app_config::VertexSettings>,
    service_name: Option<String>,
    model: String,
    display_name: Option<String>,
    protocol: Protocol,
    auth: Auth,
    reasoning_dialect: Option<ReasoningDialect>,
    reasoning_levels: Option<Vec<String>>,
    additional_tools: Option<bool>,
    context_window_tokens: Option<u64>,
    max_output_tokens: Option<u64>,
    #[serde(default)]
    image_input: ImageInputPolicy,
    tool_image_input: Option<bool>,
    #[serde(default)]
    make_default: bool,
    #[serde(default)]
    confirm_shared: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ServiceDraft {
    service_id: Option<String>,
    backend: Option<ServiceBackend>,
    base_url: Option<String>,
    vertex: Option<crate::app_config::VertexSettings>,
    service_name: Option<String>,
    auth: Auth,
    reasoning_dialect: Option<ReasoningDialect>,
    reasoning_levels: Option<Vec<String>>,
    additional_tools: Option<bool>,
    #[serde(default)]
    confirm_shared: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ServiceAction {
    Refresh,
    Disconnect,
    Visibility,
    Delete,
    ForgetDisconnectedSdk,
}

// Borrow both setup forms through one validation path without duplicating a key.
struct ServiceInput<'a> {
    backend: Option<ServiceBackend>,
    base_url: Option<&'a str>,
    vertex: Option<&'a crate::app_config::VertexSettings>,
    service_name: Option<&'a str>,
    auth: &'a Auth,
    reasoning_dialect: Option<ReasoningDialect>,
    reasoning_levels: Option<&'a [String]>,
    additional_tools: Option<bool>,
}
impl<'a> From<&'a ServiceDraft> for ServiceInput<'a> {
    fn from(draft: &'a ServiceDraft) -> Self {
        Self {
            backend: draft.backend,
            base_url: draft.base_url.as_deref(),
            vertex: draft.vertex.as_ref(),
            service_name: draft.service_name.as_deref(),
            auth: &draft.auth,
            reasoning_dialect: draft.reasoning_dialect,
            reasoning_levels: draft.reasoning_levels.as_deref(),
            additional_tools: draft.additional_tools,
        }
    }
}
impl<'a> From<&'a Draft> for ServiceInput<'a> {
    fn from(draft: &'a Draft) -> Self {
        Self {
            backend: draft.backend,
            base_url: draft.base_url.as_deref(),
            vertex: draft.vertex.as_ref(),
            service_name: draft.service_name.as_deref(),
            auth: &draft.auth,
            reasoning_dialect: draft.reasoning_dialect,
            reasoning_levels: draft.reasoning_levels.as_deref(),
            additional_tools: draft.additional_tools,
        }
    }
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Protocol {
    Auto,
    ChatCompletions,
    Responses,
    GeminiGenerateContent,
    AnthropicMessages,
}

impl Protocol {
    fn label(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::ChatCompletions => "chat_completions",
            Self::Responses => "responses",
            Self::GeminiGenerateContent => "gemini_generate_content",
            Self::AnthropicMessages => "anthropic_messages",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Auth {
    Keep,
    GoogleAdc,
    None,
    Environment { variable: String },
    Protected { secret: Secret },
}

#[derive(Deserialize)]
#[serde(transparent)]
struct Secret(String);
impl Drop for Secret {
    fn drop(&mut self) {
        std::mem::take(&mut self.0).into_bytes().fill(0);
    }
}

fn read(store: &ConfigStore) -> Result<ConfigSnapshot, &'static str> {
    store.load_unobserved().map_err(|_| "settings_unavailable")
}

fn checked(store: &ConfigStore, version: &str) -> Result<ConfigSnapshot, &'static str> {
    let snapshot = read(store)?;
    if snapshot.desktop_revision() != version {
        return Err("version_conflict");
    }
    Ok(snapshot)
}

fn save_error(kind: ConfigStoreErrorKind) -> &'static str {
    match kind {
        ConfigStoreErrorKind::VersionConflict => "version_conflict",
        ConfigStoreErrorKind::Busy => "busy",
        ConfigStoreErrorKind::WriteProtected => "protected_path",
        ConfigStoreErrorKind::CredentialStorage => "credential_storage",
        ConfigStoreErrorKind::InvalidConfiguration => "invalid_model_setup",
        ConfigStoreErrorKind::BackupUnavailable => "backup_unavailable",
        _ => "settings_unavailable",
    }
}

fn auth_kind(auth: &Authentication) -> &'static str {
    match auth {
        Authentication::None => "none",
        Authentication::GoogleAdc => "google_adc",
        Authentication::BearerEnv { .. } => "environment",
        Authentication::LocalCredential { .. } => "protected",
        Authentication::SiwcAccount { .. } => "account",
    }
}

fn providers() -> Vec<Value> {
    use ServiceBackend::*;
    [
        Custom,
        OpenaiSdk,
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
    ]
    .into_iter()
    .map(|backend| {
        // These are ingress choices, not membership or capability facts
        // for arbitrary models. AppConfig validates the exact model later.
        let spec = backend.provider();
        let protocols: Vec<&str> = if let Some(provider) = spec {
            provider
                .protocol_priority()
                .iter()
                .map(|protocol| protocol.as_str())
                .collect()
        } else if backend == Custom {
            vec!["chat_completions", "responses", "anthropic_messages"]
        } else {
            vec!["gemini_generate_content"]
        };
        json!({
            "backend":backend,"label":backend.label(),
            "baseUrl":match backend {
                GeminiDeveloper => "https://generativelanguage.googleapis.com/v1beta/",
                GoogleVertex => "https://aiplatform.googleapis.com/v1/",
                _ => backend.provider().map_or("", |provider| provider.endpoint()),
            },
            "authKind":if backend == GoogleVertex { "google_adc" } else { "key" },
            "catalogAvailable":true,
            "protocols":protocols,
            "protocolAutomatic":spec.is_some() && backend != AnthropicSdk,
        })
    })
    .collect()
}

fn snapshot(store: &ConfigStore, state: &ConfigSnapshot) -> Reply {
    let configured = state.document.as_ref().ok();
    let credentials = credential_statuses(state, store);
    let metadata = configured.and_then(|doc| super::desktop_model_memory(doc, store));
    let services = configured.map(|doc| {
        let labels = doc.models.service_labels();
        doc.models.services.iter().map(|(id,service)|{
            let endpoint = service.effective_url();
            let safe_endpoint = eligible_destination(endpoint);
            let credential_status = credentials[id.as_str()];
            let connected = match service.auth {
                Authentication::SiwcAccount { .. } => credential_status == CredentialStatus::SiwcReady,
                Authentication::None => service.backend == ServiceBackend::Custom && safe_endpoint,
                // Compatibility field: this permits selecting the local configuration.
                // ADC existence and authorization are not observed by settings.
                Authentication::GoogleAdc => credential_status == CredentialStatus::AdcConfigured,
                Authentication::BearerEnv { .. } =>
                    safe_endpoint && credential_status == CredentialStatus::Unverified,
                _ => true,
            };
            json!({
                "id":id,"backend":service.backend,"displayName":service.display_name,
                "label":labels[id.as_str()],
                // Older hand-written configurations can contain private URL
                // components. Do not project any part of an unsafe endpoint;
                // the user must explicitly provide a replacement to repair it.
                "baseUrl":if safe_endpoint { endpoint } else { "" },
                "probeAvailable":safe_endpoint && service.backend != ServiceBackend::ChatgptSiwc && !service.backend.is_google(),
                "vertex":service.vertex,
                "additionalTools":service.backend.is_custom() && service.additional_tools,
                "catalogAvailable":safe_endpoint,
                "catalogSource":match (service.backend, &service.auth) {
                    (ServiceBackend::GoogleVertex, Authentication::GoogleAdc) => "vertex_publisher",
                    (ServiceBackend::GoogleVertex, _) => "models_dev",
                    (ServiceBackend::GlmSdk, _)
                        if crate::access_diagnostics::AccessContext::new(
                            service.backend,
                            endpoint,
                        ) == crate::access_diagnostics::AccessContext::Glm =>
                    {
                        "bundled_reference"
                    }
                    _ => "endpoint",
                },
                "visible":service.visible,
                "authKind":auth_kind(&service.auth),
                "credentialStatus":credential_status,
                "connected":connected,
                "catalogError":null,
                "catalogAt":catalog_time(metadata.as_ref().and_then(|memory| {
                    // Only scope SDK cache entries when a cached record exists.
                    // Key-reference and ADC replay never exchange a token here.
                    super::scoped_desktop_catalog(store, memory, configured?, id, service, &SystemCredentials)?
                        .updated_at_unix_seconds
                })),
                "reasoningDialect":service.reasoning.as_ref().map(|d|d.dialect),
                "reasoningLevels":service.reasoning.as_ref().map_or(&[][..],|d|d.supported_levels.as_slice()),
            })
        }).collect::<Vec<_>>()
    }).unwrap_or_default();
    let mut result = if configured.is_some() {
        view_profiles(
            state,
            store,
            metadata.as_ref(),
            true,
            &SystemCredentials,
            &credentials,
        )?
    } else {
        json!({"profiles":[],"defaultProfile":null,"permission":"ask","version":state.desktop_revision()})
    };
    result["status"] = json!(if configured.is_none() {
        "invalid"
    } else if result["profiles"].as_array().is_some_and(Vec::is_empty) {
        "empty"
    } else {
        "configured"
    });
    result["protectedStorage"] = json!(SystemCredentials::supported());
    result["canRestore"] = json!(store.desktop_can_restore());
    result["services"] = json!(services);
    result["providers"] = json!(providers());
    Ok(result)
}

fn catalog_time(updated: Option<u64>) -> Option<String> {
    updated
        .and_then(|seconds| i64::try_from(seconds).ok())
        .and_then(|seconds| chrono::DateTime::from_timestamp(seconds, 0))
        .map(|time| time.to_rfc3339())
}

pub(super) fn inspect(root: &LocalDataRoot, repo: Option<&Path>) -> Reply {
    let store = config_store(root, repo)?;
    snapshot(&store, &read(&store)?)
}

fn checked_text(text: &str, max: usize) -> Result<String, &'static str> {
    if text.len() > max || text.chars().any(char::is_control) {
        return Err("invalid_model_setup");
    }
    Ok(text.trim().to_owned())
}
fn update_label(target: &mut Option<String>, text: Option<&str>) -> Result<(), &'static str> {
    if let Some(text) = text {
        let text = checked_text(text, 512)?;
        *target = (!text.is_empty()).then_some(text);
    }
    Ok(())
}

fn eligible_destination(endpoint: &str) -> bool {
    if endpoint.chars().any(char::is_control) {
        return false;
    }
    let Ok(url) = Url::parse(endpoint) else {
        return false;
    };
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return false;
    }
    match (url.scheme(), url.host()) {
        ("https", Some(_)) => true,
        ("http", Some(host)) => {
            let loopback = match host {
                Host::Ipv4(ip) if ip == std::net::Ipv4Addr::LOCALHOST => "127.0.0.1",
                Host::Ipv6(ip) if ip == std::net::Ipv6Addr::LOCALHOST => "[::1]",
                _ => return false,
            };
            // The URL parser normalizes abbreviated IPv4 and other forms to
            // loopback. Only the displayed literal forms are eligible; never
            // authorize a hostname/DNS, a private network, or an external IP.
            endpoint
                .split_once("://")
                .and_then(|(_, rest)| rest.split('/').next())
                .and_then(|authority| authority.strip_prefix(loopback))
                .is_some_and(|tail| tail.is_empty() || tail.starts_with(':'))
        }
        _ => false,
    }
}

fn configure_service(
    draft: &Draft,
    old: Option<&ServiceSettings>,
    old_profile: Option<&ProfileSettings>,
) -> Result<ServiceSettings, &'static str> {
    configure_service_input(
        ServiceInput::from(draft),
        old,
        Some(draft.protocol),
        old_profile,
        &[
            draft.model.as_str(),
            draft.display_name.as_deref().unwrap_or(""),
        ],
        true,
    )
}

fn configure_service_input(
    draft: ServiceInput<'_>,
    old: Option<&ServiceSettings>,
    protocol: Option<Protocol>,
    old_profile: Option<&ProfileSettings>,
    additional_text: &[&str],
    persist_secret: bool,
) -> Result<ServiceSettings, &'static str> {
    use ServiceBackend::{ChatgptSiwc, Custom};
    let backend = draft.backend.or(old.map(|s| s.backend)).unwrap_or(Custom);
    if backend == ChatgptSiwc || old.is_some_and(|s| s.backend != backend) {
        return Err("invalid_model_setup");
    }
    let mut target = old.cloned().unwrap_or_else(|| ServiceSettings {
        additional_tools: false,
        display_name: None,
        visible: true,
        backend,
        base_url: String::new(),
        auth: Authentication::None,
        extra_body: json!({}),
        reasoning: None,
        vertex: None,
    });
    update_label(&mut target.display_name, draft.service_name)?;
    if let Some(url) = &draft.base_url {
        let url = checked_text(url, 2048)?;
        if backend.is_google() {
            if !url.is_empty() && url != target.effective_url() {
                return Err("invalid_model_setup");
            }
            target.base_url.clear();
        } else if let Some(provider) = backend.provider() {
            if !url.is_empty() && url != provider.endpoint() && url != target.effective_url() {
                return Err("invalid_model_setup");
            }
            // An unmodified legacy endpoint stays; the Desktop doesn't create
            // alternative URLs for fixed providers. Clear an override only on
            // an explicitly supplied empty URL, with new auth if necessary.
            if url != target.effective_url() {
                target.base_url = url;
            }
        } else {
            target.base_url = url;
        }
    }
    if let Some(vertex) = draft.vertex {
        target.vertex = Some(vertex.clone());
    }
    if target.effective_url().is_empty() {
        return Err("invalid_model_setup");
    }
    let endpoint_changed = old.is_none_or(|s| s.effective_url() != target.effective_url());
    if backend.is_custom() {
        target.additional_tools = draft
            .additional_tools
            .unwrap_or(!endpoint_changed && target.additional_tools);
    } else if draft.additional_tools.is_some() {
        return Err("invalid_model_setup");
    }
    let protocol_changed = old_profile.is_some_and(|profile| {
        protocol.is_some_and(|preference| {
            let mut candidate = profile.clone();
            candidate.protocol = preference.label().to_owned();
            old.and_then(|before| profile.effective_protocol(before))
                != candidate.effective_protocol(&target)
        })
    });
    // Both standard SDK protocol paths use the same pinned issuer/endpoint.
    // Never transfer a saved key to a changed destination or a Custom route.
    let official_sdk = backend
        .provider()
        .is_some_and(|provider| provider.matches_official_endpoint(target.effective_url()));
    let auth_changed = !matches!(draft.auth, Auth::Keep);
    target.auth = match &draft.auth {
        Auth::Keep => {
            let old = old.ok_or("invalid_model_setup")?;
            if (endpoint_changed || (protocol_changed && !official_sdk))
                && !matches!(old.auth, Authentication::None)
            {
                return Err("invalid_model_setup");
            }
            old.auth.clone()
        }
        Auth::None => Authentication::None,
        Auth::GoogleAdc => Authentication::GoogleAdc,
        Auth::Environment { variable } => {
            let variable = checked_text(variable, 128)?;
            if variable.is_empty() {
                return Err("invalid_model_setup");
            }
            Authentication::BearerEnv { variable }
        }
        Auth::Protected { secret } => {
            if persist_secret && !SystemCredentials::supported() {
                return Err("protected_credential_unsupported");
            }
            if secret.0.trim().is_empty()
                || secret.0.len() > 2048
                || secret.0.chars().any(char::is_control)
            {
                return Err("invalid_model_setup");
            }
            if [
                target.effective_url(),
                target.display_name.as_deref().unwrap_or(""),
            ]
            .into_iter()
            .chain(additional_text.iter().copied())
            .any(|text| text.contains(&secret.0))
            {
                return Err("invalid_model_setup");
            }
            // AppConfig validates this reference before any vault operation.
            // ConfigStore owns replacing it and rolling it back on failed CAS.
            Authentication::LocalCredential {
                reference: "pending-desktop-credential".to_owned(),
            }
        }
    };
    if old.is_some_and(|previous| previous.changes_vertex_auth_method(&target)) {
        return Err("invalid_model_setup");
    }
    if backend != Custom && matches!(target.auth, Authentication::None) {
        return Err("invalid_model_setup");
    }
    if (endpoint_changed || auth_changed || protocol_changed)
        && !eligible_destination(target.effective_url())
    {
        return Err("invalid_model_setup");
    }
    if backend == Custom
        && protocol.is_none_or(|protocol| matches!(protocol, Protocol::ChatCompletions))
        && (draft.reasoning_dialect.is_some() || draft.reasoning_levels.is_some())
    {
        let levels = draft.reasoning_levels.unwrap_or_default().to_vec();
        if draft.reasoning_dialect.is_none() && !levels.is_empty() {
            return Err("invalid_model_setup");
        }
        target.reasoning = draft.reasoning_dialect.map(|dialect| ReasoningDeclaration {
            dialect,
            supported_levels: levels,
        });
    } else if backend != Custom
        && (draft.reasoning_dialect.is_some()
            || draft
                .reasoning_levels
                .as_ref()
                .is_some_and(|levels| !levels.is_empty()))
    {
        return Err("invalid_model_setup");
    }
    Ok(target)
}

fn configure_profile(
    draft: &Draft,
    service: &ServiceSettings,
    service_id: &str,
    old: Option<&ProfileSettings>,
    old_service: Option<&ServiceSettings>,
) -> Result<ProfileSettings, &'static str> {
    let model = checked_text(&draft.model, 512)?;
    if model.is_empty() {
        return Err("invalid_model_setup");
    }
    let mut profile = old.cloned().unwrap_or_else(|| ProfileSettings {
        image_input: Default::default(),
        tool_image_input: false,
        visible: true,
        display_name: None,
        service: service_id.to_owned(),
        model: model.clone(),
        protocol: draft.protocol.label().to_owned(),
        reasoning: ReasoningPolicy::ServiceDefault,
        responses_reasoning_levels: Vec::new(),
        context_mode: BudgetMode::Manual,
        compact_threshold_mode: BudgetMode::Manual,
        automatic_context_scope: None,
        automatic_context_origin: crate::model_budget::CapacityOrigin::Unknown,
        context_window_tokens: DEFAULT_CONTEXT_TOKENS,
        max_output_tokens: DEFAULT_OUTPUT_TOKENS,
        output_reserve_tokens: DEFAULT_OUTPUT_TOKENS,
        compact_threshold_tokens: (DEFAULT_CONTEXT_TOKENS - DEFAULT_OUTPUT_TOKENS) * 4 / 5,
        connect_timeout_seconds: 15,
        read_timeout_seconds: 300,
        wait_notice_seconds: 30,
        request_deadline_seconds: 300,
    });
    update_label(&mut profile.display_name, draft.display_name.as_deref())?;
    profile.model = model;
    profile.protocol = draft.protocol.label().to_owned();
    let changed = old.is_none_or(|old| {
        old.model != profile.model
            || old.effective_protocol(service) != profile.effective_protocol(service)
    });
    profile.image_input = draft.image_input;
    profile.tool_image_input = service.backend.is_custom()
        && matches!(
            draft.protocol,
            Protocol::Responses | Protocol::AnthropicMessages
        )
        && draft.tool_image_input.unwrap_or(
            !changed
                && old_service.is_some_and(|old| old.effective_url() == service.effective_url())
                && profile.tool_image_input,
        );
    if service.backend.is_custom() && matches!(draft.protocol, Protocol::Responses) {
        if let Some(levels) = &draft.reasoning_levels {
            profile.responses_reasoning_levels = levels.clone();
        } else if changed {
            profile.responses_reasoning_levels.clear();
        }
    } else {
        profile.responses_reasoning_levels.clear();
    }
    if changed
        || service.backend.is_custom()
            && matches!(draft.protocol, Protocol::ChatCompletions)
            && service.reasoning.is_none()
    {
        profile.reasoning = if service.backend.is_custom()
            && matches!(draft.protocol, Protocol::ChatCompletions)
            && service.reasoning.is_none()
        {
            ReasoningPolicy::Off
        } else {
            ReasoningPolicy::ServiceDefault
        };
    }

    let context = draft
        .context_window_tokens
        .unwrap_or(profile.context_window_tokens);
    let output = draft.max_output_tokens.unwrap_or(profile.max_output_tokens);
    if context > 10_000_000
        || output > 1_000_000
        || output == 0
        || draft
            .reasoning_levels
            .as_ref()
            .is_some_and(|levels| levels.len() > 16)
    {
        return Err("invalid_model_setup");
    }
    if context != profile.context_window_tokens || output != profile.max_output_tokens {
        // For a new profile, or when the reserve simply matched the previous
        // output budget, follow the chosen output. Keep an independently
        // configured reserve on existing profiles under the same validation.
        let reserve = if old.is_none_or(|old| old.output_reserve_tokens == old.max_output_tokens) {
            output
        } else {
            output.max(profile.output_reserve_tokens.min(context.saturating_sub(1)))
        };
        let soft = context.checked_sub(reserve).ok_or("invalid_model_setup")?;
        profile.context_window_tokens = context;
        profile.max_output_tokens = output;
        profile.output_reserve_tokens = reserve;
        profile.compact_threshold_tokens = soft * 4 / 5;
        profile.context_mode = BudgetMode::Manual;
        profile.compact_threshold_mode = BudgetMode::Manual;
        profile.automatic_context_scope = None;
        profile.automatic_context_origin = crate::model_budget::CapacityOrigin::Unknown;
    }
    Ok(profile)
}

pub(super) fn save(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    draft: Draft,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let mut document = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    let old_profile = draft
        .profile_id
        .as_ref()
        .map(|id| {
            document
                .models
                .profiles
                .get(id)
                .ok_or("invalid_model_setup")
        })
        .transpose()?;
    if old_profile.is_some_and(|p| draft.service_id.as_ref().is_some_and(|id| id != &p.service)) {
        return Err("invalid_model_setup");
    }
    let old_service_id = draft
        .service_id
        .as_ref()
        .or_else(|| old_profile.map(|p| &p.service));
    let old_service = old_service_id
        .map(|id| {
            document
                .models
                .services
                .get(id)
                .ok_or("invalid_model_setup")
        })
        .transpose()?;
    let service_id = old_service_id
        .cloned()
        .unwrap_or_else(|| crate::new_runtime_id("service"));
    let profile_id = draft
        .profile_id
        .clone()
        .unwrap_or_else(|| crate::new_runtime_id("model"));
    let service = configure_service(&draft, old_service, old_profile)?;
    let other_profiles = document
        .models
        .profiles
        .iter()
        .any(|(id, p)| p.service == service_id && id != &profile_id);
    if other_profiles
        && (Some(&service) != old_service || matches!(draft.auth, Auth::Protected { .. }))
        && !draft.confirm_shared
    {
        return Err("shared_service_confirmation");
    }
    let profile = configure_profile(&draft, &service, &service_id, old_profile, old_service)?;
    document
        .models
        .reset_anthropic_tool_images_for_new_endpoint(&service_id, &service);
    document.models.services.insert(service_id.clone(), service);
    document.models.profiles.insert(profile_id.clone(), profile);
    if draft.make_default {
        document.models.default_profile = Some(profile_id.clone());
    }
    AppConfig::from_document_text(&document).map_err(|_| "invalid_model_setup")?;
    let saved = match &draft.auth {
        Auth::Protected { secret } => {
            store.ensure_writable().map_err(|e| save_error(e.kind))?;
            store.save_with_secret(&base, document, &service_id, &secret.0, &SystemCredentials)
        }
        _ => store.save(&base, &document),
    }
    .map_err(|e| save_error(e.kind))?;
    let mut reply = snapshot(&store, &saved)?;
    reply["savedServiceId"] = json!(service_id);
    reply["savedProfileId"] = json!(profile_id);
    Ok(reply)
}

pub(super) fn save_service(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    draft: ServiceDraft,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let mut document = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    let old = draft
        .service_id
        .as_ref()
        .map(|id| {
            document
                .models
                .services
                .get(id)
                .ok_or("invalid_model_setup")
        })
        .transpose()?;
    let service_id = draft
        .service_id
        .clone()
        .unwrap_or_else(|| crate::new_runtime_id("service"));
    let service = configure_service_input(ServiceInput::from(&draft), old, None, None, &[], true)?;
    if document
        .models
        .profiles
        .values()
        .any(|profile| profile.service == service_id)
        && (Some(&service) != old || matches!(draft.auth, Auth::Protected { .. }))
        && !draft.confirm_shared
    {
        return Err("shared_service_confirmation");
    }
    document
        .models
        .reset_anthropic_tool_images_for_new_endpoint(&service_id, &service);
    document.models.services.insert(service_id.clone(), service);
    AppConfig::from_document_text(&document).map_err(|_| "invalid_model_setup")?;
    // SaveProvider initiates background discovery; Desktop saving intentionally
    // commits only configuration/credentials and never performs network IO.
    let saved = match &draft.auth {
        Auth::Protected { secret } => {
            store.ensure_writable().map_err(|e| save_error(e.kind))?;
            store.save_with_secret(&base, document, &service_id, &secret.0, &SystemCredentials)
        }
        _ => store.save(&base, &document),
    }
    .map_err(|e| save_error(e.kind))?;
    let mut reply = snapshot(&store, &saved)?;
    reply["savedServiceId"] = json!(service_id);
    Ok(reply)
}

fn management_error(kind: ManagementErrorKind) -> &'static str {
    match kind {
        ManagementErrorKind::VersionConflict => "version_conflict",
        ManagementErrorKind::Busy => "busy",
        ManagementErrorKind::WriteProtected => "protected_path",
        ManagementErrorKind::CredentialStorage => "credential_storage",
        ManagementErrorKind::CredentialPreparation => "probe_credential",
        ManagementErrorKind::SharedConfirmation => "shared_service_confirmation",
        ManagementErrorKind::InvalidConfiguration => "invalid_model_setup",
        _ => "settings_unavailable",
    }
}

pub(super) fn automatic_budget(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    profile: &str,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let expected = base.version();
    let mut manager = ModelManagement::new_desktop(store, base);
    manager
        .execute_at(Command::UseAutomaticBudget(profile.to_owned()), &expected)
        .map_err(|error| management_error(error.kind()))?;
    inspect(root, repo)
}

pub(super) async fn service_action(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    id: &str,
    action: ServiceAction,
    visible: Option<bool>,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let service = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .models
        .services
        .get(id)
        .ok_or("invalid_model_setup")?;
    if visible.is_some() && !matches!(action, ServiceAction::Visibility) {
        return Err("invalid_model_setup");
    }
    if (service.backend == ServiceBackend::ChatgptSiwc
        && !matches!(action, ServiceAction::Disconnect))
        || (matches!(action, ServiceAction::Delete) && !service.backend.is_custom())
        || (matches!(action, ServiceAction::ForgetDisconnectedSdk)
            && (service.backend.provider().is_none() || service.auth != Authentication::None))
    {
        return Err("invalid_model_setup");
    }
    let custom = service.backend.is_custom();
    if matches!(action, ServiceAction::Refresh) {
        if !eligible_destination(service.effective_url()) {
            return Err("probe_destination");
        }
    }
    let command = match action {
        ServiceAction::Refresh => Command::DiscoverService(id.to_owned()),
        ServiceAction::Disconnect
        | ServiceAction::Delete
        | ServiceAction::ForgetDisconnectedSdk => Command::DisconnectService {
            service: id.to_owned(),
        },
        ServiceAction::Visibility => Command::SetServiceVisibility {
            service: id.to_owned(),
            visible: visible.ok_or("invalid_model_setup")?,
        },
    };
    let expected = base.version();
    let mut manager = ModelManagement::new_desktop(store, base);
    let mut catalog_error = None;
    if let Err(error) = manager.execute_at(command, &expected) {
        if matches!(action, ServiceAction::Refresh)
            && error.kind() == ManagementErrorKind::CredentialPreparation
        {
            catalog_error = Some((
                "catalog_credential",
                "The credentials needed to refresh this catalog are unavailable. The saved service was kept.",
            ));
        } else {
            return Err(management_error(error.kind()));
        }
    }
    let mut catalog_at = None;
    if matches!(action, ServiceAction::Refresh) && catalog_error.is_none() {
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(25);
        loop {
            manager.poll();
            let (loading, failed, updated) = manager.desktop_catalog_status(id);
            if !loading {
                if let Some(code) = failed {
                    catalog_error = Some((
                        if code == "model_access_failed" {
                            "catalog_failed"
                        } else {
                            code
                        },
                        "The model catalog could not be refreshed. The saved service and existing models were kept.",
                    ));
                } else {
                    catalog_at = updated;
                }
                break;
            }
            if tokio::time::Instant::now() >= deadline {
                let _ = manager.execute(Command::CancelActivity);
                catalog_error = Some((
                    "catalog_timeout",
                    "The model catalog refresh timed out. The saved service and existing models were kept.",
                ));
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }
    // Re-read through the non-observing projection, never the manager's full
    // view (which resolves unrelated credentials and inspects account state).
    let mut reply = inspect(root, repo)?;
    if matches!(
        action,
        ServiceAction::Disconnect | ServiceAction::Delete | ServiceAction::ForgetDisconnectedSdk
    ) && manager.service_cleanup_pending()
    {
        reply["serviceCleanupPending"] = json!(true);
    }
    if matches!(action, ServiceAction::Refresh)
        && let Some(service) = reply["services"]
            .as_array_mut()
            .and_then(|services| services.iter_mut().find(|service| service["id"] == id))
    {
        service["catalogError"] = json!(catalog_error.map(|(_, message)| message));
        service["catalogErrorCode"] = json!(catalog_error.map(|(code, _)| code));
        if custom
            && catalog_error.is_none()
            && catalog_at.is_some()
            && let Some(models) = manager.accepted_catalog_models(id)
        {
            service["catalogModels"] = json!(
                models
                    .iter()
                    .map(|model| json!({"id":model.id,"label":model.label}))
                    .collect::<Vec<_>>()
            );
        }
        if let Some(time) = catalog_time(catalog_at) {
            service["catalogAt"] = json!(time);
        }
    }
    Ok(reply)
}

pub(super) fn set_visibility(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    id: &str,
    visible: bool,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let mut document = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    let profile = document
        .models
        .profiles
        .get_mut(id)
        .ok_or("invalid_profile")?;
    // Visibility does not rewrite the default, credentials, or active model.
    profile.visible = visible;
    AppConfig::from_document_text(&document).map_err(|_| "invalid_model_setup")?;
    let saved = store
        .save(&base, &document)
        .map_err(|e| save_error(e.kind))?;
    snapshot(&store, &saved)
}

pub(super) fn restore(root: &LocalDataRoot, repo: Option<&Path>, version: &str) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let restored = store
        .desktop_restore(&base)
        .map_err(|e| save_error(e.kind))?;
    snapshot(&store, &restored)
}

// A draft secret is never written to SystemCredentials, including failed probes.
struct ProbeCredentials<'a>(Option<&'a Secret>);
impl CredentialStore for ProbeCredentials<'_> {
    fn read(&self, reference: &str) -> Result<Option<String>, String> {
        if reference == "pending-desktop-credential" && self.0.is_some() {
            Ok(self.0.map(|secret| secret.0.clone()))
        } else {
            SystemCredentials.read(reference)
        }
    }
    fn create(&self, _: &str) -> Result<String, String> {
        Err("Draft probes cannot save credentials".to_owned())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        Err("Draft probes cannot delete credentials".to_owned())
    }
}

pub(super) async fn probe_setup(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    draft: Draft,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let mut document = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    let old_profile = draft
        .profile_id
        .as_ref()
        .map(|id| {
            document
                .models
                .profiles
                .get(id)
                .ok_or("invalid_model_setup")
        })
        .transpose()?;
    if old_profile.is_some_and(|p| draft.service_id.as_ref().is_some_and(|id| id != &p.service)) {
        return Err("invalid_model_setup");
    }
    let old_service_id = draft
        .service_id
        .as_ref()
        .or_else(|| old_profile.map(|profile| &profile.service));
    let old_service = old_service_id
        .map(|id| {
            document
                .models
                .services
                .get(id)
                .ok_or("invalid_model_setup")
        })
        .transpose()?;
    let service_id = old_service_id
        .cloned()
        .unwrap_or_else(|| crate::new_runtime_id("service"));
    let profile_id = draft
        .profile_id
        .clone()
        .unwrap_or_else(|| crate::new_runtime_id("model"));
    let service = configure_service_input(
        ServiceInput::from(&draft),
        old_service,
        Some(draft.protocol),
        old_profile,
        &[
            draft.model.as_str(),
            draft.display_name.as_deref().unwrap_or(""),
        ],
        false,
    )?;
    if service.backend != ServiceBackend::Custom || !eligible_destination(service.effective_url()) {
        return Err("probe_destination");
    }
    let profile = configure_profile(&draft, &service, &service_id, old_profile, old_service)?;
    // Only this in-memory projection is altered. No default or live selection is changed.
    let auth_service = service.clone();
    document.models.services.insert(service_id, service);
    document.models.profiles.insert(profile_id.clone(), profile);
    let settings = AppConfig::from_document_text(&document).map_err(|_| "invalid_model_setup")?;
    let resolved = settings
        .resolve_model_text(Some(&profile_id))
        .map_err(|_| "probe_profile")?;
    let secret = match &draft.auth {
        Auth::Protected { secret } => Some(secret),
        _ => None,
    };
    let credentials = ProbeCredentials(secret);
    let model = ModelSnapshot::prepare_with_credentials(resolved, &credentials)
        .map_err(|_| "probe_credential")?;
    let auth = model.config.catalog_target().1.clone();
    let result = model_probe::run_desktop(model, ProbeKind::Text, TurnCancellation::new()).await;
    checked(&store, version)?;
    if auth_service.resolve_auth_text(&credentials).ok().as_ref() != Some(&auth) {
        return Err("probe_credential");
    }
    result.map_err(|error| error.code)?;
    Ok(json!({"status":"passed"}))
}

pub(super) async fn probe(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    version: &str,
    id: &str,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let doc = &base.document.as_ref().map_err(|_| "settings_unavailable")?;
    if !available(doc, id) {
        return Err("probe_profile");
    }
    let profile = &doc.models.profiles[id];
    let service = &doc.models.services[&profile.service];
    if service.backend == ServiceBackend::ChatgptSiwc
        || service.backend.is_google()
        || !eligible_destination(service.effective_url())
    {
        return Err("probe_destination");
    }
    let settings = AppConfig::from_document_text(doc).map_err(|_| "invalid_model_setup")?;
    let resolved = settings
        .resolve_model_text(Some(id))
        .map_err(|_| "probe_profile")?;
    let model = ModelSnapshot::prepare_with_credentials(resolved, &SystemCredentials)
        .map_err(|_| "probe_credential")?;
    let result = model_probe::run_desktop(model, ProbeKind::Text, TurnCancellation::new()).await;
    checked(&store, version)?;
    result.map_err(|error| error.code)?;
    Ok(json!({"status":"passed","profileId":id}))
}

#[cfg(test)]
mod intake_tests {
    use super::*;

    #[test]
    fn official_sdk_profile_switches_to_auto_and_reads_back_effective_protocol() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let mut state = inspect(&root, None).unwrap();
        let mut body = json!({
            "backend":"deepseek_sdk","model":"deepseek-v4-pro","protocol":"chat_completions",
            "auth":{"kind":"environment","variable":"CLEW_ENV_FIXTURE_KEY_UNUSED"}
        });
        state = save(
            &root,
            None,
            state["version"].as_str().unwrap(),
            serde_json::from_value(body.clone()).unwrap(),
        )
        .unwrap();
        let id = state["savedProfileId"].as_str().unwrap().to_owned();
        let row = state["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap();
        assert_eq!(row["protocol"], "chat_completions");
        assert_eq!(row["protocolChoice"], "chat_completions");
        body["profileId"] = json!(id);
        body["auth"] = json!({"kind":"keep"});
        body["protocol"] = json!("auto");
        save(
            &root,
            None,
            state["version"].as_str().unwrap(),
            serde_json::from_value(body).unwrap(),
        )
        .unwrap();
        state = inspect(&root, None).unwrap();
        let row = state["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == id)
            .unwrap();
        assert_eq!(row["protocol"], "responses");
        assert_eq!(row["protocolChoice"], "auto");
        let store = config_store(&root, None).unwrap();
        let snapshot = read(&store).unwrap();
        let document = snapshot.document.unwrap();
        let settings = AppConfig::from_document_text(&document).unwrap();
        let run = settings.resolve_model_text(Some(&id)).unwrap();
        assert_eq!(run.endpoint(), "https://api.deepseek.com/v1/");
        assert_eq!(document.models.profiles[&id].protocol, "auto");
        assert!(matches!(
            document.models.services[&document.models.profiles[&id].service].auth,
            Authentication::BearerEnv { .. }
        ));
    }

    #[test]
    fn custom_tool_images_roundtrip_is_independent_from_user_image_input() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let mut state = inspect(&root, None).unwrap();
        let mut body = json!({"backend":"custom","baseUrl":"https://example.test/v1",
            "model":"tool-vision","protocol":"responses","auth":{"kind":"none"},
            "imageInput":"disabled","toolImageInput":true});
        state = save(
            &root,
            None,
            state["version"].as_str().unwrap(),
            serde_json::from_value(body.clone()).unwrap(),
        )
        .unwrap();
        let id = state["savedProfileId"].as_str().unwrap().to_owned();
        let active = || {
            let snapshot = read(&store).unwrap();
            let app = AppConfig::from_document_text(snapshot.document.as_ref().unwrap()).unwrap();
            ModelSnapshot::prepare_with_credentials(
                app.resolve_model_text(Some(&id)).unwrap(),
                &SystemCredentials,
            )
            .unwrap()
            .config
        };
        assert!(active().supports_tool_images());
        assert!(!active().supports_user_images());
        assert_eq!(
            inspect(&root, None).unwrap()["profiles"][0]["toolImageInput"],
            true
        );
        body["profileId"] = json!(&id);
        body["protocol"] = json!("chat_completions");
        save(
            &root,
            None,
            state["version"].as_str().unwrap(),
            serde_json::from_value(body).unwrap(),
        )
        .unwrap();
        assert!(!active().supports_tool_images());
    }

    #[test]
    fn custom_additional_tools_is_service_opt_in_roundtrip() {
        use clew::{Model, ProductionModel};
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let initial = inspect(&root, None).unwrap();
        let draft = |body| serde_json::from_value(body).unwrap();
        let state = save(
            &root,
            None,
            initial["version"].as_str().unwrap(),
            draft(json!({
                "backend": "custom", "baseUrl": "https://example.test/v1/",
                "model": "ordinary-responses", "protocol": "responses", "auth": {"kind": "none"},
            })),
        )
        .unwrap();
        let profile = state["savedProfileId"].as_str().unwrap();
        let services = state["services"].as_array().unwrap();
        let service = services
            .iter()
            .find(|service| service["backend"] == "custom")
            .unwrap();
        let id = service["id"].as_str().unwrap();
        assert_eq!(service["additionalTools"], false);
        let supports = || {
            let state = read(&store).unwrap();
            let app = AppConfig::from_document_text(state.document.as_ref().unwrap()).unwrap();
            let resolved = app.resolve_model_text(Some(profile)).unwrap();
            let snapshot =
                ModelSnapshot::prepare_with_credentials(resolved, &SystemCredentials).unwrap();
            ProductionModel::new_fixed_target(snapshot.config)
                .supports_incremental_tool_declarations()
        };
        assert!(!supports());
        let write = |state: &Value, mut body: Value| {
            body["confirmShared"] = json!(true);
            save_service(
                &root,
                None,
                state["version"].as_str().unwrap(),
                serde_json::from_value(body).unwrap(),
            )
            .unwrap()
        };
        let enabled = write(
            &state,
            json!({"backend":"custom","serviceId":id,"auth":{"kind":"keep"},"additionalTools":true}),
        );
        assert!(supports());
        let kept = write(
            &enabled,
            json!({"backend":"custom","serviceId":id,"auth":{"kind":"keep"}}),
        );
        assert!(supports());
        write(
            &kept,
            json!({"backend":"custom","serviceId":id,"auth":{"kind":"keep"},"baseUrl":"https://different.example.test/v1"}),
        );
        assert!(
            !supports(),
            "opt-in must not transfer to a changed endpoint without explicit choice"
        );
    }

    #[test]
    fn image_input_reads_saves_and_defaults_for_legacy_drafts() {
        use crate::app_config::ImageInputPolicy;

        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let mut state = inspect(&root, None).unwrap();
        let mut draft = json!({
            "backend": "custom", "baseUrl": "https://example.com/v1/",
            "model": "gemini 4 neon", "protocol": "responses", "auth": {"kind": "none"}
        });
        for policy in [
            None,
            Some("enabled"),
            Some("disabled"),
            Some("auto"),
            Some("enabled"),
            None,
        ] {
            if let Some(policy) = policy {
                draft["imageInput"] = json!(policy);
            } else {
                draft.as_object_mut().unwrap().remove("imageInput");
            }
            state = save(
                &root,
                None,
                state["version"].as_str().unwrap(),
                serde_json::from_value(draft.clone()).unwrap(),
            )
            .unwrap();
            let id = state["savedProfileId"].as_str().unwrap().to_owned();
            let expected = policy.unwrap_or("auto");
            let loaded = inspect(&root, None).unwrap();
            let profile = loaded["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|profile| profile["id"] == id)
                .unwrap();
            assert_eq!(profile["imageInput"], expected);
            let persisted = read(&store).unwrap();
            assert_eq!(
                persisted.document.as_ref().unwrap().models.profiles[&id].image_input,
                serde_json::from_value::<ImageInputPolicy>(json!(expected)).unwrap()
            );
            draft["profileId"] = json!(id);
        }
    }

    #[test]
    fn image_input_sdk_override_preserves_service_and_model_settings() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let initial = inspect(&root, None).unwrap();
        let created = save(
            &root,
            None,
            initial["version"].as_str().unwrap(),
            serde_json::from_value(json!({
                "backend": "gemini_developer", "model": "gemini-4-neon",
                "displayName": "gemini 4 neon",
                "protocol": "gemini_generate_content",
                "auth": {"kind": "environment", "variable": "CLEW_FIXTURE_GEMINI_KEY"}
            }))
            .unwrap(),
        )
        .unwrap();
        let before = read(&store).unwrap().document.unwrap();
        let id = created["savedProfileId"].as_str().unwrap();
        let service_id = created["savedServiceId"].as_str().unwrap();
        let saved = save(
            &root,
            None,
            created["version"].as_str().unwrap(),
            serde_json::from_value(json!({
                "profileId": id, "serviceId": service_id, "model": "gemini-4-neon",
                "protocol": "gemini_generate_content", "auth": {"kind": "keep"},
                "imageInput": "enabled"
            }))
            .unwrap(),
        )
        .unwrap();
        assert_eq!(saved["profiles"][0]["imageInput"], "enabled");
        let after = read(&store).unwrap().document.unwrap();
        assert!(before.models.services == after.models.services);
        let mut expected = before.models.profiles[id].clone();
        expected.image_input = ImageInputPolicy::Enabled;
        assert!(after.models.profiles[id] == expected);
    }

    #[test]
    fn image_input_legacy_config_reads_as_auto_and_invalid_policy_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let mut document: Value =
            serde_json::from_str(include_str!("../../config.example.json")).unwrap();
        for profile in document["models"]["profiles"]
            .as_object_mut()
            .unwrap()
            .values_mut()
        {
            profile.as_object_mut().unwrap().remove("image_input");
        }
        std::fs::write(store.path(), serde_json::to_vec(&document).unwrap()).unwrap();
        let loaded = inspect(&root, None).unwrap();
        assert!(
            loaded["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .all(|profile| profile["imageInput"] == "auto")
        );
        for invalid in [json!("on"), json!(true), json!(1)] {
            assert!(
                serde_json::from_value::<Draft>(json!({
                    "model": "test", "protocol": "responses", "auth": {"kind": "none"},
                    "imageInput": invalid
                }))
                .is_err()
            );
        }
    }

    #[tokio::test]
    async fn local_account_detach_does_not_depend_on_provider_or_remove_a_sibling_binding() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let mut document: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../../config.example.json")).unwrap();
        let mut account = document.models.services["strata"].clone();
        account.backend = ServiceBackend::ChatgptSiwc;
        account.base_url.clear();
        account.extra_body = json!({});
        account.auth = Authentication::SiwcAccount {
            registration: "fixture-shared".into(),
        };
        document
            .models
            .services
            .insert("account-a".into(), account.clone());
        document.models.services.insert("account-b".into(), account);
        let mut profile = document.models.profiles["strata-responses"].clone();
        profile.service = "account-a".into();
        profile.reasoning = clew::ReasoningPolicy::ServiceDefault;
        document
            .models
            .profiles
            .insert("account-a-model".into(), profile.clone());
        profile.service = "account-b".into();
        document
            .models
            .profiles
            .insert("account-b-model".into(), profile);
        document.models.default_profile = Some("account-b-model".into());
        std::fs::write(store.path(), serde_json::to_vec(&document).unwrap()).unwrap();
        let before = inspect(&root, None).unwrap();
        let saved = service_action(
            &root,
            None,
            before["version"].as_str().unwrap(),
            "account-a",
            ServiceAction::Disconnect,
            None,
        )
        .await
        .unwrap();
        assert!(
            !saved["services"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "account-a")
        );
        assert!(
            !saved["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "account-a-model")
        );
        assert_eq!(saved["defaultProfile"], "account-b-model");
        assert!(
            saved["services"]
                .as_array()
                .unwrap()
                .iter()
                .any(|item| item["id"] == "account-b")
        );
        assert!(saved.get("accountRemoteRevoked").is_none());
        let reopened = read(&store).unwrap().document.unwrap();
        assert!(
            reopened.models.services["account-b"].auth
                == document.models.services["account-b"].auth
        );
        assert!(!crate::siwc_management::accounts_root(store.path()).exists());
    }

    #[test]
    fn intake_labels_are_readable_without_changing_instance_or_profile_identity() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let store = config_store(&root, None).unwrap();
        let mut document: crate::app_config::ConfigFile =
            serde_json::from_str(include_str!("../../config.example.json")).unwrap();
        let model_id = "model-987654-12345678987654-0";
        let first = "service-987654-12345678987654-1";
        let second = "service-987654-12345678987654-2";
        let third = "service-987654-12345678987654-3";
        let mut service = document.models.services["strata"].clone();
        service.display_name = Some("Coding".into());
        service.base_url = "https://one.example/v1".into();
        document
            .models
            .services
            .insert(first.into(), service.clone());
        document
            .models
            .services
            .insert(second.into(), service.clone());
        service.base_url = "https://two.example/v1".into();
        document.models.services.insert(third.into(), service);
        let original_model = "example-coding";
        let mut profile = document.models.profiles["strata-responses"].clone();
        profile.service = second.into();
        profile.model = original_model.into();
        document.models.profiles.insert(model_id.into(), profile);
        document.models.default_profile = Some(model_id.into());
        std::fs::write(store.path(), serde_json::to_vec(&document).unwrap()).unwrap();
        let config_before = std::fs::read(store.path()).unwrap();
        let result = inspect(&root, None).unwrap();
        let find = |id: &str| {
            result["services"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["id"] == id)
                .unwrap()
        };
        let first_label = find(first)["label"]
            .as_str()
            .expect("readable instance label");
        let second_label = find(second)["label"].as_str().unwrap();
        let third_label = find(third)["label"].as_str().unwrap();
        assert!(first_label.starts_with("Coding · one.example"));
        assert!(second_label.starts_with("Coding · one.example"));
        assert_ne!(first_label, second_label);
        assert_eq!(third_label, "Coding · two.example");
        assert!(!first_label.contains(first));
        assert!(!second_label.contains(second));
        assert_eq!(find(second)["displayName"], "Coding");

        let work = super::super::settings(&root, None, None).unwrap();
        assert_eq!(work["defaultProfile"], model_id);
        assert_eq!(work["workingModel"]["profile"], model_id);
        assert_eq!(work["workingModel"]["name"], original_model);
        let visible_profile = work["profiles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == model_id)
            .unwrap();
        assert_eq!(visible_profile["service"], second);
        assert_eq!(visible_profile["serviceLabel"], second_label);

        let prepared = read(&store).unwrap();
        let manager = ModelManagement::new_desktop(store, prepared);
        let view = manager.view();
        let row = view.rows.iter().find(|r| r.id == model_id).unwrap();
        assert_eq!(row.service_id, second);
        assert_eq!(row.label, original_model);
        assert_eq!(row.service_label, second_label);
        assert_eq!(std::fs::read(root.config_path()).unwrap(), config_before);
    }
}

#[cfg(test)]
mod anthropic_tests;
