//! Shared MCP settings operations for local clients. Never starts a service.

use crate::app_config::ConfigFile;
use crate::config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind};
use crate::mcp_auth::{AuthorizationStatus, McpAuthVault, ReserveError};
use clew::approvals::ApprovalMode;
use clew::local_data_root::LocalDataRoot;
use clew::mcp::{
    McpOwner, McpProbeReport, McpServerConfig, McpSession, McpStdioConfig, McpTransport,
    oauth::{OAuthBinding, OAuthClient, OAuthConfig, OAuthError},
};
use clew::permissions::{EffectivePermissions, PermissionSettings};
use clew::{RepositoryBinding, TurnCancellation};
use serde::{Deserialize, Serialize};
use std::{future::Future, sync::Arc};
use url::Url;

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Snapshot {
    pub version: String,
    pub servers: Vec<ServerSummary>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerSummary {
    pub id: String,
    #[serde(skip_serializing_if = "clew::mcp::McpOwner::is_manual")]
    pub owner: clew::mcp::McpOwner,
    pub transport: &'static str,
    pub enabled: bool,
    pub enabled_tools: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denied_tools: Option<Vec<String>>,
    pub allow_resources: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub trust_read_only_hints: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub configuration_error: Option<&'static str>,
    /// Endpoint paths may be opaque or credential-bearing. An editor can keep
    /// the current destination or replace it explicitly; it does not echo it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub http_origin: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authorization: Option<AuthorizationStatus>,
}

/// Write-only endpoint fields. Replacing a destination never carries forward
/// the previous tool selection or permission to start it.
#[derive(Deserialize)]
#[serde(
    tag = "transport",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Destination {
    StreamableHttp {
        url: String,
        oauth: Option<OAuthDestination>,
    },
    Stdio {
        command: String,
        #[serde(default)]
        args: Vec<String>,
        cwd: Option<String>,
        #[serde(default)]
        env_vars: Vec<String>,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct OAuthDestination {
    pub issuer: Option<String>,
    pub client_id: Option<String>,
}

impl Destination {
    fn into_parts(self) -> (McpTransport, String) {
        match self {
            Self::StreamableHttp { url, oauth } => (
                oauth.map_or(McpTransport::StreamableHttp, |options| {
                    McpTransport::OAuthHttp(OAuthConfig {
                        issuer: options.issuer,
                        client_id: options.client_id,
                    })
                }),
                url,
            ),
            Self::Stdio {
                command,
                args,
                cwd,
                env_vars,
            } => (
                McpTransport::Stdio(McpStdioConfig {
                    managed: None,
                    command,
                    args,
                    cwd,
                    env_vars,
                    env_literals: Default::default(),
                }),
                String::new(),
            ),
        }
    }
}

#[derive(Deserialize)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub(crate) enum Edit {
    Add {
        id: String,
        destination: Destination,
    },
    Update {
        id: String,
        destination: Option<Destination>,
        enabled_tools: Option<Vec<String>>,
        denied_tools: Option<Vec<String>>,
        allow_resources: Option<bool>,
    },
    SetTrustReadOnlyHints {
        id: String,
        trusted: bool,
    },
    SetEnabled {
        id: String,
        enabled: bool,
    },
    Remove {
        id: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditError {
    Unreadable,
    InvalidConfiguration,
    InvalidEdit,
    VersionConflict,
    Busy,
    ProtectedPath,
    WriteFailed,
    AlreadyExists,
    PluginManaged,
    NotFound,
    ToolsRequired,
    StopBeforeRevoking,
    PolicyUnavailable,
    RunnerUnavailable,
    ProjectRequired,
    Authorization(OAuthError),
    AuthorizationUnsupported,
    AlreadyAuthorized,
}

impl EditError {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Unreadable => "settings_unavailable",
            Self::InvalidConfiguration => "invalid_configuration",
            Self::InvalidEdit => "invalid_mcp_edit",
            Self::VersionConflict => "version_conflict",
            Self::Busy => "busy",
            Self::ProtectedPath => "protected_path",
            Self::WriteFailed => "write_failed",
            Self::PluginManaged => "mcp_plugin_managed",
            Self::AlreadyExists => "mcp_server_exists",
            Self::NotFound => "mcp_server_not_found",
            Self::ToolsRequired => "mcp_tools_required",
            Self::StopBeforeRevoking => "mcp_stop_before_revoking",
            Self::PolicyUnavailable => "mcp_policy_unavailable",
            Self::RunnerUnavailable => "mcp_runner_unavailable",
            Self::ProjectRequired => "mcp_project_required",
            Self::AuthorizationUnsupported => "oauth_unsupported",
            Self::AlreadyAuthorized => "oauth_already_authorized",
            Self::Authorization(error) => match error {
                OAuthError::Storage => "oauth_storage",
                OAuthError::PolicyDenied => "oauth_policy_denied",
                OAuthError::BindingChanged => "version_conflict",
                OAuthError::Cancelled => "oauth_cancelled",
                OAuthError::Timeout => "oauth_timeout",
                OAuthError::NetworkProxy => "oauth_network_proxy",
                OAuthError::Required => "oauth_required",
                OAuthError::InsufficientScope => "oauth_insufficient_scope",
                OAuthError::InvalidConfiguration | OAuthError::InvalidResource => {
                    "oauth_invalid_configuration"
                }
                OAuthError::CallbackDenied => "oauth_callback_denied",
                _ => "oauth_unavailable",
            },
        }
    }
}

fn document(base: &ConfigSnapshot) -> Result<&ConfigFile, EditError> {
    base.document
        .as_ref()
        .map_err(|_| EditError::InvalidConfiguration)
}

fn view(base: &ConfigSnapshot, vault: Option<&McpAuthVault>) -> Result<Snapshot, EditError> {
    let servers = document(base)?
        .mcp
        .servers
        .iter()
        .map(|(id, entry)| {
            let binding = OAuthBinding::for_server(id, entry);
            let configuration_error = binding.as_ref().err().map(|_| "invalid_configuration");
            let http_origin = if matches!(
                entry.transport,
                McpTransport::StreamableHttp
                    | McpTransport::OAuthHttp(_)
                    | McpTransport::BearerHttp(_)
            ) {
                Url::parse(&entry.url)
                    .ok()
                    .filter(|url| matches!(url.scheme(), "https" | "http"))
                    .map(|url| url.origin().ascii_serialization())
            } else {
                None
            };
            ServerSummary {
                id: id.clone(),
                owner: entry.owner.clone(),
                transport: if matches!(entry.transport, McpTransport::GoogleWorkspace(_)) {
                    "google"
                } else {
                    entry.transport.name()
                },
                enabled: entry.enabled,
                enabled_tools: if configuration_error.is_none() {
                    entry.enabled_tools.clone()
                } else {
                    Vec::new()
                },
                denied_tools: if configuration_error.is_none() {
                    entry.denied_tools.clone()
                } else {
                    Some(Vec::new())
                },
                allow_resources: entry.allow_resources,
                trust_read_only_hints: entry.trust_read_only_hints,
                configuration_error,
                http_origin,
                authorization: binding.ok().flatten().as_ref().map(|binding| {
                    vault.map_or(AuthorizationStatus::Unavailable, |vault| {
                        vault.status(binding)
                    })
                }),
            }
        })
        .collect();
    Ok(Snapshot {
        version: base.desktop_revision(),
        servers,
    })
}

pub(crate) fn read(store: &ConfigStore) -> Result<Snapshot, EditError> {
    read_with_auth(store, None)
}

pub(crate) fn read_with_auth(
    store: &ConfigStore,
    vault: Option<&McpAuthVault>,
) -> Result<Snapshot, EditError> {
    view(
        &store.load_unobserved().map_err(|_| EditError::Unreadable)?,
        vault,
    )
}

fn load_expected(store: &ConfigStore, expected: &str) -> Result<ConfigSnapshot, EditError> {
    let base = store.load_unobserved().map_err(|_| EditError::Unreadable)?;
    if expected != base.desktop_revision() {
        return Err(EditError::VersionConflict);
    }
    Ok(base)
}

#[cfg(test)]
pub(crate) fn apply(
    store: &ConfigStore,
    expected_version: &str,
    edit: Edit,
) -> Result<Snapshot, EditError> {
    apply_with_auth(store, expected_version, edit, None)
}

pub(crate) fn apply_with_auth(
    store: &ConfigStore,
    expected_version: &str,
    edit: Edit,
    vault: Option<&McpAuthVault>,
) -> Result<Snapshot, EditError> {
    let target_id = match &edit {
        Edit::Add { id, .. }
        | Edit::Update { id, .. }
        | Edit::SetTrustReadOnlyHints { id, .. }
        | Edit::SetEnabled { id, .. }
        | Edit::Remove { id } => id.clone(),
    };
    let base = load_expected(store, expected_version)?;
    let original = document(&base)?;
    if original
        .mcp
        .servers
        .get(&target_id)
        .is_some_and(|server| server.owner != clew::mcp::McpOwner::Manual)
    {
        return Err(EditError::PluginManaged);
    }
    let pending_external = original.plugins.cleanup.values().any(|pending| {
        pending
            .external_credentials
            .iter()
            .any(|entry| entry.server_id().eq_ignore_ascii_case(&target_id))
    });
    let reserved_external = original
        .plugins
        .external
        .keys()
        .any(|id| id.eq_ignore_ascii_case(&target_id))
        || original.mcp.servers.iter().any(|(id, row)| {
            id.eq_ignore_ascii_case(&target_id)
                && matches!(row.owner, clew::mcp::McpOwner::ExternalPlugin(_))
        });
    if matches!(edit, Edit::Add { .. })
        && (pending_external
            || reserved_external
            || clew::plugins::by_server(&target_id).is_some_and(|plugin| {
                original
                    .plugins
                    .cleanup
                    .get(plugin.id)
                    .is_some_and(|pending| pending.retire_oauth)
            }))
    {
        // A retired plugin retains the per-ID vault lane until exact cleanup
        // is settled. A newly created manual record cannot share that lane.
        return Err(EditError::PluginManaged);
    }
    let mut next = original.clone();
    let servers = &mut next.mcp.servers;
    match edit {
        Edit::Add { id, destination } => {
            if servers.contains_key(&id) {
                return Err(EditError::AlreadyExists);
            }
            let (transport, url) = destination.into_parts();
            let enabled = !matches!(transport, McpTransport::Stdio(_));
            servers.insert(
                id,
                McpServerConfig {
                    plugin_headers: None,
                    owner: clew::mcp::McpOwner::Manual,
                    enabled,
                    transport,
                    url,
                    description: None,
                    enabled_tools: Vec::new(),
                    denied_tools: Some(Vec::new()),
                    allow_resources: false,
                    trust_read_only_hints: false,
                    invalid_config: None,
                },
            );
        }
        Edit::Update {
            id,
            destination,
            enabled_tools,
            denied_tools,
            allow_resources,
        } => {
            let server = servers.get_mut(&id).ok_or(EditError::NotFound)?;
            if let Some(destination) = destination {
                let (transport, url) = destination.into_parts();
                if server.transport != transport || server.url != url {
                    // A new endpoint must start without the old grant. Do
                    // not carry a resource opt-in through a replacement edit.
                    if allow_resources == Some(true) {
                        return Err(EditError::InvalidEdit);
                    }
                    server.transport = transport;
                    server.url = url;
                    server.enabled = false;
                    server.enabled_tools.clear();
                    server.denied_tools = Some(Vec::new());
                    server.allow_resources = false;
                    server.trust_read_only_hints = false;
                    server.invalid_config = None;
                }
            }
            if enabled_tools.is_some() && denied_tools.is_some() {
                return Err(EditError::InvalidEdit);
            }
            if let Some(denied_tools) = denied_tools {
                server.denied_tools = Some(denied_tools);
                server.enabled_tools.clear();
            }
            if let Some(enabled_tools) = enabled_tools {
                server.denied_tools = None;
                server.enabled_tools = enabled_tools;
            }
            if let Some(allow) = allow_resources {
                server.allow_resources = allow;
            }
            if server.enabled
                && server.enabled_tools.is_empty()
                && server.denied_tools.is_none()
                && !server.allow_resources
            {
                return Err(EditError::StopBeforeRevoking);
            }
        }
        Edit::SetTrustReadOnlyHints { id, trusted } => {
            servers
                .get_mut(&id)
                .ok_or(EditError::NotFound)?
                .trust_read_only_hints = trusted;
        }
        Edit::SetEnabled { id, enabled } => {
            let server = servers.get_mut(&id).ok_or(EditError::NotFound)?;
            if enabled
                && server.enabled_tools.is_empty()
                && server.denied_tools.is_none()
                && !server.allow_resources
            {
                return Err(EditError::ToolsRequired);
            }
            server.enabled = enabled;
        }
        Edit::Remove { id } => {
            servers.remove(&id).ok_or(EditError::NotFound)?;
        }
    }
    if next.mcp == original.mcp {
        return view(&base, vault);
    }
    // Reset only the affected authorization when the destination/issuer/client
    // binding changes. Tool selection, enabled state, and other settings do not
    // change the registration. Validate before taking this fail-closed fence.
    let binding = |doc: &ConfigFile| {
        doc.mcp
            .servers
            .get(&target_id)
            .map(|entry| OAuthBinding::for_server(&target_id, entry))
            .transpose()
            .map(Option::flatten)
            .map_err(EditError::Authorization)
    };
    let changed =
        binding(original).unwrap_or(None) != binding(&next).map_err(|_| EditError::InvalidEdit)?;
    let grant_scope = match (changed, vault) {
        (true, Some(vault)) if McpAuthVault::supported() => Some(
            vault
                .prepare_destination(&target_id, expected_version)
                .map_err(EditError::Authorization)?,
        ),
        _ => None,
    };
    // ConfigStore checks actual previous bytes under its own writer lock.
    let saved = store.save(&base, &next);
    if let Some(grant_scope) = grant_scope {
        // A normal version loss (including unrelated edits) leaves the old
        // usable grant intact if the saved service binding still matches.
        let changed = saved.is_ok()
            || store
                .load_unobserved()
                .ok()
                .and_then(|snapshot| snapshot.document.ok())
                .and_then(|doc| binding(&doc).ok())
                .is_none_or(|actual| Some(actual) != binding(original).ok());
        grant_scope
            .finish(changed)
            .map_err(EditError::Authorization)?;
    }
    let saved = saved.map_err(|error| match error.kind {
        ConfigStoreErrorKind::Unreadable => EditError::Unreadable,
        ConfigStoreErrorKind::InvalidConfiguration => EditError::InvalidEdit,
        ConfigStoreErrorKind::VersionConflict => EditError::VersionConflict,
        ConfigStoreErrorKind::Busy => EditError::Busy,
        ConfigStoreErrorKind::WriteProtected => EditError::ProtectedPath,
        _ => EditError::WriteFailed,
    })?;
    view(&saved, vault)
}

/// Explicit user diagnostics for a saved definition, never for a draft. The
/// kernel owns bounded discovery and transport cleanup. No tool is invoked.
pub(crate) async fn check(
    store: &ConfigStore,
    expected_version: &str,
    id: &str,
    repository: Option<&RepositoryBinding>,
    data_root: Option<&LocalDataRoot>,
    cancellation: &TurnCancellation,
) -> Result<McpProbeReport, EditError> {
    let base = load_expected(store, expected_version)?;
    let document = document(&base)?;
    let saved = document.mcp.servers.get(id).ok_or(EditError::NotFound)?;
    let effective;
    let saved = if saved.owner.is_manual() {
        saved
    } else {
        effective = crate::plugin_management::effective_mcp(document, data_root);
        effective.servers.get(id).ok_or(EditError::PluginManaged)?
    };
    // A saved HTTP definition owns no working directory and never borrows the
    // shell sandbox. Local launchers still require the exact project scope.
    let permissions = match saved.transport {
        McpTransport::Stdio(_) | McpTransport::GoogleWorkspace(_) => Some(restricted_scope(
            store,
            &document.permissions,
            repository.ok_or(EditError::ProjectRequired)?,
            data_root,
        )?),
        _ => None,
    };
    let vault = data_root.map(|root| {
        Arc::new(McpAuthVault::system(root, store)) as Arc<dyn clew::mcp::oauth::OAuthAuthContext>
    });
    let report = match vault {
        Some(vault) => {
            McpSession::probe_saved_with_auth(id, saved, permissions.as_ref(), vault, cancellation)
                .await
        }
        None => McpSession::probe_saved(id, saved, permissions.as_ref(), cancellation).await,
    };
    // A check is not authoritative for a replacement config written meanwhile.
    load_expected(store, expected_version)?;
    Ok(report)
}

/// Explicit discovery uses the saved, revalidated external package's exact
/// service. Lack of an approved tool is not a reason to publish a runtime
/// endpoint; this temporary transport can only initialize and list schemas.
pub(crate) async fn check_external(
    store: &ConfigStore,
    expected: &str,
    plugin_id: &str,
    id: &str,
    root: &LocalDataRoot,
    cancellation: &TurnCancellation,
) -> Result<McpProbeReport, EditError> {
    check_external_binding(store, expected, plugin_id, id, root, cancellation)
        .await
        .map(|(report, _)| report)
}

pub(crate) async fn check_external_binding(
    store: &ConfigStore,
    expected: &str,
    plugin_id: &str,
    id: &str,
    root: &LocalDataRoot,
    cancellation: &TurnCancellation,
) -> Result<(McpProbeReport, Option<McpStdioConfig>), EditError> {
    let base = load_expected(store, expected)?;
    let doc = document(&base)?;
    let saved = crate::plugin_management::external_probe_candidate(doc, root, plugin_id, id)
        .ok_or(EditError::PluginManaged)?;
    let vault = Arc::new(McpAuthVault::system(root, store).for_external_probe(id, expected));
    let permissions = if matches!(saved.transport, McpTransport::Stdio(_)) {
        let repo = RepositoryBinding::new(store.repository().ok_or(EditError::ProjectRequired)?)
            .map_err(|_| EditError::ProjectRequired)?;
        Some(restricted_scope(
            store,
            &doc.permissions,
            &repo,
            Some(root),
        )?)
    } else {
        None
    };
    let mut launch = saved.clone();
    if let McpTransport::Stdio(config) = &saved.transport {
        if config.managed.is_none() {
            let wanted = &doc.plugins.external[plugin_id];
            let package_root = clew::plugins::external_directory(root, plugin_id, &wanted.digest);
            let config = clew::mcp::resolve_managed_stdio(config, &package_root).map_err(
                |error| match error {
                    clew::mcp::McpError::RunnerUnavailable => EditError::RunnerUnavailable,
                    _ => EditError::PolicyUnavailable,
                },
            )?;
            launch.transport = McpTransport::Stdio(config);
        }
    }
    let report =
        McpSession::probe_saved_with_auth(id, &launch, permissions.as_ref(), vault, cancellation)
            .await;

    let current = load_expected(store, expected)?;
    if crate::plugin_management::external_probe_candidate(document(&current)?, root, plugin_id, id)
        != Some(saved)
    {
        return Err(EditError::VersionConflict);
    }
    let binding = match launch.transport {
        McpTransport::Stdio(config) => Some(config),
        _ => None,
    };
    Ok((report, binding))
}

pub(crate) fn check_external_oauth_claim(
    store: &ConfigStore,
    root: &LocalDataRoot,
    expected: &str,
    plugin_id: &str,
    id: &str,
) -> Result<(), EditError> {
    let base = load_expected(store, expected)?;
    let saved =
        crate::plugin_management::external_mcp_authority(document(&base)?, root, plugin_id, id)
            .ok_or(EditError::PluginManaged)?;
    if !matches!(saved.transport, McpTransport::OAuthHttp(_)) {
        return Err(EditError::PluginManaged);
    }
    Ok(())
}

pub(crate) fn restricted_scope(
    store: &ConfigStore,
    settings: &PermissionSettings,
    repository: &RepositoryBinding,
    data_root: Option<&LocalDataRoot>,
) -> Result<EffectivePermissions, EditError> {
    if store.path().starts_with(repository.root()) || store.ensure_writable().is_err() {
        return Err(EditError::ProtectedPath);
    }
    let mut protected = store.command_protected_paths();
    protected.push(crate::siwc_management::accounts_root(store.path()));
    if let Some(root) = data_root {
        protected.push(root.path().to_path_buf());
    }
    let executable = std::env::current_exe().map_err(|_| EditError::PolicyUnavailable)?;
    protected.push(
        executable
            .parent()
            .ok_or(EditError::PolicyUnavailable)?
            .to_path_buf(),
    );
    let mut settings = settings.clone();
    // Like SessionFactory::session_policy, use the restricted ceiling, not the
    // user's default interactive approval mode as a grant of unrestricted OS access.
    settings.mode = ApprovalMode::Ask;
    settings
        .resolve(repository.root(), &protected)
        .map_err(|_| EditError::PolicyUnavailable)
}

fn saved_oauth(document: &ConfigFile, id: &str) -> Result<OAuthBinding, EditError> {
    let server = document.mcp.servers.get(id).ok_or(EditError::NotFound)?;
    OAuthBinding::for_server(id, server)
        .map_err(EditError::Authorization)?
        .ok_or(EditError::Authorization(OAuthError::InvalidConfiguration))
}

pub(crate) async fn login<F, Fut>(
    store: &ConfigStore,
    expected: &str,
    id: &str,
    root: &LocalDataRoot,
    cancel: &TurnCancellation,
    launch: F,
) -> Result<Snapshot, EditError>
where
    F: FnOnce(String) -> Fut,
    Fut: Future<Output = Result<(), OAuthError>>,
{
    if !McpAuthVault::supported() {
        return Err(EditError::AuthorizationUnsupported);
    }
    let setup_store = store.clone();
    let setup_root = root.clone();
    let setup_expected = expected.to_owned();
    let setup_id = id.to_owned();
    let setup_cancel = cancel.clone();
    let (vault, ticket, binding, owner) = tokio::task::spawn_blocking(move || {
        let snapshot = load_expected(&setup_store, &setup_expected)?;
        let doc = document(&snapshot)?;
        let binding = saved_oauth(doc, &setup_id)?;
        let owner = doc.mcp.servers[&setup_id].owner.clone();
        match &owner {
            McpOwner::Manual => {}
            McpOwner::Plugin(_) => {
                if !crate::plugin_management::effective_mcp(doc, Some(&setup_root))
                    .servers
                    .contains_key(&setup_id)
                {
                    return Err(EditError::PluginManaged);
                }
            }
            McpOwner::ExternalPlugin(plugin) => {
                check_external_oauth_claim(
                    &setup_store,
                    &setup_root,
                    &setup_expected,
                    plugin,
                    &setup_id,
                )?;
            }
        }
        setup_store
            .ensure_writable()
            .map_err(|_| EditError::ProtectedPath)?;
        if setup_cancel.is_cancelled() {
            return Err(EditError::Authorization(OAuthError::Cancelled));
        }
        let vault = McpAuthVault::system(&setup_root, &setup_store);
        let vault = if matches!(owner, McpOwner::ExternalPlugin(_)) {
            vault.for_external_probe(&setup_id, &setup_expected)
        } else {
            vault
        };
        let ticket =
            vault
                .reserve(binding.clone(), &setup_expected)
                .map_err(|error| match error {
                    ReserveError::AlreadyAuthorized => EditError::AlreadyAuthorized,
                    ReserveError::OAuth(error) => EditError::Authorization(error),
                })?;
        Ok((vault, Arc::new(ticket), binding, owner))
    })
    .await
    .map_err(|_| EditError::Authorization(OAuthError::Storage))??;
    let outcome = async {
        let client = OAuthClient::for_binding(&binding, &owner)?;
        let attempt = client.begin_login(binding, cancel).await?;
        if cancel.is_cancelled() {
            return Err(OAuthError::Cancelled);
        }
        let check_vault = vault.clone();
        let check_ticket = ticket.clone();
        tokio::task::spawn_blocking(move || check_vault.login_current(&check_ticket))
            .await
            .map_err(|_| OAuthError::Storage)??;
        launch(attempt.authorization_url().into()).await?;
        let candidate = attempt.complete(cancel).await?;
        let install_vault = vault.clone();
        let install_ticket = ticket.clone();
        let install_cancel = cancel.clone();
        tokio::task::spawn_blocking(move || {
            install_vault.install(&install_ticket, candidate, &install_cancel)
        })
        .await
        .map_err(|_| OAuthError::Storage)?
    }
    .await;
    if let Err(error) = outcome {
        let _ = tokio::task::spawn_blocking(move || vault.abandon(&ticket)).await;
        return Err(EditError::Authorization(error));
    }
    let current_store = store.clone();
    tokio::task::spawn_blocking(move || {
        let current = current_store
            .load_unobserved()
            .map_err(|_| EditError::Unreadable)?;
        view(&current, Some(&vault))
    })
    .await
    .map_err(|_| EditError::Authorization(OAuthError::Storage))?
}

pub(crate) fn logout(
    store: &ConfigStore,
    expected: &str,
    id: &str,
    root: &LocalDataRoot,
) -> Result<Snapshot, EditError> {
    if !McpAuthVault::supported() {
        return Err(EditError::AuthorizationUnsupported);
    }
    let snapshot = load_expected(store, expected)?;
    let binding = saved_oauth(document(&snapshot)?, id)?;
    store
        .ensure_writable()
        .map_err(|_| EditError::ProtectedPath)?;
    let vault = McpAuthVault::system(root, store);
    vault
        .logout(&binding, expected)
        .map_err(EditError::Authorization)?;
    view(&load_expected(store, expected)?, Some(&vault))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        path::PathBuf,
        sync::atomic::{AtomicU64, Ordering},
    };

    const SECRET_PATH: &str = "opaque-endpoint-segment";
    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn test_store() -> (Fixture, ConfigStore) {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "cba-mcp-settings-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let fixture = Fixture(root);
        let store = ConfigStore::new(fixture.0.join("config.json"), None).unwrap();
        (fixture, store)
    }

    fn add(id: &str) -> Edit {
        Edit::Add {
            id: id.into(),
            destination: Destination::StreamableHttp {
                url: format!("https://example.test:8443/mcp/{SECRET_PATH}"),
                oauth: None,
            },
        }
    }

    #[test]
    fn missing_settings_inventory_never_creates_the_file_or_lock() {
        let (root, store) = test_store();
        let snapshot = read(&store).unwrap();
        assert_eq!(snapshot.version, "missing");
        assert!(snapshot.servers.is_empty());
        assert_eq!(fs::read_dir(&root.0).unwrap().count(), 0);
    }

    #[test]
    fn inventory_projects_only_configuration_and_update_can_keep_a_private_endpoint() {
        let (_root, store) = test_store();
        let initial = apply(&store, "missing", add("sample")).unwrap();
        let json = serde_json::to_value(&initial).unwrap();
        assert_eq!(
            json["servers"],
            serde_json::json!([{
                "id": "sample", "enabled": true, "transport": "streamable_http",
                "enabledTools": [], "deniedTools": [], "allowResources":false, "httpOrigin": "https://example.test:8443"
            }]),
        );
        assert!(!json.to_string().contains(SECRET_PATH));
        let updated = apply(
            &store,
            &initial.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: Some(vec!["read-summary".into()]),
                denied_tools: None,
                allow_resources: None,
            },
        )
        .unwrap();
        assert_eq!(updated.servers[0].enabled_tools, ["read-summary"]);
        let actual = store.load_unobserved().unwrap().document.unwrap();
        assert!(actual.mcp.servers["sample"].url.ends_with(SECRET_PATH));
    }

    #[test]
    fn mutations_are_exact_and_invalid_edits_do_not_replace_the_original() {
        let (_root, store) = test_store();
        let first = apply(&store, "missing", add("sample")).unwrap();
        let original = fs::read(store.path()).unwrap();
        assert_eq!(
            apply(&store, &first.version, add("sample")),
            Err(EditError::AlreadyExists)
        );
        assert_eq!(
            apply(
                &store,
                &first.version,
                Edit::Update {
                    id: "sample".into(),
                    destination: Some(Destination::StreamableHttp {
                        url: "https://example.test/mcp?unsafe=secret".into(),
                        oauth: None,
                    }),
                    enabled_tools: None,
                    denied_tools: None,
                    allow_resources: None,
                },
            ),
            Err(EditError::InvalidEdit),
        );
        assert_eq!(fs::read(store.path()).unwrap(), original);
        let selected = apply(
            &store,
            &first.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: Some(vec!["read-report".into()]),
                denied_tools: None,
                allow_resources: None,
            },
        )
        .unwrap();
        let ready = apply(
            &store,
            &selected.version,
            Edit::SetEnabled {
                id: "sample".into(),
                enabled: true,
            },
        )
        .unwrap();
        assert!(ready.servers[0].enabled);
        let removed = apply(
            &store,
            &ready.version,
            Edit::Remove {
                id: "sample".into(),
            },
        )
        .unwrap();
        assert_eq!(
            apply(
                &store,
                &removed.version,
                Edit::Remove {
                    id: "sample".into()
                }
            ),
            Err(EditError::NotFound),
        );
        assert!(read(&store).unwrap().servers.is_empty());
    }

    #[test]
    fn manual_registration_enables_discovery_without_selecting_tool_names() {
        let (_root, store) = test_store();
        let initial = apply(&store, "missing", add("sample")).unwrap();
        assert!(initial.servers[0].enabled);
        assert_eq!(initial.servers[0].denied_tools.as_deref(), Some(&[][..]));
        let enabled = apply(
            &store,
            &initial.version,
            Edit::SetEnabled {
                id: "sample".into(),
                enabled: true,
            },
        )
        .unwrap();
        assert!(enabled.servers[0].enabled);
        let excluded: Vec<_> = (0..80).map(|i| format!("tool_{i}")).collect();
        let saved = apply(
            &store,
            &enabled.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: None,
                denied_tools: Some(excluded.clone()),
                allow_resources: None,
            },
        )
        .unwrap();
        assert_eq!(saved.servers[0].denied_tools, Some(excluded));
        assert_eq!(read(&store).unwrap(), saved);
    }

    #[test]
    fn replacing_destination_clears_old_selection_and_disables_the_entry() {
        let (_root, store) = test_store();
        let first = apply(&store, "missing", add("sample")).unwrap();
        let selected = apply(
            &store,
            &first.version,
            Edit::Update {
                id: "sample".into(),
                destination: None,
                enabled_tools: Some(vec!["read-report".into()]),
                denied_tools: None,
                allow_resources: None,
            },
        )
        .unwrap();
        let enabled = apply(
            &store,
            &selected.version,
            Edit::SetEnabled {
                id: "sample".into(),
                enabled: true,
            },
        )
        .unwrap();
        let replaced = apply(
            &store,
            &enabled.version,
            Edit::Update {
                id: "sample".into(),
                destination: Some(Destination::StreamableHttp {
                    url: "https://other.example.test/secret-path".into(),
                    oauth: None,
                }),
                enabled_tools: None,
                denied_tools: None,
                allow_resources: None,
            },
        )
        .unwrap();
        assert!(!replaced.servers[0].enabled);
        assert!(replaced.servers[0].enabled_tools.is_empty());
        assert_eq!(
            replaced.servers[0].http_origin.as_deref(),
            Some("https://other.example.test")
        );
    }

    #[test]
    fn stdio_inventory_does_not_project_launch_or_environment_fields() {
        let (_root, store) = test_store();
        let launch = if cfg!(windows) {
            r"C:\cba-fixture\private-program.exe"
        } else {
            "/cba-fixture/private-program"
        };
        let added = apply(
            &store,
            "missing",
            Edit::Add {
                id: "native".into(),
                destination: Destination::Stdio {
                    command: launch.into(),
                    args: vec!["private-fixture-arg".into()],
                    cwd: Some("private-fixture-dir".into()),
                    env_vars: vec!["PRIVATE_FIXTURE_ENV".into()],
                },
            },
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(&added).unwrap()["servers"],
            serde_json::json!([{
                "id": "native", "transport": "stdio", "enabled": false, "enabledTools": [], "deniedTools": [], "allowResources":false
            }])
        );
        let doc = store.load_unobserved().unwrap().document.unwrap();
        let McpTransport::Stdio(launch_spec) = &doc.mcp.servers["native"].transport else {
            panic!("expected stored stdio spec");
        };
        assert_eq!(launch_spec.command, launch);
        assert_eq!(launch_spec.args, ["private-fixture-arg"]);
        assert_eq!(launch_spec.env_vars, ["PRIVATE_FIXTURE_ENV"]);
    }

    #[tokio::test]
    async fn diagnostic_requires_a_saved_definition_at_the_expected_revision() {
        let (root, store) = test_store();
        let workspace = root.0.join("workspace");
        fs::create_dir(&workspace).unwrap();
        let repository = RepositoryBinding::new(workspace).unwrap();
        let cancel = TurnCancellation::new();
        assert!(matches!(
            check(
                &store,
                "old-version",
                "missing",
                Some(&repository),
                None,
                &cancel
            )
            .await,
            Err(EditError::VersionConflict)
        ));
        assert!(matches!(
            check(
                &store,
                "missing",
                "missing",
                Some(&repository),
                None,
                &cancel
            )
            .await,
            Err(EditError::NotFound)
        ));
        assert!(!store.path().exists());
    }

    #[test]
    fn stale_revision_cannot_clobber_a_separate_settings_writer() {
        let (_root, store) = test_store();
        let first = apply(&store, "missing", add("sample")).unwrap();
        let other_client = ConfigStore::new(store.path(), None).unwrap();
        let base = other_client.load_unobserved().unwrap();
        let mut changed = document(&base).unwrap().clone();
        changed.permissions.mode = ApprovalMode::Auto;
        let newest = other_client.save(&base, &changed).unwrap();
        assert_eq!(
            apply(&store, &first.version, add("second")),
            Err(EditError::VersionConflict),
        );
        let saved = apply(&store, &newest.desktop_revision(), add("second")).unwrap();
        assert_eq!(saved.servers.len(), 2);
        let actual = store.load_unobserved().unwrap().document.unwrap();
        assert_eq!(actual.permissions.mode, ApprovalMode::Auto);
    }
    #[test]
    fn bad_server_is_a_visible_row_not_a_global_settings_failure() {
        let (_root, store) = test_store();
        let json = serde_json::json!({"mcp":{"servers":{
            "broken":{"transport":"streamable_http","url":"not-a-url","enabled":true},
            "healthy":{"transport":"streamable_http","url":"https://example.test/mcp","enabled":true}
        }}});
        fs::write(store.path(), serde_json::to_vec(&json).unwrap()).unwrap();
        let listing = read(&store).unwrap();
        assert_eq!(listing.servers.len(), 2);
        assert_eq!(
            listing.servers[0].configuration_error,
            Some("invalid_configuration")
        );
        assert_eq!(listing.servers[1].configuration_error, None);
        assert_eq!(
            listing.servers[1].http_origin.as_deref(),
            Some("https://example.test")
        );
    }

    #[test]
    fn malformed_plugin_rows_keep_ownership_at_manual_management_entry() {
        let (_root, store) = test_store();
        let original = serde_json::json!({"mcp":{"servers":{
            "github":{"transport":"streamable_http","url":false,"owner":"plugin:github"},
            "external":{"transport":"streamable_http","url":false,"owner":"external-plugin:fixture"},
            "healthy":{"transport":"streamable_http","url":"https://example.test/mcp","enabled":true}
        }}});
        fs::write(store.path(), serde_json::to_vec(&original).unwrap()).unwrap();
        let bytes = fs::read(store.path()).unwrap();
        let snapshot = read(&store).unwrap();
        assert_eq!(snapshot.servers.len(), 3);
        for id in ["github", "external"] {
            for edit in [
                Edit::Remove { id: id.into() },
                Edit::SetEnabled {
                    id: id.into(),
                    enabled: true,
                },
                Edit::Update {
                    id: id.into(),
                    destination: Some(Destination::StreamableHttp {
                        url: "https://replacement.example/mcp".into(),
                        oauth: None,
                    }),
                    enabled_tools: None,
                    denied_tools: None,
                    allow_resources: None,
                },
            ] {
                assert_eq!(
                    apply(&store, &snapshot.version, edit),
                    Err(EditError::PluginManaged)
                );
                assert_eq!(fs::read(store.path()).unwrap(), bytes);
            }
        }
        let next = apply(
            &store,
            &snapshot.version,
            Edit::SetEnabled {
                id: "healthy".into(),
                enabled: false,
            },
        )
        .unwrap();
        assert!(
            !next
                .servers
                .iter()
                .find(|row| row.id == "healthy")
                .unwrap()
                .enabled
        );
        let saved: serde_json::Value =
            serde_json::from_slice(&fs::read(store.path()).unwrap()).unwrap();
        for id in ["github", "external"] {
            assert_eq!(saved["mcp"]["servers"][id], original["mcp"]["servers"][id]);
        }
    }

    #[test]
    fn manual_read_only_trust_is_explicit_and_reset_on_destination_replace() {
        let (_root, store) = test_store();
        let initial = apply(&store, "missing", add("manual")).unwrap();
        assert!(!initial.servers[0].trust_read_only_hints);
        let trusted = apply(
            &store,
            &initial.version,
            Edit::SetTrustReadOnlyHints {
                id: "manual".into(),
                trusted: true,
            },
        )
        .unwrap();
        assert!(trusted.servers[0].trust_read_only_hints);
        let replaced = apply(
            &store,
            &trusted.version,
            Edit::Update {
                id: "manual".into(),
                destination: Some(Destination::StreamableHttp {
                    url: "https://replacement.example/mcp".into(),
                    oauth: None,
                }),
                enabled_tools: None,
                denied_tools: None,
                allow_resources: None,
            },
        )
        .unwrap();
        assert!(!replaced.servers[0].trust_read_only_hints);
    }
}
