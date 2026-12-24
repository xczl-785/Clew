//! Catalog-owned desired state, local package lifecycle, and runtime MCP projection.
use crate::{
    app_config::ConfigFile,
    config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind},
    github_device,
    guided_workspace::{self, State as GuidedState},
    mcp_auth::{AuthorizationStatus, McpAuthVault},
};
use clew::{
    RepositoryBinding, TurnCancellation,
    local_data_root::LocalDataRoot,
    mcp::{
        McpConfig, McpOwner, McpProbeStatus, McpServerConfig, McpServiceDirectoryEntry,
        McpTransport,
        oauth::{OAuthBinding, OAuthConfig},
    },
    plugins::{self, AuthKind, Builtin, PluginInstall, PluginOptions, SettingsKind},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

pub(crate) mod catalog;
mod external;
mod portable;
pub(crate) use external::{
    AuthAction as ExternalAuthAction, authority as external_mcp_authority,
    edit_auth as external_edit_auth, install as external_install, preview as external_preview,
    probe as external_probe, registry as external_registry, set_tools as external_set_tools,
    update_status as external_update_status,
};
pub(crate) use portable::{
    apply as portable_apply, export as portable_export, preview as portable_preview,
};

type Reply = Result<Value, &'static str>;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Action {
    Install,
    Enable,
    Disable,
    Uninstall,
    CredentialSave,
    CredentialClear,
    SetOptions,
    OAuthDisconnect,
}

fn load(store: &ConfigStore, expected: Option<&str>) -> Result<ConfigSnapshot, &'static str> {
    let snap = store
        .load_unobserved()
        .map_err(|_| "settings_unavailable")?;
    if expected.is_some_and(|version| version != snap.desktop_revision()) {
        return Err("version_conflict");
    }
    Ok(snap)
}
fn document(snap: &ConfigSnapshot) -> Result<&ConfigFile, &'static str> {
    snap.document.as_ref().map_err(|_| "invalid_configuration")
}
fn save(
    store: &ConfigStore,
    base: &ConfigSnapshot,
    next: &ConfigFile,
) -> Result<ConfigSnapshot, &'static str> {
    store.save(base, next).map_err(|error| match error.kind {
        ConfigStoreErrorKind::VersionConflict => "version_conflict",
        ConfigStoreErrorKind::Busy => "busy",
        ConfigStoreErrorKind::WriteProtected => "protected_path",
        ConfigStoreErrorKind::InvalidConfiguration => "invalid_configuration",
        _ => "write_failed",
    })
}
fn owned(plugin: &Builtin, row: &McpServerConfig) -> bool {
    matches!(&row.owner,McpOwner::Plugin(id) if id==plugin.id)
}
fn owned_mcp<'a>(doc: &'a ConfigFile, plugin: &Builtin) -> Option<&'a McpServerConfig> {
    doc.mcp
        .servers
        .get(plugin.server)
        .filter(|row| owned(plugin, row))
}
fn bearer(row: &McpServerConfig) -> Option<&str> {
    match &row.transport {
        McpTransport::BearerHttp(reference) => Some(reference),
        _ => None,
    }
}
// Keep the raw reference for cleanup even when it cannot authenticate this plugin.
fn active_bearer<'a>(plugin: &Builtin, row: &'a McpServerConfig) -> Option<&'a str> {
    bearer(row).filter(|reference| {
        plugin.auth != AuthKind::GithubDevice || crate::mcp_auth::is_github_device(reference)
    })
}
fn default_transport(plugin: &Builtin) -> Option<McpTransport> {
    match plugin.auth {
        AuthKind::Oauth => Some(McpTransport::OAuthHttp(OAuthConfig::default())),
        AuthKind::GuidedCli => None, // The managed row is created only after explicit readiness checks.
        _ => Some(McpTransport::StreamableHttp),
    }
}
fn server(plugin: &Builtin, wanted: &PluginInstall, transport: McpTransport) -> McpServerConfig {
    let enabled_tools = match &transport {
        McpTransport::GuidedLocalCli(receipt) => plugin.tools_with_workspace_write(
            &wanted.options,
            receipt.can_drive_write == Some(true),
            receipt.can_gmail_write == Some(true),
        ),
        _ => plugin.tools(&wanted.options),
    };
    McpServerConfig {
        owner: McpOwner::Plugin(plugin.id.into()),
        enabled: wanted.enabled
            && (plugin.auth != AuthKind::GithubDevice
                || matches!(transport, McpTransport::BearerHttp(_))),
        transport,
        url: plugin.endpoint.into(),
        description: None,
        enabled_tools,
        denied_tools: None,
        allow_resources: false,
        plugin_headers: plugin.headers(&wanted.options),
    }
}
fn valid_transport(plugin: &Builtin, transport: &McpTransport) -> bool {
    match plugin.auth {
        AuthKind::Oauth => default_transport(plugin).as_ref() == Some(transport),
        AuthKind::GuidedCli => matches!(transport, McpTransport::GuidedLocalCli(_)),
        _ => matches!(
            transport,
            McpTransport::BearerHttp(_) | McpTransport::StreamableHttp
        ),
    }
}
fn project(doc: &mut ConfigFile, plugin: &Builtin, transport: Option<McpTransport>) {
    let Some(wanted) = doc.plugins.installed.get(plugin.id) else {
        return;
    };
    let current = doc.mcp.servers.get(plugin.server);
    if current.is_some_and(|row| !owned(plugin, row)) {
        return;
    }
    let transport = transport
        .or_else(|| {
            current
                .filter(|r| valid_transport(plugin, &r.transport))
                .map(|r| r.transport.clone())
        })
        .or_else(|| default_transport(plugin));
    if let Some(transport) = transport {
        doc.mcp
            .servers
            .insert(plugin.server.into(), server(plugin, wanted, transport));
    }
}
fn checked_projection(
    doc: &ConfigFile,
    plugin: &Builtin,
    row: &McpServerConfig,
) -> Option<McpServerConfig> {
    let wanted = doc.plugins.installed.get(plugin.id)?;
    if !owned(plugin, row)
        || !plugin.options_valid(&wanted.options)
        || !valid_transport(plugin, &row.transport)
    {
        return None;
    }
    let expected = server(plugin, wanted, row.transport.clone());
    if *row == expected {
        return Some(expected);
    }
    // Older installs omitted get_me entirely or when Repositories was off.
    if matches!(plugin.settings, SettingsKind::GitHub) {
        let mut prior = expected.clone();
        prior.enabled_tools.retain(|name| name != "get_me");
        if *row == prior {
            return Some(expected);
        }
    }
    None
}
fn valid_projection(doc: &ConfigFile, plugin: &Builtin, row: &McpServerConfig) -> bool {
    checked_projection(doc, plugin, row).is_some()
}
fn guided_receipt(row: &McpServerConfig) -> Option<&clew::mcp::McpGuidedCliReceipt> {
    match &row.transport {
        McpTransport::GuidedLocalCli(receipt) => Some(receipt),
        _ => None,
    }
}
pub(crate) fn effective_mcp(doc: &ConfigFile, root: Option<&LocalDataRoot>) -> McpConfig {
    let mut out = doc.mcp.clone();
    out.servers.retain(|id, row| {
        row.owner == McpOwner::Manual
            || plugins::by_server(id).is_some_and(|plugin| {
                if !row.enabled
                    || (plugin.auth == AuthKind::GithubDevice
                        && active_bearer(plugin, row).is_none())
                    || guided_receipt(row).is_some_and(|r| !r.auth_current())
                    || root.is_some_and(|root| !plugin.mcp_present(root))
                {
                    return false;
                }
                let Some(current) = checked_projection(doc, plugin, row) else {
                    return false;
                };
                *row = current;
                true
            })
    });
    if let Some(root) = root {
        external::admit(doc, root, &mut out);
    }
    out
}
/// Display-only authorization facts for installed, enabled MCP selections.
pub(crate) fn mcp_directory_hints(
    doc: &ConfigFile,
    root: &LocalDataRoot,
    vault: &McpAuthVault,
) -> Vec<McpServiceDirectoryEntry> {
    directory_hints(doc, root, vault)
}

fn oauth_requires_sign_in(id: &str, row: &McpServerConfig, vault: &impl PluginCredentials) -> bool {
    OAuthBinding::for_server(id, row)
        .ok()
        .flatten()
        .is_some_and(|binding| {
            matches!(
                vault.status(&binding),
                AuthorizationStatus::SignedOut | AuthorizationStatus::ReauthorizationRequired
            )
        })
}

fn directory_hints(
    doc: &ConfigFile,
    root: &LocalDataRoot,
    vault: &impl PluginCredentials,
) -> Vec<McpServiceDirectoryEntry> {
    let mut hints: Vec<_> = plugins::CATALOG
        .iter()
        .filter_map(|plugin| {
            let install = doc.plugins.installed.get(plugin.id)?;
            if !install.enabled || !plugin.mcp_present(root) {
                return None;
            }
            let row = checked_projection(doc, plugin, owned_mcp(doc, plugin)?)?;
            if row.enabled_tools.is_empty() {
                return None;
            }
            let needs_sign_in = match plugin.auth {
                AuthKind::GithubDevice => active_bearer(plugin, &row)
                    .is_none_or(|reference| vault.bearer_rejected(plugin, reference)),
                AuthKind::Oauth => oauth_requires_sign_in(plugin.server, &row, vault),
                AuthKind::GuidedCli => {
                    guided_receipt(&row).is_some_and(|receipt| !receipt.auth_current())
                }
                AuthKind::OptionalKey => false,
            };
            if !needs_sign_in {
                return None;
            }
            McpServiceDirectoryEntry::authentication_required(
                plugin.server,
                row.enabled_tools.len(),
                row.plugin_headers.as_ref(),
            )
            .map(|entry| {
                entry.with_description(clew::mcp::normalize_service_description(plugin.description))
            })
        })
        .collect();
    hints.extend(doc.mcp.servers.iter().filter_map(|(id, row)| {
        let McpOwner::ExternalPlugin(plugin) = &row.owner else {
            return None;
        };
        if !row.enabled
            || (row.enabled_tools.is_empty() && row.denied_tools.is_none())
            || !matches!(row.transport, McpTransport::OAuthHttp(_))
        {
            return None;
        }
        let row = external::authority(doc, root, plugin, id)?;
        if !oauth_requires_sign_in(id, row, vault) {
            return None;
        }
        let description = row.description.clone().or_else(|| {
            doc.plugins
                .external
                .get(plugin)
                .and_then(|install| install.package(root, plugin))
                .and_then(|package| package.description)
                .as_deref()
                .and_then(clew::mcp::normalize_service_description)
        });
        McpServiceDirectoryEntry::authentication_required(id, row.enabled_tools.len(), None)
            .map(|entry| entry.with_description(description))
    }));
    hints
}

