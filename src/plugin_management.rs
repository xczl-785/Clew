//! Catalog-owned desired state, local package lifecycle, and runtime MCP projection.
use crate::{
    app_config::ConfigFile,
    config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind},
    github_device,
    mcp_auth::{AuthorizationStatus, McpAuthVault},
};
use clew::{
    TurnCancellation,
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

mod agent;
pub(crate) use agent::agent_management;
pub(crate) mod catalog;
mod external;
#[cfg(test)]
mod m4_tests;
mod portable;
pub(crate) use external::{
    AuthAction as ExternalAuthAction, authority as external_mcp_authority,
    edit_auth as external_edit_auth, install as external_install, preview as external_preview,
    probe as external_probe, probe_candidate as external_probe_candidate,
    registry as external_registry, set_tools as external_set_tools,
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
    RetryCleanup,
    Restore,
    CredentialSave,
    CredentialClear,
    SetOptions,
    #[serde(rename = "oauth_disconnect")]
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
// Long-running work owns only its plugin, not unrelated UI/model settings.
fn plugin_state(doc: &ConfigFile, id: &str) -> Value {
    let servers: std::collections::BTreeMap<_, _> = doc.mcp.servers.iter()
        .filter(|(_, row)| matches!(&row.owner, McpOwner::Plugin(owner) | McpOwner::ExternalPlugin(owner) if owner == id))
        .collect();
    json!({"installed": doc.plugins.installed.get(id),
        "external": doc.plugins.external.get(id), "cleanup": doc.plugins.cleanup.get(id),
        "servers": servers})
}

fn load_plugin_current(
    store: &ConfigStore,
    before: &ConfigSnapshot,
    id: &str,
) -> Result<ConfigSnapshot, &'static str> {
    let current = load(store, None)?;
    if plugin_state(document(before)?, id) != plugin_state(document(&current)?, id) {
        return Err("version_conflict");
    }
    Ok(current)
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
        AuthKind::GoogleWorkspace => None, // The managed row is created only after explicit readiness checks.
        _ => Some(McpTransport::StreamableHttp),
    }
}
fn server(plugin: &Builtin, wanted: &PluginInstall, transport: McpTransport) -> McpServerConfig {
    let enabled_tools = match &transport {
        McpTransport::GoogleWorkspace(receipt) => plugin
            .tools_with_workspace_write(
                &wanted.options,
                receipt.can_drive_write,
                receipt.can_gmail_write,
            )
            .into_iter()
            .filter(|name| receipt.allows(name))
            .collect(),
        _ => plugin.tools(&wanted.options),
    };
    McpServerConfig {
        trust_read_only_hints: false,
        invalid_config: None,
        owner: McpOwner::Plugin(plugin.id.into()),
        enabled: wanted.enabled
            && (plugin.auth != AuthKind::GoogleWorkspace || !enabled_tools.is_empty())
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
        AuthKind::GoogleWorkspace => {
            matches!(transport, McpTransport::GoogleWorkspace(b) if !b.id.is_empty())
        }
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
        || row.invalid_config.is_some()
        || !plugin.options_valid(&wanted.options)
        || !valid_transport(plugin, &row.transport)
    {
        return None;
    }
    let expected = server(plugin, wanted, row.transport.clone());
    if row.enabled == expected.enabled
        && row.url == expected.url
        && row.transport == expected.transport
        && row.plugin_headers == expected.plugin_headers
        && row.denied_tools == expected.denied_tools
        && !row.allow_resources
        && row
            .enabled_tools
            .iter()
            .all(|name| expected.enabled_tools.contains(name))
    {
        // Preserve the existing explicit get_me migration for GitHub's historical
        // context toolset; do not implicitly add other newly catalogued tools.
        if matches!(plugin.settings, SettingsKind::GitHub) {
            let mut prior = expected.enabled_tools.clone();
            prior.retain(|name| name != "get_me");
            if row.enabled_tools == prior {
                return Some(expected);
            }
        }
        let mut compatible = expected;
        compatible.enabled_tools = row.enabled_tools.clone();
        return Some(compatible);
    }
    None
}
fn valid_projection(doc: &ConfigFile, plugin: &Builtin, row: &McpServerConfig) -> bool {
    checked_projection(doc, plugin, row).is_some()
}
fn google_binding(row: &McpServerConfig) -> Option<&clew::mcp::GoogleBinding> {
    match &row.transport {
        McpTransport::GoogleWorkspace(receipt) => Some(receipt),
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
                    || google_binding(row).is_some_and(|r| r.id.is_empty())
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
                AuthKind::GithubDevice => active_bearer(plugin, &row).is_none_or(|reference| {
                    vault.bearer_status(plugin, reference)
                        == AuthorizationStatus::ReauthorizationRequired
                }),
                AuthKind::Oauth => oauth_requires_sign_in(plugin.server, &row, vault),
                AuthKind::GoogleWorkspace => {
                    matches!(vault.google_status(google_binding(&row)), Ok((_, None)))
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
        let credential=mcp.and_then(|row|active_bearer(plugin,row));
        let has_bearer=credential.is_some();
        let bearer_status=credential.map(|reference|vault.bearer_status(plugin,reference));
        let (google,auth)=match plugin.auth {
            AuthKind::Oauth if valid => (None,mcp.and_then(|row|OAuthBinding::for_server(plugin.server,row).ok().flatten())
                .map(|binding|vault.status(&binding))),
            AuthKind::GoogleWorkspace => {
                let setup=if installed.is_some() {vault.google_status(mcp.and_then(google_binding))} else {Ok((false,None))};
                match setup {
                    Ok(data)=>(Some(data),None),
                    Err(_)=>(Some((false,None)),Some(AuthorizationStatus::Unavailable)),
                }
            }
            AuthKind::GithubDevice => (None,bearer_status),
            _ => (None,None),
        };
        let auth_expired=matches!(check,Some(Check::AuthExpired)) || auth.or(bearer_status)==Some(AuthorizationStatus::ReauthorizationRequired);
        let no_setup=match plugin.auth {
            AuthKind::GithubDevice=>!has_bearer,
            AuthKind::Oauth=>auth==Some(AuthorizationStatus::SignedOut),
            AuthKind::OptionalKey | AuthKind::GoogleWorkspace=>false,
        };
        let skill_ready=installed.is_some() && plugin.skill_present(root);
        let skill_disabled=doc.skills.disabled.iter().any(|p| plugins::same_skill_path(p, &plugin.skill_root(root).join("SKILL.md")));
        let skill_status=if installed.is_none() {"not_installed"} else if !enabled || skill_disabled {"disabled"} else if skill_ready {"mounted"} else {"error"};
        let (mcp_status,diagnostic)=if installed.is_none() {("unavailable",None)}
            else if !enabled {("disabled",None)}
            else if collision {("error",Some("plugin_mcp_owner_conflict"))}
            else if !package_ready {("error",Some("plugin_mcp_package_invalid"))}
            else if auth==Some(AuthorizationStatus::Unavailable) {("error",Some(if McpAuthVault::supported() {"plugin_credential_unavailable"} else {"plugin_oauth_platform_unsupported"}))}
            else if let Some((_,email))=&google {
                if email.is_some() && valid && mcp.is_some_and(|r| !r.enabled_tools.is_empty()) {("ready",None)}
                else {("needs_setup",None)}
            }
            else if !valid {("error",Some(if mcp.is_none() {"plugin_mcp_owner_conflict"} else {"plugin_mcp_package_invalid"}))}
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
        let authorization=auth.map(|auth|if auth_expired && auth!=AuthorizationStatus::Unavailable {"expired"} else {match auth {
            AuthorizationStatus::SignedOut=>"signedOut",AuthorizationStatus::Authorized=>"authorized",
            AuthorizationStatus::ReauthorizationRequired=>"expired",AuthorizationStatus::Unavailable=>"unavailable",
        }});
        let current=mcp.filter(|_|enabled&&valid&&google.as_ref().is_some_and(|(_,email)|email.is_some()));
        let mcp_view=if google.is_some() {json!({"id":plugin.server,"transport":"google","enabledTools":current.map(|row|row.enabled_tools.clone()).unwrap_or_default()})}else{json!({"id":plugin.server,"transport":"streamable_http","endpoint":plugin.endpoint,"enabledTools":plugin.tools(options)})};
        let guide=google.map(|(client,email)|json!({"hasClient":client,"email":email,"callback":clew::mcp::oauth::google::CALLBACK,
        "drive":current.and_then(google_binding).is_some_and(|b|b.drive),"gmail":current.and_then(google_binding).is_some_and(|b|b.gmail),
        "writeState":{"drive":if current.and_then(google_binding).is_some_and(|b|b.can_drive_write){"ready"}else{"needsAuthorization"},
        "gmail":if current.and_then(google_binding).is_some_and(|b|b.can_gmail_write){"ready"}else{"needsAuthorization"}}}));
        json!({"id":plugin.id,"name":plugin.name,"source":"builtin","icon":plugin.icon,"description":plugin.description,
            "descriptionZh":plugin.description_zh,"version":plugin.version,"homepage":plugin.homepage,
            "authKind":plugin.auth,"options":options_view(plugin,options),"localCli":plugin.local_cli,
            "status":status,"installed":installed.is_some(),"enabled":enabled,"hasCredential":has_bearer
                || matches!(auth,Some(AuthorizationStatus::Authorized|AuthorizationStatus::ReauthorizationRequired)),
            "authorization":authorization,"cleanupPending":cleanup.is_some(),
            "githubDeviceLogin":plugin.id=="github" && McpAuthVault::supported() && github_device::client_id().is_some(),
            "githubDeviceConnected":plugin.auth==AuthKind::GithubDevice && auth==Some(AuthorizationStatus::Authorized) && !auth_expired,
            "mcpStatus":mcp_status,"skillStatus":skill_status,
            "diagnostic":if cleanup.is_some() {Some("plugin_cleanup_pending")} else {diagnostic},
            "mcp":mcp_view,"google":guide,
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
    let diagnostics: Vec<_> = doc
        .plugins
        .invalid
        .keys()
        .map(|entry| {
            json!({
                "entry": entry.chars().filter(|c| !c.is_control()).take(160).collect::<String>(),
                "code": "invalid_plugin_configuration"
            })
        })
        .collect();
    Ok(json!({"version":base.desktop_revision(),"items":items,"diagnostics":diagnostics}))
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
// Only an already owned, broken snapshot may be replaced in place. New
// versions have distinct directories and switch through the configuration.
#[cfg(any(windows, test))]
fn windows_file_retry_delay(error: &std::io::Error, attempt: u32) -> Option<Duration> {
    (matches!(error.raw_os_error(), Some(5 | 32 | 33)) && attempt < 5)
        .then(|| Duration::from_millis(25 << attempt))
}

fn retry_filesystem<T>(mut operation: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut attempt = 0;
    loop {
        match operation() {
            #[cfg(windows)]
            Err(error) if windows_file_retry_delay(&error, attempt).is_some() => {
                std::thread::sleep(windows_file_retry_delay(&error, attempt).unwrap_or_default());
                attempt += 1;
            }
            result => {
                let _ = &mut attempt;
                return result;
            }
        }
    }
}

fn publish_package(
    stage: tempfile::TempDir,
    target: &Path,
    repair: bool,
) -> Result<(), &'static str> {
    if !repair || !target.try_exists().map_err(|_| "plugin_write_failed")? {
        return retry_filesystem(|| fs::rename(stage.path(), target))
            .map_err(|_| "plugin_write_failed");
    }
    if !direct_dir(target) {
        return Err("protected_path");
    }
    let backup = tempfile::Builder::new()
        .prefix(".repair-")
        .tempdir_in(target.parent().ok_or("protected_path")?)
        .map_err(|_| "plugin_write_failed")?;
    let original = backup.path().join("previous");
    retry_filesystem(|| fs::rename(target, &original)).map_err(|_| "plugin_write_failed")?;
    if retry_filesystem(|| fs::rename(stage.path(), target)).is_err() {
        if retry_filesystem(|| fs::rename(&original, target)).is_err() {
            let _ = backup.keep();
        }
        return Err("plugin_write_failed");
    }
    Ok(())
}

fn install_package(
    plugin: &Builtin,
    root: &LocalDataRoot,
    repair: bool,
) -> Result<bool, &'static str> {
    if !plugin.valid_package() {
        return Err("plugin_mcp_package_invalid");
    }
    let target = plugin.directory(root);
    if fs::symlink_metadata(&target).is_ok() {
        // Finish the intent after interruption between atomic package placement and the config CAS.
        if plugin.skill_present(root) && plugin.mcp_present(root) {
            return Ok(false);
        }
        if !repair {
            return Err("plugin_directory_exists");
        }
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
        fs::write(&file, data).map_err(|_| "plugin_write_failed")?;
        if fs::read(&file).map_err(|_| "plugin_write_failed")? != data.as_bytes() {
            return Err("plugin_write_failed");
        }
    }
    publish_package(stage, &target, repair)?;
    Ok(true)
}
fn remove_package(plugin: &Builtin, root: &LocalDataRoot) -> Result<(), &'static str> {
    let target = plugin.directory(root);
    match fs::symlink_metadata(&target) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) if direct_dir(&target) => {
            retry_filesystem(|| fs::remove_dir_all(&target)).map_err(|_| "plugin_cleanup_pending")
        }
        _ => Err("plugin_cleanup_pending"),
    }
}
trait PluginCredentials {
    fn google_status(
        &self,
        _b: Option<&clew::mcp::GoogleBinding>,
    ) -> Result<(bool, Option<String>), &'static str> {
        Ok((false, None))
    }
    fn clear_google(&self) -> Result<(), &'static str> {
        Ok(())
    }

    fn create_device(&self, _grant: &github_device::Tokens) -> Result<String, &'static str> {
        Err("plugin_credential_unavailable")
    }
    fn create(&self, plugin: &Builtin, secret: &str) -> Result<String, &'static str>;
    fn clear(&self, plugin: &Builtin, reference: &str) -> Result<(), &'static str>;
    fn status(&self, _binding: &OAuthBinding) -> AuthorizationStatus {
        AuthorizationStatus::SignedOut
    }
    fn bearer_status(&self, _plugin: &Builtin, _reference: &str) -> AuthorizationStatus {
        AuthorizationStatus::Authorized
    }
    fn purge_oauth(&self, _plugin: &Builtin) -> Result<(), &'static str> {
        Ok(())
    }
}
impl PluginCredentials for McpAuthVault {
    fn google_status(
        &self,
        b: Option<&clew::mcp::GoogleBinding>,
    ) -> Result<(bool, Option<String>), &'static str> {
        Ok(match self.google_account()? {
            Some(a) => (
                true,
                a.grant.filter(|g| Some(&g.binding) == b).map(|g| g.email),
            ),
            None => (false, None),
        })
    }
    fn clear_google(&self) -> Result<(), &'static str> {
        self.purge_removed_google()
    }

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
    fn bearer_status(&self, plugin: &Builtin, reference: &str) -> AuthorizationStatus {
        let rejected = if plugin.auth == AuthKind::GithubDevice {
            self.device_rejected(plugin.server, plugin.endpoint, reference)
        } else {
            Ok(self.bearer_rejected(plugin.server, plugin.endpoint, reference))
        };
        match rejected {
            Ok(true) => AuthorizationStatus::ReauthorizationRequired,
            Ok(false) => AuthorizationStatus::Authorized,
            Err(_) => AuthorizationStatus::Unavailable,
        }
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
    if id == "google-workspace"
        && matches!(action, Action::OAuthDisconnect | Action::CredentialClear)
        && secret.is_none()
        && options.is_none()
    {
        let _lock = lifecycle_lock(root)?;
        let base = load(store, Some(version))?;
        let mut next = document(&base)?.clone();
        let plugin = plugins::by_id(id).unwrap();
        if !next.plugins.installed.contains_key(id) {
            return Err("plugin_not_installed");
        }
        if owned_mcp(&next, plugin).is_some() {
            next.mcp.servers.remove(plugin.server);
        }
        let mut account = vault.google_account()?;
        if matches!(action, Action::CredentialClear) {
            account = None
        } else if let Some(a) = &mut account {
            a.grant = None
        }
        let saved = vault.commit_google(account.as_ref(), || save(store, &base, &next))?;
        return view(&saved, root, None, &vault);
    }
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
    let before = tokio::task::spawn_blocking({
        let (store, root, version) = (store.clone(), root.clone(), version.to_owned());
        move || {
            store.ensure_writable().map_err(|_| "protected_path")?;
            let before = load(&store, Some(&version))?;
            verify_github_login(document(&before)?, &root, plugin)?;
            Ok::<_, &'static str>(before)
        }
    })
    .await
    .map_err(|_| "settings_unavailable")??;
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
    tokio::task::spawn_blocking({
        let (store, root, cancel) = (store.clone(), root.clone(), cancellation.clone());
        move || {
            if cancel.is_cancelled() {
                return Err("oauth_cancelled");
            }
            let current = load_plugin_current(&store, &before, plugin.id)?;
            // edit_with rechecks the current revision and ownership under the lifecycle lock.
            edit_with(
                &store,
                &root,
                &current.desktop_revision(),
                plugin.id,
                Edit {
                    action: Action::CredentialSave,
                    secret: Some(Credential::Device(&grant)),
                    options: None,
                },
                &McpAuthVault::system(&root, &store),
            )?;
            Ok::<_, &'static str>(())
        }
    })
    .await
    .map_err(|_| "plugin_credential_unavailable")??;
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
                install_package(plugin, root, true)?;
                if owned_mcp(old, plugin).is_some_and(|row| !valid_projection(old, plugin, row)) {
                    project(&mut next, plugin, None);
                    return view(&save(store, &base, &next)?, root, None, vault);
                }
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
            created_files = install_package(plugin, root, false)?;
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
                wanted.options = updated;
            } else {
                wanted.enabled = matches!(action, Action::Enable);
                if wanted.enabled {
                    install_package(plugin, root, true)?;
                }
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
                .retain(|path| !plugins::skill_path_within(path, &plugin.directory(root)));
        }
        Action::RetryCleanup => return settle_builtin(store, root, base, plugin, vault),
        Action::OAuthDisconnect | Action::Restore => return Err("invalid_plugin_edit"),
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
    settle_builtin(store, root, saved, plugin, vault)
}

