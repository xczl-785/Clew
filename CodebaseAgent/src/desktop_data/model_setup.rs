//! Desktop's bounded setup projection. Configuration and credential ownership
//! remain with the existing AppConfig, ConfigStore, and SystemCredentials.
use super::{
    ConfigSnapshot, ConfigStore, ConfigStoreErrorKind, LocalDataRoot, ProfileSettings,
    ReasoningPolicy, Reply, ServiceBackend, ServiceSettings, Value, available, config_store,
    credential_status, json, view,
};
use crate::{
    app_config::{AppConfig, Authentication, BudgetMode},
    credentials::SystemCredentials,
    model_management::{DEFAULT_CONTEXT_TOKENS, DEFAULT_OUTPUT_TOKENS},
    model_probe::{self, ProbeKind},
    model_runtime::ModelSnapshot,
};
use codebase_agent::{ReasoningDeclaration, ReasoningDialect, TurnCancellation};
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
    service_name: Option<String>,
    model: String,
    display_name: Option<String>,
    protocol: Protocol,
    auth: Auth,
    reasoning_dialect: Option<ReasoningDialect>,
    reasoning_levels: Option<Vec<String>>,
    context_window_tokens: Option<u64>,
    max_output_tokens: Option<u64>,
    #[serde(default)]
    make_default: bool,
    #[serde(default)]
    confirm_shared: bool,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Protocol {
    ChatCompletions,
    Responses,
}

impl Protocol {
    fn label(self) -> &'static str {
        match self {
            Self::ChatCompletions => "chat_completions",
            Self::Responses => "responses",
        }
    }
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum Auth {
    Keep,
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
    ]
    .into_iter()
    .map(|backend| {
        // These are ingress choices, not membership or capability facts
        // for arbitrary models. AppConfig validates the exact model later.
        let protocols: &[&str] = match backend {
            OpenaiSdk | OpencodeGo | KimiSdk => &["responses"],
            GlmSdk | MinimaxSdk => &["chat_completions"],
            _ => &["chat_completions", "responses"],
        };
        json!({
            "backend":backend,"label":backend.label(),
            "baseUrl":backend.provider().map_or("", |provider| provider.endpoint()),
            "protocols":protocols,
        })
    })
    .collect()
}