fn options_view(plugin: &Builtin, options: &PluginOptions) -> Vec<Value> {
    let mut out = Vec::new();
    if matches!(
        plugin.settings,
        SettingsKind::ReadOnly | SettingsKind::GitHub
    ) {
        out.push(
            json!({"id":"readonly","label":"Read-only mode","labelZh":"只读模式",
            "description":"Keep this on to only read. Turn it off to allow editing.",
            "descriptionZh":"打开时只能查看。关闭后，Agent 可以使用编辑工具。",
            "kind":"toggle","value":options.readonly.unwrap_or(true)}),
        );
    }
    if matches!(plugin.settings, SettingsKind::GitHub) {
        out.push(
            json!({"id":"toolsets","label":"Tool categories","labelZh":"可用类别",
            "kind":"multiSelect","value":plugin.toolsets(options),"choices":[
                {"id":"repos","label":"Repositories","labelZh":"仓库"},
                {"id":"issues","label":"Issues","labelZh":"Issue"},
                {"id":"pull_requests","label":"Pull requests","labelZh":"PR"}
            ]}),
        );
    }
    if matches!(plugin.settings, SettingsKind::WorkspaceServices) {
        out.push(
            json!({"id":"drive","label":"Google Drive","labelZh":"Google Drive",
            "description":"Allow searching files and reading their contents.",
            "descriptionZh":"允许搜索文件并读取内容。",
            "kind":"toggle","value":options.drive_enabled()}),
        );
        out.push(json!({"id":"gmail","label":"Gmail","labelZh":"Gmail",
            "description":"Allow searching threads and reading messages.",
            "descriptionZh":"允许搜索会话并读取邮件。",
            "kind":"toggle","value":options.gmail_enabled()}));
        out.push(
            json!({"id":"drive_write","label":"Allow Drive writes","labelZh":"允许 Drive 写入",
            "description":"Let the agent create and upload files with your permission.",
            "descriptionZh":"让 Agent 创建和上传文件，仍需按会话权限处理。",
            "kind":"toggle","value":options.drive_write_requested()}),
        );
        out.push(
            json!({"id":"gmail_write","label":"Allow Gmail writes","labelZh":"允许 Gmail 写入",
            "description":"Let the agent draft, send, and reply to email with your permission.",
            "descriptionZh":"让 Agent 写草稿、发邮件和回复，仍需按会话权限处理。",
            "kind":"toggle","value":options.gmail_write_requested()}),
        );
    }
    out
}
#[derive(Clone, Copy)]
enum Check<'a> {
    Probe(&'a clew::mcp::McpProbeReport),
    Guided(GuidedState),
    AuthExpired,
}

fn view(
    base: &ConfigSnapshot,
    root: &LocalDataRoot,
    checked: Option<(&str, Check)>,
    vault: &impl PluginCredentials,
) -> Reply {
    let doc = document(base)?;
    let mut items:Vec<_>=plugins::CATALOG.iter().map(|plugin| {
        let cleanup=doc.plugins.cleanup.get(plugin.id).filter(|item|!item.is_empty());
        let installed=doc.plugins.installed.get(plugin.id);
        let enabled=installed.is_some_and(|item|item.enabled);
        let defaults=PluginOptions::default();
        let options=installed.map(|x|&x.options).unwrap_or(&defaults);
        let mcp=owned_mcp(doc,plugin);
        let package_ready=installed.is_some() && plugin.mcp_present(root);
        let valid=mcp.is_some_and(|row|valid_projection(doc,plugin,row)) && package_ready;
        let collision=doc.mcp.servers.get(plugin.server).is_some_and(|row|!owned(plugin,row));
        let check=checked.filter(|(id,_)|*id==plugin.id).map(|(_,check)|check);
        let auth=if plugin.auth==AuthKind::Oauth && valid {
            mcp.and_then(|mcp|OAuthBinding::for_server(plugin.server,mcp).ok().flatten())
                .map(|binding|vault.status(&binding))
        } else {None};
        let credential=mcp.and_then(|row|active_bearer(plugin,row));
        let has_bearer=credential.is_some();
        let guided_stale=mcp.and_then(guided_receipt).is_some_and(|receipt|!receipt.auth_current());
        let guided=(plugin.auth==AuthKind::GuidedCli).then(||match check {
            Some(Check::Guided(GuidedState::Ready)) if guided_stale=>GuidedState::NeedsAuthorization,
            Some(Check::Guided(state))=>state,
            _ if guided_stale=>GuidedState::NeedsAuthorization,
            _ if valid=>GuidedState::Ready,
            _=>GuidedState::NotChecked,
        });
        let auth_expired=credential.is_some_and(|reference|vault.bearer_rejected(plugin, reference))
            || matches!(check,Some(Check::AuthExpired)) || auth==Some(AuthorizationStatus::ReauthorizationRequired);
        let no_setup=match plugin.auth {
            AuthKind::GithubDevice=>!has_bearer,
            AuthKind::Oauth=>auth==Some(AuthorizationStatus::SignedOut),
            AuthKind::OptionalKey | AuthKind::GuidedCli=>false,
        };
        let skill_ready=installed.is_some() && plugin.skill_present(root);
        let skill_disabled=doc.skills.disabled.contains(&plugin.skill_root(root).join("SKILL.md"));
        let skill_status=if installed.is_none() {"not_installed"} else if !enabled || skill_disabled {"disabled"} else if skill_ready {"mounted"} else {"error"};
        let (mcp_status,diagnostic)=if installed.is_none() {("unavailable",None)}
            else if !enabled {("disabled",None)}
            else if collision {("error",Some("plugin_mcp_owner_conflict"))}
            else if !package_ready {("error",Some("plugin_mcp_package_invalid"))}
            else if let Some(state)=guided {
                if state==GuidedState::Ready && valid {("ready",None)}
                else {("needs_setup",None)}
            }
            else if !valid {("error",Some(if mcp.is_none() {"plugin_mcp_owner_conflict"} else {"plugin_mcp_package_invalid"}))}
            else if auth==Some(AuthorizationStatus::Unavailable) {("error",Some(if McpAuthVault::supported() {"plugin_credential_unavailable"} else {"plugin_oauth_platform_unsupported"}))}
            else if auth_expired {("auth_expired",Some("plugin_auth_expired"))}
            else if no_setup {("needs_setup",(plugin.auth==AuthKind::GithubDevice).then_some("plugin_credential_required"))}
            else {match check {
                Some(Check::Probe(report))=>match report.selected_diagnostic(&plugin.tools(options)) {
                    None=>("connected",None),
                    Some("McpPartialTools")=>("connected",Some("McpPartialTools")),
                    Some(code)=>("error",Some(code)),
                },
                _=>("not_checked",None),
            }};
        let status=if cleanup.is_some() || mcp_status=="error" {"error"}
            else if installed.is_none() {"not_installed"} else if !enabled {"disabled"}
            else if matches!(mcp_status,"connected"|"ready"|"needs_setup"|"auth_expired") {mcp_status}
            else {"enabled"};
        let authorization=auth.map(|auth|if auth_expired {"expired"} else {match auth {
            AuthorizationStatus::SignedOut=>"signedOut",AuthorizationStatus::Authorized=>"authorized",
            AuthorizationStatus::ReauthorizationRequired=>"expired",AuthorizationStatus::Unavailable=>"unavailable",
        }});
        let current_receipt=mcp.and_then(guided_receipt).filter(|_| enabled && valid && !guided_stale);
        let mcp_view=if guided.is_some() {
            let tools=current_receipt
                .and_then(|_| mcp)
                .map_or_else(|| plugin.tools(options), |row| row.enabled_tools.clone());
            json!({"id":plugin.server,"transport":"guided_cli","enabledTools":tools})
        } else {
            json!({"id":plugin.server,"transport":"streamable_http","endpoint":plugin.endpoint,"enabledTools":plugin.tools(options)})
        };
        let guide=guided.map(|state|json!({"cli":"gwscli","state":state,"installUrl":guided_workspace::INSTALL_URL,
            "setupUrl":guided_workspace::SETUP_URL,"loginCommand":guided_workspace::login_command(options),
            "diagnostic":guided_stale.then_some("guided_auth_changed"),
            "writeState":guided_workspace::write_state(options, current_receipt)}));
        json!({"id":plugin.id,"name":plugin.name,"source":"builtin","icon":plugin.icon,"description":plugin.description,
            "descriptionZh":plugin.description_zh,"version":plugin.version,"homepage":plugin.homepage,
            "authKind":plugin.auth,"options":options_view(plugin,options),"localCli":plugin.local_cli,
            "status":status,"installed":installed.is_some(),"enabled":enabled,"hasCredential":has_bearer
                || matches!(auth,Some(AuthorizationStatus::Authorized|AuthorizationStatus::ReauthorizationRequired)),
            "authorization":authorization,"cleanupPending":cleanup.is_some(),
            "githubDeviceLogin":plugin.id=="github" && McpAuthVault::supported() && github_device::client_id().is_some(),
            "githubDeviceConnected":plugin.auth==AuthKind::GithubDevice && has_bearer,
            "mcpStatus":mcp_status,"skillStatus":skill_status,
            "diagnostic":if cleanup.is_some() {Some("plugin_cleanup_pending")} else {diagnostic},
            "mcp":mcp_view,"guided":guide,
            "toolDiagnostics":match check { Some(Check::Probe(report)) if report.status == clew::mcp::McpProbeStatus::Available =>plugin.tools(options).iter().filter_map(|name| {
                match report.tools.iter().find(|tool| &tool.name == name) {
                    Some(tool) if tool.schema_supported => None,
                    Some(tool) => Some(json!({"name":name,"diagnostic":tool.schema_diagnostic})),
                    None => Some(json!({"name":name,"diagnostic":{"code":"tool_not_listed","path":""}})),
                }
            }).collect::<Vec<_>>(), _=>vec![] },
            "skill":{"name":plugin.skill,"description":plugin.skill_description}})
    }).collect();
    items.extend(external::items(base, root)?);
    Ok(json!({"version":base.desktop_revision(),"items":items}))
}
pub(crate) fn list(store: &ConfigStore, root: &LocalDataRoot) -> Reply {
    view(
        &load(store, None)?,
        root,
        None,
        &McpAuthVault::system(root, store),
    )
}
fn direct_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.is_dir()) && plugins::is_direct(path)
}
fn lifecycle_lock(root: &LocalDataRoot) -> Result<File, &'static str> {
    fs::create_dir_all(root.path()).map_err(|_| "plugin_write_failed")?;
    if !direct_dir(root.path()) {
        return Err("protected_path");
    }
    let dir = root.path().join("plugins");
    match fs::create_dir(&dir) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        _ => return Err("plugin_write_failed"),
    }
    if !direct_dir(&dir) {
        return Err("protected_path");
    }
    let path = dir.join(".lifecycle.lock");
    if fs::symlink_metadata(&path).is_ok_and(|m| !m.is_file()) {
        return Err("protected_path");
    }
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "plugin_write_failed")?;
    file.try_lock().map_err(|_| "busy")?;
    Ok(file)
}
fn install_package(plugin: &Builtin, root: &LocalDataRoot) -> Result<bool, &'static str> {
    if !plugin.valid_package() {
        return Err("plugin_mcp_package_invalid");
    }
    let target = plugin.directory(root);
    if fs::symlink_metadata(&target).is_ok() {
        // Finish the intent after interruption between atomic package placement and the config CAS.
        if plugin.skill_present(root) && plugin.mcp_present(root) {
            return Ok(false);
        }
        return Err("plugin_directory_exists");
    }
    let parent = target.parent().ok_or("protected_path")?;
    let stage = tempfile::Builder::new()
        .prefix(".plugin-install-")
        .tempdir_in(parent)
        .map_err(|_| "plugin_write_failed")?;
    for (name, data) in plugin.package() {
        let file = stage.path().join(name);
        fs::create_dir_all(file.parent().ok_or("protected_path")?)
            .map_err(|_| "plugin_write_failed")?;
        fs::write(file, data).map_err(|_| "plugin_write_failed")?;
    }
    fs::rename(stage.path(), target).map_err(|_| "plugin_write_failed")?;
    Ok(true)
}
fn remove_package(plugin: &Builtin, root: &LocalDataRoot) -> Result<(), &'static str> {
    let target = plugin.directory(root);
    match fs::symlink_metadata(&target) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) if direct_dir(&target) => {
            fs::remove_dir_all(target).map_err(|_| "plugin_cleanup_pending")
        }
        _ => Err("plugin_cleanup_pending"),
    }
}
trait PluginCredentials {
    fn create_device(&self, _grant: &github_device::Tokens) -> Result<String, &'static str> {
        Err("plugin_credential_unavailable")
    }
    fn create(&self, plugin: &Builtin, secret: &str) -> Result<String, &'static str>;
    fn clear(&self, plugin: &Builtin, reference: &str) -> Result<(), &'static str>;
    fn status(&self, _binding: &OAuthBinding) -> AuthorizationStatus {
        AuthorizationStatus::SignedOut
    }
    fn bearer_rejected(&self, _plugin: &Builtin, _reference: &str) -> bool {
        false
    }
    fn purge_oauth(&self, _plugin: &Builtin) -> Result<(), &'static str> {
        Ok(())
    }
}
impl PluginCredentials for McpAuthVault {
    fn create_device(&self, grant: &github_device::Tokens) -> Result<String, &'static str> {
        self.create_github_device(grant)
            .map_err(|_| "plugin_credential_unavailable")
    }
    fn create(&self, plugin: &Builtin, secret: &str) -> Result<String, &'static str> {
        self.create_bearer(plugin.server, plugin.endpoint, secret)
            .map_err(|error| match error {
                clew::mcp::oauth::OAuthError::InvalidToken => "plugin_invalid_credential",
                _ => "plugin_credential_unavailable",
            })
    }
    fn clear(&self, plugin: &Builtin, reference: &str) -> Result<(), &'static str> {
        self.clear_bearer(plugin.server, plugin.endpoint, reference)
            .map_err(|_| "plugin_cleanup_pending")
    }
    fn status(&self, binding: &OAuthBinding) -> AuthorizationStatus {
        McpAuthVault::status(self, binding)
    }
    fn bearer_rejected(&self, plugin: &Builtin, reference: &str) -> bool {
        McpAuthVault::bearer_rejected(self, plugin.server, plugin.endpoint, reference)
    }
    fn purge_oauth(&self, plugin: &Builtin) -> Result<(), &'static str> {
        self.purge_retired_plugin_oauth(plugin.server)
            .map_err(|_| "plugin_cleanup_pending")
    }
}
enum Credential<'a> {
    Manual(&'a str),
    Device(&'a github_device::Tokens),
}
struct Edit<'a> {
    action: Action,
    secret: Option<Credential<'a>>,
    options: Option<PluginOptions>,
}
pub(crate) fn edit(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    action: Action,
    secret: Option<&str>,
    options: Option<PluginOptions>,
) -> Reply {
    if plugins::by_id(id).is_none() {
        if secret.is_some() || options.is_some() {
            return Err("invalid_plugin_edit");
        }
        return external::edit(store, root, version, id, action);
    }
    let vault = McpAuthVault::system(root, store);
    if matches!(action, Action::OAuthDisconnect) {
        if secret.is_some() || options.is_some() {
            return Err("invalid_plugin_edit");
        }
        let plugin = plugins::by_id(id)
            .filter(|plugin| plugin.auth == AuthKind::Oauth)
            .ok_or("invalid_plugin_edit")?;
        let _lock = lifecycle_lock(root)?;
        let snap = load(store, Some(version))?;
        let doc = document(&snap)?;
        let row = owned_mcp(doc, plugin)
            .filter(|row| valid_projection(doc, plugin, row))
            .ok_or("plugin_mcp_owner_conflict")?;
        let binding = OAuthBinding::for_server(plugin.server, row)
            .ok()
            .flatten()
            .ok_or("plugin_mcp_package_invalid")?;
        store.ensure_writable().map_err(|_| "protected_path")?;
        vault
            .logout(&binding, version)
            .map_err(|_| "plugin_credential_unavailable")?;
        return view(&load(store, Some(version))?, root, None, &vault);
    }
    edit_with(
        store,
        root,
        version,
        id,
        Edit {
            action,
            secret: secret.map(Credential::Manual),
            options,
        },
        &vault,
    )
}
fn verify_github_login(
    doc: &ConfigFile,
    root: &LocalDataRoot,
    plugin: &Builtin,
) -> Result<(), &'static str> {
    if plugin.id != "github"
        || !doc
            .plugins
            .installed
            .get(plugin.id)
            .is_some_and(|p| p.enabled)
        || !plugin.mcp_present(root)
        || doc.plugins.cleanup.contains_key(plugin.id)
        || !owned_mcp(doc, plugin).is_some_and(|row| valid_projection(doc, plugin, row))
    {
        return Err("invalid_plugin_edit");
    }
    Ok(())
}