fn settle_builtin(
    store: &ConfigStore,
    root: &LocalDataRoot,
    saved: ConfigSnapshot,
    plugin: &Builtin,
    vault: &impl PluginCredentials,
) -> Reply {
    let id = plugin.id;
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
            && !settled.plugins.installed.contains_key(id)
            && pending.retired_bearers.is_empty()
            && (plugin.auth != AuthKind::GoogleWorkspace || vault.clear_google().is_ok())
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
    _excluded_repos: &[PathBuf],
    version: &str,
    id: &str,
) -> Reply {
    let plugin = plugins::by_id(id).ok_or("invalid_plugin_edit")?;
    let base = load(store, Some(version))?;
    let doc = document(&base)?;
    let vault = McpAuthVault::system(root, store);
    if plugin.auth == AuthKind::GoogleWorkspace {
        return Err("invalid_plugin_edit");
    }
    let live = effective_mcp(doc, Some(root));
    let Some(row) = live.servers.get(plugin.server).filter(|r| owned(plugin, r)) else {
        return view(&base, root, None, &vault);
    };
    if bearer(row).is_some_and(|reference| {
        vault.bearer_status(plugin, reference) != AuthorizationStatus::Authorized
    }) {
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
    if !is_cli_install_path(&gh, &home, excluded_repos, root.path()) {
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
    use clew::RepositoryBinding;
    const ID: &str = "context7";
    const SERVER: &str = "clew_context7";
    #[test]
    fn google_partial_scopes_never_enable_writes_or_disable_other_services() {
        let f = Fixture::new();
        let plugin = plugins::by_id("google-workspace").unwrap();
        let reply = f
            .edit_plugin(plugin.id, Action::Install, None, None)
            .unwrap();
        assert_eq!(
            item(&reply, plugin.id)["google"]["callback"],
            clew::mcp::oauth::google::CALLBACK
        );
        let mut config = f.current();
        let binding = clew::mcp::GoogleBinding {
            id: "bound".into(),
            drive: false,
            gmail: true,
            can_drive_write: false,
            can_gmail_write: true,
        };
        project(
            &mut config,
            plugin,
            Some(McpTransport::GoogleWorkspace(binding)),
        );
        assert!(config.mcp.validate().is_ok());
        let row = &config.mcp.servers[plugin.server];
        assert!(row.enabled_tools.contains(&"extract_attachment".into()));
        assert!(!row.enabled_tools.contains(&"create_draft".into()));
        assert!(!row.enabled_tools.contains(&"search_files".into()));
        config
            .plugins
            .installed
            .get_mut(plugin.id)
            .unwrap()
            .options
            .gmail_write = Some(true);
        project(&mut config, plugin, None);
        assert!(
            config.mcp.servers[plugin.server]
                .enabled_tools
                .contains(&"send_message".into())
        );
        config
            .plugins
            .installed
            .get_mut(plugin.id)
            .unwrap()
            .options
            .gmail = Some(false);
        project(&mut config, plugin, None);
        assert!(!config.mcp.servers[plugin.server].enabled);
        assert!(config.mcp.validate().is_ok());
    }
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
        unreadable: Cell<bool>,
    }
    impl PluginCredentials for Vault {
        fn bearer_status(&self, _: &Builtin, _: &str) -> AuthorizationStatus {
            if self.unreadable.get() {
                AuthorizationStatus::Unavailable
            } else {
                AuthorizationStatus::Authorized
            }
        }
        fn google_status(
            &self,
            _: Option<&clew::mcp::GoogleBinding>,
        ) -> Result<(bool, Option<String>), &'static str> {
            if self.unreadable.get() {
                Err("plugin_credential_unavailable")
            } else {
                Ok((false, None))
            }
        }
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
    fn repair_preserves_builtin_choices_and_accepts_both_line_endings() {
        let f = Fixture::new();
        f.run(Action::Install, None);
        f.run(Action::CredentialSave, Some("ctx7sk-fixture"));
        let plugin = context7();
        let file = plugin.directory(&f.root).join("mcp.json");
        let text = fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
        for body in [text.clone(), text.replace('\n', "\r\n")] {
            fs::write(&file, body).unwrap();
            assert!(plugin.mcp_present(&f.root));
        }
        let before = f.version();
        fs::write(&file, "damaged").unwrap();
        fs::write(plugin.skill_root(&f.root).join("SKILL.md"), "stale").unwrap();
        let repaired = f.run(Action::Install, None);
        assert_eq!(f.version(), before);
        assert!(plugin.skill_present(&f.root) && plugin.mcp_present(&f.root));
        assert_eq!(item(&repaired, ID)["hasCredential"], true);
        f.run(Action::Disable, None);
        fs::remove_file(&file).unwrap();
        f.run(Action::Enable, None);
        assert!(plugin.mcp_present(&f.root));
    }

    #[test]
    fn retry_cleanup_retains_replacement_credential_and_installation() {
        let f = Fixture::new();
        f.run(Action::Install, None);
        f.run(Action::CredentialSave, Some("ctx7sk-original"));
        f.vault.failed_purge.set(true);
        let replaced = f.run(Action::CredentialSave, Some("ctx7sk-new"));
        assert_eq!(item(&replaced, ID)["cleanupPending"], true);
        f.vault.failed_purge.set(false);
        let cleaned = f.run(Action::RetryCleanup, None);
        assert_eq!(item(&cleaned, ID)["installed"], true);
        assert_eq!(item(&cleaned, ID)["hasCredential"], true);
        assert_eq!(item(&cleaned, ID)["cleanupPending"], false);
        assert_eq!(f.vault.records.borrow().len(), 1);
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
    fn unreadable_accounts_are_neither_connected_nor_signed_out() {
        let f = Fixture::new();
        for id in ["github", "google-workspace"] {
            f.edit_plugin(id, Action::Install, None, None).unwrap();
        }
        f.finish_github(&f.version()).unwrap();
        let base = load(&f.store, None).unwrap();
        f.vault.unreadable.set(true);
        let snapshot = view(&base, &f.root, None, &f.vault).unwrap();
        for id in ["github", "google-workspace"] {
            let plugin = item(&snapshot, id);
            assert_eq!(plugin["authorization"], "unavailable");
            assert_eq!(plugin["mcpStatus"], "error");
            assert_eq!(plugin["githubDeviceConnected"], false);
        }
        f.vault.unreadable.set(false);
        let recovered = view(&base, &f.root, None, &f.vault).unwrap();
        assert_eq!(item(&recovered, "github")["githubDeviceConnected"], true);
        assert_eq!(f.vault.records.borrow().len(), 1);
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
            stderr_tail: None,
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
            stderr_tail: None,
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
}
/// Local CLI discovery only uses the host's installation paths, never package
/// paths or renderer-supplied commands. Check aliases and final targets.
pub(crate) fn is_cli_install_path(
    candidate: &Path,
    canonical: &Path,
    excluded_repos: &[PathBuf],
    data_root: &Path,
) -> bool {
    fn under(path: &Path, root: &Path) -> bool {
        #[cfg(windows)]
        let (path, root) = (dunce::simplified(path), dunce::simplified(root));
        path.starts_with(root)
    }
    ![candidate, canonical].iter().any(|path| {
        under(path, data_root)
            || excluded_repos
                .iter()
                .any(|repo| repo.is_absolute() && under(path, repo))
    })
}

pub(crate) async fn google_login(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    cancel: &TurnCancellation,
    candidate: Option<clew::mcp::oauth::google::Client>,
    open: impl FnOnce(&str) -> Result<(), &'static str>,
) -> Reply {
    use clew::mcp::{GoogleBinding, oauth::google};
    let plugin = plugins::by_id("google-workspace").ok_or("invalid_plugin_edit")?;
    let (base, want, old) = tokio::task::spawn_blocking({
        let (store, root, version) = (store.clone(), root.clone(), version.to_owned());
        move || {
            let base = load(&store, Some(&version))?;
            let doc = document(&base)?;
            let wanted = doc
                .plugins
                .installed
                .get(plugin.id)
                .filter(|p| p.enabled && plugin.options_valid(&p.options))
                .ok_or("invalid_plugin_edit")?;
            if !plugin.mcp_present(&root)
                || doc
                    .mcp
                    .servers
                    .get(plugin.server)
                    .is_some_and(|row| !owned(plugin, row))
            {
                return Err("plugin_mcp_owner_conflict");
            }
            store.ensure_writable().map_err(|_| "protected_path")?;
            let old = McpAuthVault::system(&root, &store).google_account()?;
            let options = &wanted.options;
            let want = GoogleBinding {
                id: String::new(),
                drive: options.drive_enabled(),
                gmail: options.gmail_enabled(),
                can_drive_write: options.drive_enabled() && options.drive_write_requested(),
                can_gmail_write: options.gmail_enabled() && options.gmail_write_requested(),
            };
            Ok::<_, &'static str>((base, want, old))
        }
    })
    .await
    .map_err(|_| "plugin_credential_unavailable")??;
    let prior = old
        .as_ref()
        .and_then(|a| a.grant.as_ref())
        .map(|g| g.email.as_str());
    let replace = prior.is_some() && candidate.is_some();
    let mut client = candidate
        .or_else(|| old.as_ref().map(|a| a.client.clone()))
        .ok_or("google_invalid_client")?;
    if client.client_id.is_empty() {
        client.client_id = old
            .as_ref()
            .ok_or("google_invalid_client")?
            .client
            .client_id
            .clone();
    }
    let account = tokio::select! {biased;
    _=cancel.cancelled()=>return Err("oauth_cancelled"),
    res=tokio::time::timeout(std::time::Duration::from_secs(600),google::authorize(client,want,prior,replace,open))=>res.map_err(|_|"google_expired")??};
    tokio::task::spawn_blocking({
        let (store, root, cancel) = (store.clone(), root.clone(), cancel.clone());
        move || {
            let _lock = lifecycle_lock(&root)?;
            let current = load_plugin_current(&store, &base, plugin.id)?;
            let mut next = document(&current)?.clone();
            if cancel.is_cancelled() {
                return Err("oauth_cancelled");
            }
            project(
                &mut next,
                plugin,
                Some(McpTransport::GoogleWorkspace(
                    account
                        .grant
                        .as_ref()
                        .ok_or("google_invalid_grant")?
                        .binding
                        .clone(),
                )),
            );
            McpAuthVault::system(&root, &store)
                .commit_google(Some(&account), || save(&store, &current, &next))?;
            Ok::<_, &'static str>(())
        }
    })
    .await
    .map_err(|_| "plugin_credential_unavailable")??;
    Ok(json!({"authorized":true}))
}