fn snapshot(store: &ConfigStore, state: &ConfigSnapshot) -> Reply {
    let configured = state.document.as_ref().ok();
    let services = configured.map(|doc| {
        doc.models.services.iter().map(|(id,service)|{
            let endpoint = service.effective_url();
            let safe_endpoint = eligible_destination(endpoint);
            json!({
                "id":id,"backend":service.backend,"displayName":service.display_name,
                // Older hand-written configurations can contain private URL
                // components. Do not project any part of an unsafe endpoint;
                // the user must explicitly provide a replacement to repair it.
                "baseUrl":if safe_endpoint { endpoint } else { "" },
                "probeAvailable":safe_endpoint && service.backend != ServiceBackend::ChatgptSiwc,
                "visible":service.visible,
                "authKind":auth_kind(&service.auth),
                "credentialStatus":credential_status(service),
                "reasoningDialect":service.reasoning.as_ref().map(|d|d.dialect),
                "reasoningLevels":service.reasoning.as_ref().map_or(&[][..],|d|d.supported_levels.as_slice()),
            })
        }).collect::<Vec<_>>()
    }).unwrap_or_default();
    let mut result = if let Some(doc) = configured {
        let has_visible_siwc = doc
            .models
            .services
            .values()
            .any(|s| s.visible && s.backend == ServiceBackend::ChatgptSiwc);
        let metadata = has_visible_siwc
            .then(|| store.desktop_model_memory())
            .flatten();
        view(state, store, metadata.as_ref())?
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
    use ServiceBackend::{ChatgptSiwc, Custom};
    let backend = draft.backend.or(old.map(|s| s.backend)).unwrap_or(Custom);
    if backend == ChatgptSiwc || old.is_some_and(|s| s.backend != backend) {
        return Err("invalid_model_setup");
    }
    let mut target = old.cloned().unwrap_or_else(|| ServiceSettings {
        display_name: None,
        visible: true,
        backend,
        base_url: String::new(),
        auth: Authentication::None,
        extra_body: json!({}),
        reasoning: None,
    });
    if !target.visible {
        return Err("invalid_model_setup");
    }
    update_label(&mut target.display_name, draft.service_name.as_deref())?;
    if let Some(url) = &draft.base_url {
        let url = checked_text(url, 2048)?;
        if let Some(provider) = backend.provider() {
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
    if target.effective_url().is_empty() {
        return Err("invalid_model_setup");
    }
    let endpoint_changed = old.is_none_or(|s| s.effective_url() != target.effective_url());
    let protocol_changed = old_profile.is_some_and(|p| p.protocol != draft.protocol.label());
    let auth_changed = !matches!(draft.auth, Auth::Keep);
    target.auth = match &draft.auth {
        Auth::Keep => {
            let old = old.ok_or("invalid_model_setup")?;
            if (endpoint_changed || protocol_changed) && !matches!(old.auth, Authentication::None) {
                return Err("invalid_model_setup");
            }
            old.auth.clone()
        }
        Auth::None => Authentication::None,
        Auth::Environment { variable } => {
            let variable = checked_text(variable, 128)?;
            if variable.is_empty() {
                return Err("invalid_model_setup");
            }
            Authentication::BearerEnv { variable }
        }
        Auth::Protected { secret } => {
            if !SystemCredentials::supported() {
                return Err("protected_credential_unsupported");
            }
            if secret.0.trim().is_empty()
                || secret.0.len() > 2048
                || secret.0.chars().any(char::is_control)
            {
                return Err("invalid_model_setup");
            }
            if [
                Some(target.effective_url()),
                Some(draft.model.as_str()),
                draft.display_name.as_deref(),
                draft.service_name.as_deref(),
            ]
            .into_iter()
            .flatten()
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
    if backend != Custom && matches!(target.auth, Authentication::None) {
        return Err("invalid_model_setup");
    }
    if (endpoint_changed || auth_changed || protocol_changed)
        && !eligible_destination(target.effective_url())
    {
        return Err("invalid_model_setup");
    }
    if backend == Custom
        && matches!(draft.protocol, Protocol::ChatCompletions)
        && (draft.reasoning_dialect.is_some() || draft.reasoning_levels.is_some())
    {
        let levels = draft.reasoning_levels.clone().unwrap_or_default();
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
) -> Result<ProfileSettings, &'static str> {
    let model = checked_text(&draft.model, 512)?;
    if model.is_empty() || old.is_some_and(|profile| !profile.visible) {
        return Err("invalid_model_setup");
    }
    let mut profile = old.cloned().unwrap_or_else(|| ProfileSettings {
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
    let changed =
        old.is_none_or(|old| old.model != model || old.protocol != draft.protocol.label());
    profile.model = model;
    profile.protocol = draft.protocol.label().to_owned();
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
        let reserve = output.max(profile.output_reserve_tokens.min(context.saturating_sub(1)));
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
    let profile = configure_profile(&draft, &service, &service_id, old_profile)?;
    let first_profile = document.models.profiles.is_empty();
    document.models.services.insert(service_id.clone(), service);
    document.models.profiles.insert(profile_id.clone(), profile);
    if first_profile || draft.make_default {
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
    reply["savedProfileId"] = json!(profile_id);
    Ok(reply)
}

pub(super) fn restore(root: &LocalDataRoot, repo: Option<&Path>, version: &str) -> Reply {
    let store = config_store(root, repo)?;
    let base = checked(&store, version)?;
    let restored = store
        .desktop_restore(&base)
        .map_err(|e| save_error(e.kind))?;
    snapshot(&store, &restored)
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
    result.map_err(|_| "probe_failed")?;
    Ok(json!({"status":"passed","profileId":id}))
}