pub(crate) async fn github_login(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    server_id: &str,
    cancellation: &TurnCancellation,
    show_code: impl FnOnce(&str) -> Result<(), &'static str>,
) -> Reply {
    let plugin = plugins::by_id("github")
        .filter(|p| p.server == server_id)
        .ok_or("invalid_plugin_edit")?;
    store.ensure_writable().map_err(|_| "protected_path")?;
    verify_github_login(document(&load(store, Some(version))?)?, root, plugin)?;
    let client = github_device::client_id()
        .filter(|_| McpAuthVault::supported())
        .ok_or("github_device_unavailable")?;
    let grant = tokio::select! {
        biased;
        _ = cancellation.cancelled() => return Err("oauth_cancelled"),
        result = async {
            let challenge = github_device::start(client).await?;
            show_code(&challenge.user_code)?;
            github_device::finish(challenge).await
        } => result?,
    };
    if cancellation.is_cancelled() {
        return Err("oauth_cancelled");
    }
    // Recheck the revision and ownership under the lifecycle lock before replacing the saved credential.
    edit_with(
        store,
        root,
        version,
        plugin.id,
        Edit {
            action: Action::CredentialSave,
            secret: Some(Credential::Device(&grant)),
            options: None,
        },
        &McpAuthVault::system(root, store),
    )?;
    Ok(json!({"authorized":true}))
}

fn edit_with(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    edit: Edit<'_>,
    vault: &impl PluginCredentials,
) -> Reply {
    let plugin = plugins::by_id(id).ok_or("invalid_plugin_edit")?;
    let Edit {
        action,
        secret,
        options,
    } = edit;
    if matches!(action, Action::CredentialSave) != secret.is_some()
        || (matches!(secret, Some(Credential::Manual(_))) && plugin.auth != AuthKind::OptionalKey)
        || (matches!(secret, Some(Credential::Device(_))) && plugin.auth != AuthKind::GithubDevice)
        || matches!(action, Action::SetOptions) != options.is_some()
        || options.as_ref().is_some_and(|o| !plugin.options_valid(o))
        || (matches!(action, Action::CredentialSave | Action::CredentialClear)
            && !matches!(plugin.auth, AuthKind::OptionalKey | AuthKind::GithubDevice))
    {
        return Err("invalid_plugin_edit");
    }
    store.ensure_writable().map_err(|_| "protected_path")?;
    let _lock = lifecycle_lock(root)?;
    let base = load(store, Some(version))?;
    let old = document(&base)?;
    let mut next = old.clone();
    let installed = old.plugins.installed.contains_key(id);
    let mut created_ref = None;
    let mut created_files = false;
    match action {
        Action::Install => {
            if installed {
                return view(&base, root, None, vault);
            }
            if old
                .plugins
                .cleanup
                .get(id)
                .is_some_and(|p| p.remove_package || p.retire_oauth)
            {
                return Err("plugin_cleanup_pending");
            }
            created_files = install_package(plugin, root)?;
            next.plugins.installed.insert(
                id.into(),
                PluginInstall {
                    enabled: true,
                    ..Default::default()
                },
            );
            project(&mut next, plugin, None);
        }
        Action::Enable | Action::Disable | Action::SetOptions => {
            let wanted = next
                .plugins
                .installed
                .get_mut(id)
                .ok_or("plugin_not_installed")?;
            if let Some(options) = options {
                let mut updated = wanted.options.clone();
                updated.patch(options);
                if !plugin.options_valid(&updated) {
                    return Err("invalid_plugin_edit");
                }
                let selected_services_changed =
                    updated.workspace_services() != wanted.options.workspace_services();
                wanted.options = updated;
                // Switching services needs a fresh scope check. Toggling writes
                // merely reprojects the capabilities from the current sealed receipt.
                if selected_services_changed
                    && plugin.auth == AuthKind::GuidedCli
                    && owned_mcp(&next, plugin).is_some()
                {
                    next.mcp.servers.remove(plugin.server);
                }
            } else {
                wanted.enabled = matches!(action, Action::Enable);
            }
            project(&mut next, plugin, None);
        }
        Action::CredentialSave | Action::CredentialClear => {
            if !installed {
                return Err("plugin_not_installed");
            }
            let row = owned_mcp(&next, plugin).ok_or("plugin_mcp_owner_conflict")?;
            let retired = bearer(row).map(str::to_owned);
            let transport = if let Some(secret) = secret {
                let reference = match secret {
                    Credential::Manual(value) => vault.create(plugin, value)?,
                    Credential::Device(grant) => {
                        verify_github_login(old, root, plugin)?;
                        vault.create_device(grant)?
                    }
                };
                created_ref = Some(reference.clone());
                McpTransport::BearerHttp(reference)
            } else {
                default_transport(plugin).ok_or("invalid_plugin_edit")?
            };
            if let Some(retired) = retired {
                next.plugins
                    .cleanup
                    .entry(id.into())
                    .or_default()
                    .retired_bearers
                    .push(retired);
            }
            project(&mut next, plugin, Some(transport));
        }
        Action::Uninstall => {
            if !installed && !old.plugins.cleanup.contains_key(id) {
                return view(&base, root, None, vault);
            }
            next.plugins.installed.remove(id);
            let own = owned_mcp(&next, plugin).map(|row| {
                (
                    bearer(row).map(str::to_owned),
                    matches!(row.transport, McpTransport::OAuthHttp(_)),
                )
            });
            let pending = next.plugins.cleanup.entry(id.into()).or_default();
            pending.remove_package = true;
            if let Some((prior, oauth)) = own {
                pending.retired_bearers.extend(prior);
                pending.retire_oauth |= oauth;
                next.mcp.servers.remove(plugin.server);
            }
            next.skills
                .disabled
                .retain(|path| !path.starts_with(plugin.directory(root)));
        }
        Action::OAuthDisconnect => return Err("invalid_plugin_edit"),
    }
    let saved = match save(store, &base, &next) {
        Ok(saved) => saved,
        Err(error) => {
            if created_files {
                let _ = remove_package(plugin, root);
            }
            if let Some(reference) = created_ref.as_deref() {
                if vault.clear(plugin, reference).is_err() {
                    // A losing config writer cannot bind this new key; record its exact cleanup separately.
                    if let Ok(current) = load(store, None)
                        && let Ok(doc) = document(&current)
                    {
                        let mut next = doc.clone();
                        next.plugins
                            .cleanup
                            .entry(id.into())
                            .or_default()
                            .retired_bearers
                            .push(reference.into());
                        let _ = save(store, &current, &next);
                    }
                }
            }
            return Err(error);
        }
    };
    let mut settled = document(&saved)?.clone();
    if let Some(pending) = settled.plugins.cleanup.get_mut(id) {
        let before = (
            pending.retired_bearers.len(),
            pending.remove_package,
            pending.retire_oauth,
        );
        pending
            .retired_bearers
            .retain(|reference| vault.clear(plugin, reference).is_err());
        if pending.retire_oauth && vault.purge_oauth(plugin).is_ok() {
            pending.retire_oauth = false;
        }
        if pending.remove_package
            && pending.retired_bearers.is_empty()
            && !pending.retire_oauth
            && remove_package(plugin, root).is_ok()
        {
            pending.remove_package = false;
        }
        let after = (
            pending.retired_bearers.len(),
            pending.remove_package,
            pending.retire_oauth,
        );
        if pending.is_empty() {
            settled.plugins.cleanup.remove(id);
        }
        if before != after {
            return view(&save(store, &saved, &settled)?, root, None, vault);
        }
    }
    view(&saved, root, None, vault)
}
pub(crate) fn verify_oauth_claim(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    plugin_id: &str,
    server_id: &str,
) -> Result<(), &'static str> {
    if plugins::by_id(plugin_id).is_none() {
        return crate::mcp_management::check_external_oauth_claim(
            store, root, version, plugin_id, server_id,
        )
        .map_err(crate::mcp_management::EditError::code);
    }
    let plugin = plugins::by_id(plugin_id)
        .filter(|p| p.auth == AuthKind::Oauth && p.server == server_id)
        .ok_or("invalid_plugin_edit")?;
    let snapshot = load(store, Some(version))?;
    let doc = document(&snapshot)?;
    let mcp = effective_mcp(doc, Some(root));
    if !mcp.servers.get(server_id).is_some_and(|r| owned(plugin, r)) {
        return Err("plugin_mcp_owner_conflict");
    }
    Ok(())
}

pub(crate) fn verify_manual_oauth(
    store: &ConfigStore,
    version: &str,
    server_id: &str,
) -> Result<(), &'static str> {
    let snap = load(store, Some(version))?;
    if document(&snap)?
        .mcp
        .servers
        .get(server_id)
        .is_some_and(|r| !r.owner.is_manual())
    {
        return Err("plugin_mcp_owner_conflict");
    }
    Ok(())
}
pub(crate) async fn check(
    store: &ConfigStore,
    root: &LocalDataRoot,
    excluded_repos: &[PathBuf],
    version: &str,
    id: &str,
) -> Reply {
    let plugin = plugins::by_id(id).ok_or("invalid_plugin_edit")?;
    let base = load(store, Some(version))?;
    let doc = document(&base)?;
    let vault = McpAuthVault::system(root, store);
    if plugin.auth == AuthKind::GuidedCli {
        let Some(wanted) = doc.plugins.installed.get(id).filter(|x| x.enabled) else {
            return view(&base, root, None, &vault);
        };
        if !plugin.options_valid(&wanted.options)
            || !plugin.mcp_present(root)
            || doc
                .mcp
                .servers
                .get(plugin.server)
                .is_some_and(|row| !owned(plugin, row))
        {
            return view(&base, root, None, &vault);
        }
        // Only fixed version/auth-status calls use this isolated workspace.
        // Keep the native restricted launcher and its network-denied probe.
        let scratch = tempfile::Builder::new()
            .prefix("clew-guided-check-")
            .tempdir()
            .map_err(|_| "mcp_policy_unavailable")?;
        let scope = RepositoryBinding::new(scratch.path()).map_err(|_| "mcp_policy_unavailable")?;
        let mut settings = doc.permissions.clone();
        // The explicit check already has its own empty cwd. Don't grant the
        // wider system temp tree or leak project write paths into that cwd.
        settings.include_temp = false;
        let permissions =
            crate::mcp_management::restricted_scope(store, &settings, &scope, Some(root))
                .map_err(crate::mcp_management::EditError::code)?;
        let (mut state, receipt) =
            guided_workspace::inspect(excluded_repos, root.path(), &wanted.options, &permissions)
                .await;
        let _lock = lifecycle_lock(root)?;
        // Do not commit a result for an enabled selection that changed during the probe.
        let current = load(store, Some(version))?;
        let original = document(&current)?;
        let mut next = original.clone();
        let receipt = receipt.filter(|receipt| receipt.auth_current());
        if state == GuidedState::Ready && receipt.is_none() {
            state = GuidedState::NeedsAuthorization;
        }
        if let Some(receipt) = receipt {
            project(
                &mut next,
                plugin,
                Some(McpTransport::GuidedLocalCli(receipt)),
            );
        } else if owned_mcp(&next, plugin).is_some() {
            // Rechecking and failing withdraws stale capability. No plugin subprocess can
            // survive this by using the previous admission receipt.
            next.mcp.servers.remove(plugin.server);
        }
        let final_doc = if next.mcp == original.mcp {
            current
        } else {
            save(store, &current, &next)?
        };
        return view(&final_doc, root, Some((id, Check::Guided(state))), &vault);
    }
    let live = effective_mcp(doc, Some(root));
    let Some(row) = live.servers.get(plugin.server).filter(|r| owned(plugin, r)) else {
        return view(&base, root, None, &vault);
    };
    if bearer(row)
        .is_some_and(|reference| vault.bearer_rejected(plugin.server, plugin.endpoint, reference))
    {
        return view(&base, root, None, &vault);
    }
    if plugin.auth == AuthKind::Oauth
        && OAuthBinding::for_server(plugin.server, row)
            .ok()
            .flatten()
            .is_none_or(|binding| vault.status(&binding) != AuthorizationStatus::Authorized)
    {
        return view(&base, root, None, &vault);
    }
    let report = crate::mcp_management::check(
        store,
        version,
        plugin.server,
        None,
        Some(root),
        &TurnCancellation::new(),
    )
    .await
    .map_err(crate::mcp_management::EditError::code)?;
    let check = match report.status {
        McpProbeStatus::NeedsAuthorization => Check::AuthExpired,
        _ => Check::Probe(&report),
    };
    view(
        &load(store, Some(version))?,
        root,
        Some((id, check)),
        &vault,
    )
}
pub(crate) async fn gh_status(
    store: &ConfigStore,
    version: &str,
    id: &str,
    root: &LocalDataRoot,
    excluded_repos: &[PathBuf],
) -> Reply {
    let plugin = plugins::by_id(id)
        .filter(|p| p.local_cli)
        .ok_or("invalid_plugin_edit")?;
    let base = load(store, Some(version))?;
    let doc = document(&base)?;
    if !doc.plugins.installed.contains_key(plugin.id) {
        return Err("plugin_not_installed");
    }
    let names = if cfg!(windows) { "gh.exe" } else { "gh" };
    let path = std::env::var_os("PATH").unwrap_or_default();
    let candidates = std::env::split_paths(&path)
        .filter(|entry| entry.is_absolute())
        .chain(if cfg!(target_os = "macos") {
            vec!["/opt/homebrew/bin".into(), "/usr/local/bin".into()]
        } else {
            Vec::new()
        });
    let Some(gh) = candidates
        .map(|parent| parent.join(names))
        .find(|candidate| candidate.is_file())
    else {
        return Ok(json!({"status":"notInstalled"}));
    };
    let home = fs::canonicalize(&gh).map_err(|_| "plugin_gh_unavailable")?;
    if !guided_workspace::is_cli_install_path(&gh, &home, excluded_repos, root.path()) {
        return Ok(json!({"status":"unavailable"}));
    }
    // This explicit fixed status check may contact GitHub to verify its account.
    // It is not an agent-issued command and cannot run user-supplied arguments.
    store.ensure_writable().map_err(|_| "protected_path")?;
    // No shell, no interactive input, no environment override tokens and no output leakage.
    let mut command = tokio::process::Command::new(home);
    command
        .args(["auth", "status", "--hostname", "github.com", "--active"])
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env_remove("GH_TOKEN")
        .env_remove("GITHUB_TOKEN")
        .env_remove("GH_ENTERPRISE_TOKEN")
        .env_remove("GITHUB_ENTERPRISE_TOKEN")
        .current_dir(root.path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    let state = match tokio::time::timeout(Duration::from_secs(6), command.status()).await {
        Ok(Ok(status)) if status.success() => "authenticated",
        Ok(Ok(status)) if status.code() == Some(1) => "notAuthenticated",
        _ => "unavailable",
    };
    Ok(json!({"status":state}))
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: &str = "context7";
    const SERVER: &str = "clew_context7";
    fn context7() -> &'static Builtin {
        plugins::by_id(ID).unwrap()
    }
    fn edit_context7(
        store: &ConfigStore,
        root: &LocalDataRoot,
        version: &str,
        id: &str,
        action: Action,
        secret: Option<&str>,
        vault: &impl PluginCredentials,
    ) -> Reply {
        edit_with(
            store,
            root,
            version,
            id,
            Edit {
                action,
                secret: secret.map(Credential::Manual),
                options: None,
            },
            vault,
        )
    }
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
    };

    #[derive(Default)]
    struct Vault {
        records: RefCell<BTreeMap<String, String>>,
        count: Cell<usize>,
        failed_purge: Cell<bool>,
        oauth_status: Cell<Option<AuthorizationStatus>>,
    }
    impl PluginCredentials for Vault {
        fn create_device(&self, grant: &github_device::Tokens) -> Result<String, &'static str> {
            let reference = "mcp-bearer-github-device-test".to_owned();
            self.records
                .borrow_mut()
                .insert(reference.clone(), grant.access_token.clone());
            Ok(reference)
        }
        fn create(&self, _plugin: &Builtin, secret: &str) -> Result<String, &'static str> {
            self.count.set(self.count.get() + 1);
            let reference = format!("mcp-bearer-fixture-{}", self.count.get());
            self.records
                .borrow_mut()
                .insert(reference.clone(), secret.into());
            Ok(reference)
        }
        fn clear(&self, _plugin: &Builtin, reference: &str) -> Result<(), &'static str> {
            if self.failed_purge.get() {
                return Err("storage unavailable");
            }
            self.records.borrow_mut().remove(reference);
            Ok(())
        }
        fn status(&self, _: &OAuthBinding) -> AuthorizationStatus {
            self.oauth_status
                .get()
                .unwrap_or(AuthorizationStatus::SignedOut)
        }
    }
    struct Fixture {
        _tmp: tempfile::TempDir,
        root: LocalDataRoot,
        repo: RepositoryBinding,
        store: ConfigStore,
        vault: Vault,
    }
    impl Fixture {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let path = fs::canonicalize(tmp.path()).unwrap();
            let root = LocalDataRoot::new(path.join("app"));
            fs::create_dir(root.path()).unwrap();
            let repo_path = path.join("repo");
            fs::create_dir(&repo_path).unwrap();
            let repo = RepositoryBinding::new(repo_path).unwrap();
            let store = ConfigStore::new(root.config_path(), Some(repo.root())).unwrap();
            Self {
                _tmp: tmp,
                root,
                repo,
                store,
                vault: Vault::default(),
            }
        }
        fn run(&self, action: Action, secret: Option<&str>) -> Value {
            let version = self.version();
            edit_context7(
                &self.store,
                &self.root,
                &version,
                ID,
                action,
                secret,
                &self.vault,
            )
            .unwrap()
        }
        fn edit_plugin(
            &self,
            id: &str,
            action: Action,
            secret: Option<&str>,
            options: Option<PluginOptions>,
        ) -> Reply {
            edit_with(
                &self.store,
                &self.root,
                &self.version(),
                id,
                Edit {
                    action,
                    secret: secret.map(Credential::Manual),
                    options,
                },
                &self.vault,
            )
        }
        fn current(&self) -> ConfigFile {
            load(&self.store, None)
                .unwrap()
                .document
                .unwrap_or_else(|_| panic!("valid fixture config"))
        }
        fn version(&self) -> String {
            load(&self.store, None).unwrap().desktop_revision()
        }
        fn mounted_skill(&self, session: &clew::skills::SkillsSession) -> bool {
            session
                .discover(&TurnCancellation::new())
                .unwrap()
                .entries()
                .iter()
                .any(|e| e.source == clew::skills::SkillSource::Plugin)
        }
    }

    #[tokio::test]
    async fn global_plugin_management_preserves_setup_and_registry_validation_under_shell_deny() {
        let f = Fixture::new();
        f.edit_plugin("github", Action::Install, None, None)
            .unwrap();
        let version = f.version();
        let github = check(&f.store, &f.root, &[], &version, "github")
            .await
            .unwrap();
        let row = item(&github, "github");
        assert_eq!(row["mcpStatus"], "needs_setup");
        assert_eq!(row["diagnostic"], "plugin_credential_required");
        // Reaches source validation with default shell deny; no public request is made.
        assert_eq!(
            external_registry(&f.store, "https://not-github.example/registry.json").await,
            Err("invalid_plugin_source"),
        );
        assert_eq!(f.version(), version);
    }

    #[cfg(any(target_os = "macos", windows))]
    #[tokio::test]
    async fn managed_oauth_has_global_admission_under_default_shell_deny() {
        let f = Fixture::new();
        f.edit_plugin("notion", Action::Install, None, None)
            .unwrap();
        let version = f.version();
        let cancel = TurnCancellation::new();
        cancel.cancel();
        let result = crate::mcp_management::login(
            &f.store,
            &version,
            "clew_notion",
            &f.root,
            &cancel,
            |_| async { panic!("cancelled login must not launch a browser") },
        )
        .await;
        assert_eq!(result.unwrap_err().code(), "oauth_cancelled");
        assert_eq!(f.version(), version);
    }

    #[test]
    fn lifecycle_updates_live_skill_roots_and_keeps_manual_rows_and_secret_values_outside_config() {
        let f = Fixture::new();
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        let mut manual = server(
            context7(),
            &PluginInstall {
                enabled: true,
                ..Default::default()
            },
            McpTransport::StreamableHttp,
        );
        manual.owner = McpOwner::Manual;
        doc.mcp.servers.insert(ID.into(), manual.clone()); // user can keep a manual Context7
        save(&f.store, &base, &doc).unwrap();
        let roots =
            clew::skills::discover_roots(&f.repo, f.repo.root(), f._tmp.path(), &f.root, &[])
                .unwrap();
        let skills = clew::skills::SkillsSession::new(roots, vec![], Default::default()).unwrap();
        assert!(!f.mounted_skill(&skills));
        let old = f.version();
        let installed = f.run(Action::Install, None);
        assert_eq!(installed["items"][0]["status"], "enabled");
        assert_eq!(installed["items"][0]["skillStatus"], "mounted");
        assert!(f.mounted_skill(&skills)); // same runtime roots created before installation
        assert_eq!(
            edit_context7(&f.store, &f.root, &old, ID, Action::Disable, None, &f.vault),
            Err("version_conflict")
        );
        assert_eq!(
            crate::mcp_management::apply(
                &f.store,
                &f.version(),
                crate::mcp_management::Edit::Remove { id: SERVER.into() }
            )
            .unwrap_err()
            .code(),
            "mcp_plugin_managed"
        );
        let secret = "ctx7sk-synthetic-local-only";
        let stored = f.run(Action::CredentialSave, Some(secret));
        assert_eq!(stored["items"][0]["hasCredential"], true);
        assert!(!stored.to_string().contains(secret));
        for path in [f.root.config_path(), f.root.path().join("config.json.bak")] {
            assert!(!fs::read_to_string(path).unwrap().contains(secret));
        }
        assert_eq!(f.vault.records.borrow().len(), 1);
        let disabled = f.run(Action::Disable, None);
        assert_eq!(disabled["items"][0]["hasCredential"], true);
        assert_eq!(disabled["items"][0]["status"], "disabled");
        assert!(!f.mounted_skill(&skills));
        let disabled_doc = load(&f.store, None)
            .unwrap()
            .document
            .unwrap_or_else(|_| panic!("valid document"));
        assert!(
            !effective_mcp(&disabled_doc, Some(&f.root))
                .servers
                .contains_key(SERVER)
        );
        f.run(Action::Enable, None);
        assert!(f.mounted_skill(&skills));
        assert_eq!(f.vault.records.borrow().len(), 1);

        // Runtime MCP failure must not prevent skill catalog discovery, either.
        fs::write(context7().directory(&f.root).join("mcp.json"), "broken").unwrap();
        let state = list(&f.store, &f.root).unwrap();
        assert_eq!(state["items"][0]["mcpStatus"], "error");
        assert!(f.mounted_skill(&skills));

        let unloaded = f.run(Action::Uninstall, None);
        assert_eq!(unloaded["items"][0]["status"], "not_installed");
        assert!(!context7().directory(&f.root).exists());
        assert!(f.vault.records.borrow().is_empty());
        assert!(!f.mounted_skill(&skills));
        let after = load(&f.store, None)
            .unwrap()
            .document
            .unwrap_or_else(|_| panic!("valid document"));
        assert!(after.plugins.is_empty());
        assert_eq!(after.mcp.servers.len(), 1);
        assert_eq!(after.mcp.servers[ID], manual);
    }

    #[cfg(target_os = "macos")]
    use crate::credentials::PrivateMcpTestVault;

    #[cfg(target_os = "macos")]
    impl PluginCredentials for PrivateMcpTestVault {
        fn create(&self, _plugin: &Builtin, secret: &str) -> Result<String, &'static str> {
            self.create(secret).map_err(|_| "private_keychain_write")
        }
        fn clear(&self, _plugin: &Builtin, reference: &str) -> Result<(), &'static str> {
            self.delete(reference)
                .map_err(|_| "private_keychain_delete")
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn plugin_native_keychain_write_read_disable_reenable_and_exact_erase() {
        let f = Fixture::new();
        let vault = PrivateMcpTestVault::new().expect("isolated native keychain");
        let apply = |action, secret| {
            edit_context7(&f.store, &f.root, &f.version(), ID, action, secret, &vault).unwrap()
        };
        let secret = "ctx7sk-isolated-native-test";
        apply(Action::Install, None);
        let saved = apply(Action::CredentialSave, Some(secret));
        let doc = load(&f.store, None)
            .unwrap()
            .document
            .unwrap_or_else(|_| panic!("valid document"));
        let reference = bearer(owned_mcp(&doc, context7()).unwrap()).unwrap();
        assert_eq!(vault.read(reference).unwrap().as_deref(), Some(secret));
        assert!(!crate::credentials::valid_reference(reference));
        assert!(!saved.to_string().contains(secret));
        assert!(
            !fs::read_to_string(f.root.config_path())
                .unwrap()
                .contains(secret)
        );
        assert_eq!(
            apply(Action::Disable, None)["items"][0]["hasCredential"],
            true
        );
        assert_eq!(vault.read(reference).unwrap().as_deref(), Some(secret));
        assert_eq!(apply(Action::Enable, None)["items"][0]["enabled"], true);
        assert_eq!(
            apply(Action::Uninstall, None)["items"][0]["status"],
            "not_installed"
        );
        assert!(vault.read(reference).unwrap().is_none());
    }

    #[test]
    fn reserved_server_manual_collision_and_pending_uninstall_never_erase_other_records() {
        let f = Fixture::new();
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        let mut manual = server(
            context7(),
            &PluginInstall {
                enabled: true,
                ..Default::default()
            },
            McpTransport::StreamableHttp,
        );
        manual.owner = McpOwner::Manual;
        doc.mcp.servers.insert(SERVER.into(), manual.clone());
        save(&f.store, &base, &doc).unwrap();
        let install = f.run(Action::Install, None);
        assert_eq!(
            install["items"][0]["diagnostic"],
            "plugin_mcp_owner_conflict"
        );
        assert_eq!(install["items"][0]["skillStatus"], "mounted");
        f.run(Action::Uninstall, None);
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        assert_eq!(doc.mcp.servers.remove(SERVER), Some(manual));
        save(&f.store, &base, &doc).unwrap();
        f.run(Action::Install, None);
        f.run(Action::CredentialSave, Some("ctx7sk-synthetic"));
        f.vault.failed_purge.set(true);
        let pending = f.run(Action::Uninstall, None);
        assert_eq!(pending["items"][0]["diagnostic"], "plugin_cleanup_pending");
        assert!(!pending["items"][0]["enabled"].as_bool().unwrap());
        assert_eq!(f.vault.records.borrow().len(), 1);
        f.vault.failed_purge.set(false);
        assert_eq!(
            f.run(Action::Uninstall, None)["items"][0]["status"],
            "not_installed"
        );
        assert!(f.vault.records.borrow().is_empty());
    }

    fn item<'a>(reply: &'a Value, id: &str) -> &'a Value {
        reply["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["id"] == id)
            .unwrap()
    }

    impl Fixture {
        fn finish_github(&self, version: &str) -> Reply {
            let grant = github_device::Tokens {
                access_token: "device-access".into(),
                refresh_token: Some("device-refresh".into()),
                expires_at: Some(100),
                refresh_token_expires_at: Some(200),
            };

            edit_with(
                &self.store,
                &self.root,
                version,
                "github",
                Edit {
                    action: Action::CredentialSave,
                    secret: Some(Credential::Device(&grant)),
                    options: None,
                },
                &self.vault,
            )
        }
    }

    #[test]
    fn github_device_login_rechecks_revision_and_replaces_only_the_current_credential() {
        let f = Fixture::new();
        f.edit_plugin("github", Action::Install, None, None)
            .unwrap();
        let stale = f.version();
        assert_eq!(
            f.edit_plugin("github", Action::CredentialSave, Some("manual"), None),
            Err("invalid_plugin_edit")
        );
        assert!(f.vault.records.borrow().is_empty());
        let plugin = plugins::by_id("github").unwrap();
        let reference = f.vault.create(plugin, "old-pat").unwrap();
        let base = load(&f.store, None).unwrap();
        let mut doc = f.current();
        project(&mut doc, plugin, Some(McpTransport::BearerHttp(reference)));
        let saved = save(&f.store, &base, &doc).unwrap();
        assert!(
            !effective_mcp(&doc, None)
                .servers
                .contains_key(plugin.server)
        );
        let snapshot = view(&saved, &f.root, None, &f.vault).unwrap();
        let github = item(&snapshot, "github");
        assert_eq!(github["authKind"], "githubDevice");
        assert_eq!(github["hasCredential"], false);
        assert_eq!(github["status"], "needs_setup");
        assert_eq!(f.finish_github(&stale), Err("version_conflict"));
        assert_eq!(f.vault.records.borrow().values().next().unwrap(), "old-pat");
        let view = f.finish_github(&f.version()).unwrap();
        assert_eq!(item(&view, "github")["githubDeviceConnected"], true);
        assert_eq!(f.vault.records.borrow().len(), 1);
        assert!(!view.to_string().contains("device-access"));
        assert!(!view.to_string().contains("device-refresh"));
        f.edit_plugin("github", Action::CredentialClear, None, None)
            .unwrap();
        assert!(f.vault.records.borrow().is_empty());
        f.edit_plugin("github", Action::Disable, None, None)
            .unwrap();
        assert_eq!(f.finish_github(&f.version()), Err("invalid_plugin_edit"));
    }

    #[test]
    fn catalog_hot_mounts_multiple_real_skills_and_projects_three_plugins_without_consuming_manual_slots()
     {
        let f = Fixture::new();
        let roots =
            clew::skills::discover_roots(&f.repo, f.repo.root(), f._tmp.path(), &f.root, &[])
                .unwrap();
        let session = clew::skills::SkillsSession::new(roots, vec![], Default::default()).unwrap();
        let mounted = || {
            session
                .discover(&TurnCancellation::new())
                .unwrap()
                .entries()
                .iter()
                .filter_map(|entry| {
                    plugins::skill_identity(entry.package.root()).map(|(spec, _)| spec.id)
                })
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert!(mounted().is_empty());
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        for i in 0..8 {
            let mut manual = server(
                context7(),
                &PluginInstall::default(),
                McpTransport::StreamableHttp,
            );
            manual.owner = McpOwner::Manual;
            doc.mcp.servers.insert(format!("manual_{i}"), manual);
        }
        save(&f.store, &base, &doc).unwrap();
        for plugin in plugins::CATALOG {
            assert!(plugin.valid_package());
            f.edit_plugin(plugin.id, Action::Install, None, None)
                .unwrap();
        }
        assert_eq!(
            mounted(),
            std::collections::BTreeSet::from(["context7", "github", "notion", "google-workspace"])
        );
        let view = view(&load(&f.store, None).unwrap(), &f.root, None, &f.vault).unwrap();
        assert_eq!(item(&view, "github")["status"], "needs_setup");
        assert_eq!(item(&view, "notion")["status"], "needs_setup");
        assert_eq!(item(&view, "notion")["skillStatus"], "mounted");
        let doc = f.current();
        assert_eq!(doc.mcp.servers.len(), 11);
        assert_eq!(effective_mcp(&doc, Some(&f.root)).servers.len(), 10);
        assert!(
            !effective_mcp(&doc, Some(&f.root))
                .servers
                .contains_key("clew_github")
        );
        f.finish_github(&f.version()).unwrap();
        let doc = f.current();
        let config = effective_mcp(&doc, Some(&f.root));
        assert_eq!(config.servers.len(), 11);
        let selected = &config.servers["clew_github"];
        assert!(selected.plugin_headers.as_ref().unwrap().readonly);
        assert!(selected.enabled_tools.contains(&"issue_read".to_owned()));
        assert!(!selected.enabled_tools.contains(&"issue_write".to_owned()));
        assert!(
            !config.servers["clew_notion"]
                .enabled_tools
                .contains(&"notion-update-page".to_owned())
        );
        assert_eq!(
            serde_json::to_string(&doc)
                .unwrap()
                .contains("device-access"),
            false
        );
        f.edit_plugin("notion", Action::Disable, None, None)
            .unwrap();
        assert_eq!(
            mounted(),
            std::collections::BTreeSet::from(["context7", "github", "google-workspace"])
        );
    }

    #[test]
    fn cleanup_retries_only_its_plugin_and_migrates_old_context7_records() {
        let f = Fixture::new();
        f.edit_plugin("context7", Action::Install, None, None)
            .unwrap();
        f.edit_plugin(
            "context7",
            Action::CredentialSave,
            Some("fixture-context-key"),
            None,
        )
        .unwrap();
        f.vault.failed_purge.set(true);
        let removed = f
            .edit_plugin("context7", Action::Uninstall, None, None)
            .unwrap();
        assert_eq!(item(&removed, "context7")["cleanupPending"], true);
        assert_eq!(item(&removed, "context7")["installed"], false);
        let other = f
            .edit_plugin("github", Action::Install, None, None)
            .unwrap();
        assert_eq!(item(&other, "github")["status"], "needs_setup");
        f.finish_github(&f.version()).unwrap();
        f.vault.failed_purge.set(false);
        f.edit_plugin("github", Action::Disable, None, None)
            .unwrap();
        assert_eq!(f.vault.records.borrow().len(), 2); // GitHub edit did not clear Context7.
        f.edit_plugin("context7", Action::Uninstall, None, None)
            .unwrap();
        assert_eq!(
            f.vault.records.borrow().values().collect::<Vec<_>>(),
            vec!["device-access"]
        );
        assert!(plugins::by_id("github").unwrap().skill_present(&f.root));
        let legacy = serde_json::from_value::<plugins::PluginSettings>(json!({
            "installed":{},"cleanup_pending":true,"retired_credentials":["mcp-bearer-legacy"]
        }))
        .unwrap();
        assert!(legacy.cleanup["context7"].remove_package);
        assert_eq!(
            legacy.cleanup["context7"].retired_bearers,
            ["mcp-bearer-legacy"]
        );
        assert!(
            serde_json::to_value(legacy)
                .unwrap()
                .get("cleanup_pending")
                .is_none()
        );
    }

    #[test]
    fn github_issues_scope_is_visible_before_sign_in_but_does_not_admit_calls() {
        let f = Fixture::new();
        f.edit_plugin("github", Action::Install, None, None)
            .unwrap();
        f.edit_plugin(
            "github",
            Action::SetOptions,
            None,
            Some(PluginOptions {
                toolsets: Some(vec![clew::mcp::McpGitHubToolset::Issues]),
                ..Default::default()
            }),
        )
        .unwrap();
        let doc = f.current();
        assert!(
            !effective_mcp(&doc, Some(&f.root))
                .servers
                .contains_key("clew_github")
        );
        let directory = serde_json::to_value(directory_hints(&doc, &f.root, &f.vault)).unwrap();
        let row = &directory[0];
        assert_eq!(row["server"], "clew_github");
        assert_eq!(row["status"], "authentication_required");
        assert_eq!(row["toolsets"], json!(["issues"]));
        assert_eq!(row["available_tools"], 0);
        assert_eq!(row["account_lookup_available"], false);
        assert!(!row.to_string().contains("https://"));
        f.finish_github(&f.version()).unwrap();
        let doc = f.current();
        assert!(directory_hints(&doc, &f.root, &f.vault).is_empty());
        let live = effective_mcp(&doc, Some(&f.root));
        assert!(
            live.servers["clew_github"]
                .enabled_tools
                .iter()
                .any(|tool| tool == "get_me")
        );
        f.edit_plugin("github", Action::Disable, None, None)
            .unwrap();
        let doc = f.current();
        assert!(directory_hints(&doc, &f.root, &f.vault).is_empty());
        assert!(
            !effective_mcp(&doc, Some(&f.root))
                .servers
                .contains_key("clew_github")
        );
    }

    #[test]
    fn oauth_plugin_directory_reports_signed_out_and_reauthorization_only() {
        let f = Fixture::new();
        f.edit_plugin("notion", Action::Install, None, None)
            .unwrap();
        f.edit_plugin("context7", Action::Install, None, None)
            .unwrap();
        let doc = f.current();
        for status in [
            AuthorizationStatus::SignedOut,
            AuthorizationStatus::ReauthorizationRequired,
        ] {
            f.vault.oauth_status.set(Some(status));
            let hints = serde_json::to_value(directory_hints(&doc, &f.root, &f.vault)).unwrap();
            let rows = hints.as_array().unwrap();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0]["server"], "clew_notion");
            assert_eq!(rows[0]["status"], "authentication_required");
            assert_eq!(rows[0]["available_tools"], 0);
            assert!(!rows[0].to_string().contains("https://"));
        }
        for status in [
            AuthorizationStatus::Authorized,
            AuthorizationStatus::Unavailable,
        ] {
            f.vault.oauth_status.set(Some(status));
            assert!(directory_hints(&doc, &f.root, &f.vault).is_empty());
        }
        f.vault
            .oauth_status
            .set(Some(AuthorizationStatus::SignedOut));
        f.edit_plugin("notion", Action::Disable, None, None)
            .unwrap();
        assert!(directory_hints(&f.current(), &f.root, &f.vault).is_empty());
    }

    #[test]
    fn option_projection_toggles_only_named_tools_rejects_sensitive_values_and_keeps_credentials() {
        use clew::mcp::McpGitHubToolset;
        let f = Fixture::new();
        let installed = f
            .edit_plugin("github", Action::Install, None, None)
            .unwrap();
        let github = item(&installed, "github");
        let options = github["options"].as_array().unwrap();
        assert_eq!(options[0]["id"], "readonly");
        assert_eq!(options[0]["kind"], "toggle");
        assert_eq!(options[0]["value"], true);
        assert_eq!(options[0]["labelZh"], "只读模式");
        assert_eq!(options[1]["id"], "toolsets");
        assert_eq!(
            options[1]["value"],
            json!(["repos", "issues", "pull_requests"])
        );
        assert_eq!(options[1]["choices"][1]["labelZh"], "Issue");
        assert_eq!(options[1]["choices"][2]["labelZh"], "PR");
        assert_eq!(github["diagnostic"], "plugin_credential_required");
        f.finish_github(&f.version()).unwrap();
        let previous = f.current();
        let reference = bearer(&previous.mcp.servers["clew_github"]).unwrap();
        let mut legacy = previous.clone();
        let tools = &mut legacy
            .mcp
            .servers
            .get_mut("clew_github")
            .unwrap()
            .enabled_tools;
        assert!(tools.iter().any(|name| name == "get_me"));
        tools.retain(|name| name != "get_me");
        let upgraded = effective_mcp(&legacy, Some(&f.root));
        assert_eq!(
            upgraded.servers["clew_github"],
            previous.mcp.servers["clew_github"]
        );
        legacy
            .mcp
            .servers
            .get_mut("clew_github")
            .unwrap()
            .enabled_tools
            .push("issue_write".into());
        assert!(
            !effective_mcp(&legacy, Some(&f.root))
                .servers
                .contains_key("clew_github")
        );
        let changes = PluginOptions {
            readonly: Some(false),
            toolsets: Some(vec![McpGitHubToolset::Issues]),
            ..Default::default()
        };
        f.edit_plugin("github", Action::SetOptions, None, Some(changes))
            .unwrap();
        let doc = f.current();
        let row = &doc.mcp.servers["clew_github"];
        assert_eq!(bearer(row), Some(reference));
        assert!(row.enabled_tools.contains(&"issue_write".to_owned()));
        assert!(row.enabled_tools.iter().any(|name| name == "get_me"));
        assert!(
            !row.enabled_tools
                .iter()
                .any(|name| name == "search_repositories")
        );
        let mut old_issues = doc.clone();
        old_issues
            .mcp
            .servers
            .get_mut("clew_github")
            .unwrap()
            .enabled_tools
            .retain(|name| name != "get_me");
        assert_eq!(
            &effective_mcp(&old_issues, Some(&f.root)).servers["clew_github"],
            row
        );
        assert!(
            !row.enabled_tools
                .contains(&"create_pull_request".to_owned())
        );
        let changes = PluginOptions {
            readonly: Some(true),
            ..Default::default()
        };
        f.edit_plugin("github", Action::SetOptions, None, Some(changes))
            .unwrap();
        let doc = f.current();
        let row = &doc.mcp.servers["clew_github"];
        assert_eq!(
            row.plugin_headers.as_ref().unwrap().toolsets,
            vec![McpGitHubToolset::Issues]
        );
        assert!(!row.enabled_tools.contains(&"issue_write".to_owned()));
        for bad in [
            json!({"Authorization":"Bearer forbidden"}),
            json!({"toolsets":["empty-header"]}),
        ] {
            assert!(serde_json::from_value::<PluginOptions>(bad).is_err());
        }
        let duplicate = PluginOptions {
            toolsets: Some(vec![McpGitHubToolset::Repos, McpGitHubToolset::Repos]),
            ..Default::default()
        };
        assert_eq!(
            f.edit_plugin("github", Action::SetOptions, None, Some(duplicate)),
            Err("invalid_plugin_edit")
        );
        f.edit_plugin("notion", Action::Install, None, None)
            .unwrap();
        let stale = PluginOptions {
            readonly: Some(false),
            ..Default::default()
        };
        let update = f
            .edit_plugin("notion", Action::SetOptions, None, Some(stale))
            .unwrap();
        assert!(
            item(&update, "notion")["mcp"]["enabledTools"]
                .as_array()
                .unwrap()
                .contains(&json!("notion-update-page"))
        );
    }

    #[test]
    fn github_partial_schema_check_retains_usable_tools_and_names_exclusions() {
        use clew::mcp::{
            McpProbeCleanup, McpProbeReport, McpProbeStatus, McpProbeTool, SchemaDiagnostic,
        };
        let f = Fixture::new();
        f.edit_plugin("github", Action::Install, None, None)
            .unwrap();
        f.finish_github(&f.version()).unwrap();
        let base = load(&f.store, None).unwrap();
        let report = McpProbeReport {
            status: McpProbeStatus::Available,
            resources: None,
            code: None,
            cleanup: McpProbeCleanup::TransportClosed,
            tools: vec![
                McpProbeTool {
                    description: None,
                    name: "get_file_contents".into(),
                    schema_supported: true,
                    schema_diagnostic: None,
                },
                McpProbeTool {
                    description: None,
                    name: "list_commits".into(),
                    schema_supported: false,
                    schema_diagnostic: Some(SchemaDiagnostic {
                        code: "schema_invalid",
                        path: "/properties".into(),
                    }),
                },
            ],
        };
        let result = view(
            &base,
            &f.root,
            Some(("github", Check::Probe(&report))),
            &f.vault,
        )
        .unwrap();
        let github = item(&result, "github");
        assert_eq!(github["mcpStatus"], "connected");
        assert_eq!(github["diagnostic"], "McpPartialTools");
        assert!(github["toolDiagnostics"].as_array().unwrap().iter().any(|t|t["name"]=="list_commits" && t["diagnostic"]["code"]=="schema_invalid"));
        assert!(
            github["toolDiagnostics"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t["diagnostic"]["code"] == "tool_not_listed")
        );
    }

    #[test]
    fn mock_oauth_and_confirmed_401_report_expired_while_skills_stay_mounted() {
        let f = Fixture::new();
        f.edit_plugin("notion", Action::Install, None, None)
            .unwrap();
        let base = load(&f.store, None).unwrap();
        assert_eq!(
            item(&view(&base, &f.root, None, &f.vault).unwrap(), "notion")["authorization"],
            "signedOut"
        );
        f.vault
            .oauth_status
            .set(Some(AuthorizationStatus::Authorized));
        let response = view(
            &base,
            &f.root,
            Some(("notion", Check::AuthExpired)),
            &f.vault,
        )
        .unwrap();
        assert_eq!(item(&response, "notion")["status"], "auth_expired");
        assert_eq!(item(&response, "notion")["authorization"], "expired");
        assert_eq!(item(&response, "notion")["skillStatus"], "mounted");
        let failed = clew::mcp::McpProbeReport {
            status: clew::mcp::McpProbeStatus::PolicyDenied,
            tools: vec![],
            resources: None,
            code: Some("McpAccessDenied"),
            cleanup: clew::mcp::McpProbeCleanup::NotStarted,
        };
        let other = view(
            &base,
            &f.root,
            Some(("notion", Check::Probe(&failed))),
            &f.vault,
        )
        .unwrap();
        assert_eq!(item(&other, "notion")["authorization"], "authorized");
        assert_eq!(item(&other, "notion")["toolDiagnostics"], json!([]));
        f.vault
            .oauth_status
            .set(Some(AuthorizationStatus::ReauthorizationRequired));
        assert_eq!(
            item(&view(&base, &f.root, None, &f.vault).unwrap(), "notion")["status"],
            "auth_expired"
        );
    }
    #[test]
    fn a_plugin_oauth_claim_cannot_acquire_a_manual_same_id() {
        let f = Fixture::new();
        let notion = plugins::by_id("notion").unwrap();
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        let mut row = server(
            notion,
            &PluginInstall::default(),
            McpTransport::OAuthHttp(OAuthConfig::default()),
        );
        row.owner = McpOwner::Manual;
        row.url = "https://elsewhere.example/mcp".into();
        doc.mcp.servers.insert(notion.server.into(), row);
        save(&f.store, &base, &doc).unwrap();
        let response = f
            .edit_plugin(notion.id, Action::Install, None, None)
            .unwrap();
        assert_eq!(
            item(&response, notion.id)["diagnostic"],
            "plugin_mcp_owner_conflict"
        );
        assert_eq!(
            verify_oauth_claim(&f.store, &f.root, &f.version(), notion.id, notion.server),
            Err("plugin_mcp_owner_conflict")
        );
        assert_eq!(
            verify_oauth_claim(&f.store, &f.root, &f.version(), notion.id, "unknown"),
            Err("invalid_plugin_edit")
        );
        f.edit_plugin(notion.id, Action::Uninstall, None, None)
            .unwrap();
        let doc = f.current();
        assert!(doc.mcp.servers[notion.server].owner.is_manual());
        assert_eq!(
            doc.mcp.servers[notion.server].url,
            "https://elsewhere.example/mcp"
        );
    }
    #[test]
    fn oauth_cleanup_keeps_its_exact_lane_reserved_until_native_purge_finishes() {
        let f = Fixture::new();
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        doc.plugins.cleanup.insert(
            "notion".into(),
            clew::plugins::Cleanup {
                retire_oauth: true,
                ..Default::default()
            },
        );
        save(&f.store, &base, &doc).unwrap();
        let add = || crate::mcp_management::Edit::Add {
            id: "clew_notion".into(),
            destination: crate::mcp_management::Destination::StreamableHttp {
                url: "https://elsewhere.example/mcp".into(),
                oauth: None,
            },
        };
        assert_eq!(
            crate::mcp_management::apply(&f.store, &f.version(), add())
                .unwrap_err()
                .code(),
            "mcp_plugin_managed"
        );
        f.edit_plugin("notion", Action::Uninstall, None, None)
            .unwrap();
        crate::mcp_management::apply(&f.store, &f.version(), add()).unwrap();
    }
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn guided_write_toggles_keep_current_authorization_and_restore_only_proven_tools() {
        use clew::mcp::McpGuidedCliReceipt;
        const ISOLATED_AUTH: &str = "CLEW_GUIDED_TEST_AUTH_FIXTURE";
        // The production metadata check resolves a platform home. Isolate it
        // in a child so the test does not touch a real account or process env.
        if std::env::var_os(ISOLATED_AUTH).is_none() {
            let home = tempfile::tempdir().unwrap();
            let home_path = home.path().canonicalize().unwrap();
            #[cfg(windows)]
            let home_path = dunce::simplified(&home_path).to_path_buf();
            let auth = if cfg!(windows) {
                home_path.join("gwscli")
            } else {
                home_path.join("Library/Application Support/gwscli")
            };
            fs::create_dir_all(&auth).unwrap();
            for file in ["client_credentials.json", "token.json"] {
                fs::write(auth.join(file), b"synthetic metadata only").unwrap();
            }
            let output = std::process::Command::new(std::env::current_exe().unwrap())
                .args([
                    "--exact",
                    "plugin_management::tests::guided_write_toggles_keep_current_authorization_and_restore_only_proven_tools",
                    "--nocapture",
                ])
                .env("HOME", &home_path)
                .env("APPDATA", &home_path)
                .env(ISOLATED_AUTH, &auth)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}",
                String::from_utf8_lossy(&output.stderr)
            );
            assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
            return;
        }

        let f = Fixture::new();
        let plugin = plugins::by_id("google-workspace").unwrap();
        f.edit_plugin(plugin.id, Action::Install, None, None)
            .unwrap();
        let receipt = |drive, gmail| McpGuidedCliReceipt {
            executable: f.root.path().join(if cfg!(windows) {
                "gwscli.exe"
            } else {
                "gwscli"
            }),
            sha256: "a".repeat(64),
            auth_fingerprint: Some(McpGuidedCliReceipt::local_auth_fingerprint().unwrap()),
            can_drive_write: drive,
            can_gmail_write: gmail,
        };
        let adopt = |value| {
            let base = load(&f.store, None).unwrap();
            let mut next = document(&base).unwrap().clone();
            project(&mut next, plugin, Some(McpTransport::GuidedLocalCli(value)));
            let base = save(&f.store, &base, &next).unwrap();
            view(&base, &f.root, None, &f.vault).unwrap()
        };
        let set = |options| {
            f.edit_plugin(plugin.id, Action::SetOptions, None, Some(options))
                .unwrap()
        };
        let reads = vec![
            "search_files",
            "read_file_content",
            "search_threads",
            "get_thread",
        ];
        let original = receipt(Some(true), Some(false));
        let ready = adopt(original.clone());
        assert_eq!(
            item(&ready, plugin.id)["guided"]["writeState"],
            json!({"drive":"readOnly","gmail":"readOnly"})
        );
        assert_eq!(item(&ready, plugin.id)["mcp"]["enabledTools"], json!(reads));

        let selected = set(PluginOptions {
            drive_write: Some(true),
            gmail_write: Some(true),
            ..Default::default()
        });
        let enabled = item(&selected, plugin.id);
        assert_eq!(enabled["status"], "ready");
        assert_eq!(
            enabled["guided"]["writeState"],
            json!({"drive":"writable","gmail":"scopeInsufficient"})
        );
        assert_eq!(
            enabled["mcp"]["enabledTools"],
            json!([
                "search_files",
                "read_file_content",
                "create_file",
                "upload_file",
                "search_threads",
                "get_thread"
            ])
        );
        let effective = effective_mcp(&f.current(), Some(&f.root));
        assert_eq!(
            guided_receipt(&effective.servers[plugin.server]),
            Some(&original)
        );

        let readonly = set(PluginOptions {
            drive_write: Some(false),
            ..Default::default()
        });
        assert_eq!(
            item(&readonly, plugin.id)["mcp"]["enabledTools"],
            json!(reads)
        );
        let legacy = adopt(receipt(None, None));
        assert_eq!(
            item(&legacy, plugin.id)["guided"]["writeState"],
            json!({"drive":"readOnly","gmail":"recheck"})
        );
        assert_eq!(
            item(&legacy, plugin.id)["mcp"]["enabledTools"],
            json!(reads)
        );
        let upgraded = adopt(receipt(Some(true), Some(true)));
        assert_eq!(
            item(&upgraded, plugin.id)["guided"]["writeState"],
            json!({"drive":"readOnly","gmail":"writable"})
        );
        assert_eq!(
            item(&upgraded, plugin.id)["mcp"]["enabledTools"],
            json!([
                "search_files",
                "read_file_content",
                "search_threads",
                "get_thread",
                "create_draft",
                "send_message",
                "reply"
            ])
        );

        let auth = std::path::PathBuf::from(std::env::var_os(ISOLATED_AUTH).unwrap());
        fs::rename(auth.join("token.json"), auth.join("previous.json")).unwrap();
        fs::write(auth.join("token.json"), b"synthetic metadata only").unwrap();
        assert!(
            !effective_mcp(&f.current(), Some(&f.root))
                .servers
                .contains_key(plugin.server)
        );
        let stale = view(&load(&f.store, None).unwrap(), &f.root, None, &f.vault).unwrap();
        assert_eq!(
            item(&stale, plugin.id)["guided"]["diagnostic"],
            "guided_auth_changed"
        );
        assert_eq!(
            item(&stale, plugin.id)["guided"]["writeState"]["gmail"],
            "recheck"
        );

        let service_changed = set(PluginOptions {
            gmail: Some(false),
            ..Default::default()
        });
        assert!(owned_mcp(&f.current(), plugin).is_none());
        assert_eq!(
            item(&service_changed, plugin.id)["guided"]["writeState"]["gmail"],
            "disabled"
        );
    }

    #[test]
    fn guided_install_mounts_skill_without_process_and_narrows_tools_via_explicit_enrollment() {
        use clew::mcp::McpGuidedCliReceipt;
        let f = Fixture::new();
        let plugin = plugins::by_id("google-workspace").unwrap();
        let ready = || plugin.skill_present(&f.root);
        let app = || load(&f.store, None).unwrap();
        let state = f
            .edit_plugin(plugin.id, Action::Install, None, None)
            .unwrap();
        let visible = item(&state, plugin.id);
        assert_eq!(visible["status"], "needs_setup");
        assert_eq!(visible["guided"]["state"], "notChecked");
        assert_eq!(visible["skillStatus"], "mounted");
        assert!(ready());
        assert!(owned_mcp(&f.current(), plugin).is_none());
        assert!(
            !effective_mcp(&f.current(), Some(&f.root))
                .servers
                .contains_key(plugin.server)
        );
        assert_eq!(
            f.edit_plugin(
                plugin.id,
                Action::CredentialSave,
                Some("not-a-plugin-credential"),
                None
            ),
            Err("invalid_plugin_edit")
        );

        // Take the same pure projection as a successful explicit readiness probe.
        let base = app();
        let mut next = document(&base).unwrap().clone();
        let receipt = McpGuidedCliReceipt {
            executable: f._tmp.path().join(if cfg!(windows) {
                "gwscli.exe"
            } else {
                "gwscli"
            }),
            sha256: "a".repeat(64),
            auth_fingerprint: Some("0".repeat(64)),
            can_drive_write: None,
            can_gmail_write: None,
        };
        project(
            &mut next,
            plugin,
            Some(McpTransport::GuidedLocalCli(receipt)),
        );
        let saved = save(&f.store, &base, &next).unwrap();
        let state = view(&saved, &f.root, None, &f.vault).unwrap();
        let visible = item(&state, plugin.id);
        assert_eq!(visible["status"], "needs_setup");
        assert_eq!(visible["guided"]["diagnostic"], "guided_auth_changed");
        assert_eq!(visible["mcp"]["transport"], "guided_cli");
        assert!(visible["mcp"].get("endpoint").is_none());
        assert!(!visible.to_string().contains("sha256"));
        let configured = f.current();
        assert!(
            !effective_mcp(&configured, Some(&f.root))
                .servers
                .contains_key(plugin.server)
        );
        assert_eq!(
            configured.mcp.servers[plugin.server].enabled_tools,
            vec![
                "search_files",
                "read_file_content",
                "search_threads",
                "get_thread"
            ]
        );
        f.edit_plugin(plugin.id, Action::Disable, None, None)
            .unwrap();
        assert!(
            !effective_mcp(&f.current(), Some(&f.root))
                .servers
                .contains_key(plugin.server)
        );
        f.edit_plugin(plugin.id, Action::Enable, None, None)
            .unwrap();
        assert!(
            !effective_mcp(&f.current(), Some(&f.root))
                .servers
                .contains_key(plugin.server)
        );
        let only_drive = PluginOptions {
            gmail: Some(false),
            ..Default::default()
        };
        let changed = f
            .edit_plugin(plugin.id, Action::SetOptions, None, Some(only_drive))
            .unwrap();
        let visible = item(&changed, plugin.id);
        assert_eq!(visible["status"], "needs_setup");
        assert_eq!(visible["guided"]["loginCommand"], "gwscli auth login drive");
        assert_eq!(
            visible["mcp"]["enabledTools"],
            json!(["search_files", "read_file_content"])
        );
        assert!(owned_mcp(&f.current(), plugin).is_none());
        assert!(ready());
        let all_off = PluginOptions {
            drive: Some(false),
            ..Default::default()
        };
        assert_eq!(
            f.edit_plugin(plugin.id, Action::SetOptions, None, Some(all_off)),
            Err("invalid_plugin_edit")
        );
    }
}

#[cfg(test)]
mod m4_tests;
