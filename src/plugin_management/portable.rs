//! Transactional merge of the portable desired state, not an install/credential shortcut.
use super::{
    PluginCredentials, Reply, active_bearer, document, external, google_binding, install_package,
    lifecycle_lock, load, owned, owned_mcp, project, remove_package, save, valid_projection, view,
};
use crate::{
    app_config::ConfigFile,
    config_store::ConfigStore,
    mcp_auth::{AuthorizationStatus, McpAuthVault},
    plugin_portable::{
        ImportDisposition, ImportPlan, ImportRow, PortableFile, PortablePlugin, PortableSource,
        PortableToolSelection,
    },
};
use clew::{
    local_data_root::LocalDataRoot,
    mcp::{McpOwner, McpTransport, oauth::OAuthBinding},
    plugins::{
        self, AuthKind, Builtin, ExternalInstall, ExternalOrigin, PluginInstall, PluginOptions,
    },
};
use serde::Serialize;
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

fn transferable(doc: &ConfigFile) -> Result<PortableFile, &'static str> {
    let mut rows = Vec::new();
    for (id, wanted) in &doc.plugins.installed {
        if plugins::by_id(id).is_some() {
            rows.push(PortablePlugin::Builtin {
                id: id.clone(),
                enabled: wanted.enabled,
                options: wanted.options.clone(),
            });
        }
    }
    for (id, wanted) in &doc.plugins.external {
        let digest = wanted.digest.clone();
        let source = match &wanted.origin {
            ExternalOrigin::Github {
                repository,
                commit,
                reference,
                subdirectory,
            } => PortableSource::Github {
                repository: repository.clone(),
                commit: commit.clone(),
                digest,
                reference: reference.clone(),
                subdirectory: subdirectory.clone(),
            },
            ExternalOrigin::Local { .. } => PortableSource::Local { digest },
        };
        let tools = wanted
            .wanted_tools
            .iter()
            .filter(|(_, t)| !t.is_empty())
            .map(|(id, tools)| PortableToolSelection {
                server_id: id.clone(),
                enabled_tools: tools.clone(),
                denied_tools: None,
            })
            .chain(
                wanted
                    .wanted_denied_tools
                    .iter()
                    .map(|(id, names)| PortableToolSelection {
                        server_id: id.clone(),
                        enabled_tools: Vec::new(),
                        denied_tools: Some(names.clone()),
                    }),
            )
            .collect();
        rows.push(PortablePlugin::External {
            id: id.clone(),
            enabled: wanted.enabled,
            source,
            tools,
        });
    }
    PortableFile::new(rows)
}

fn compatible(old: &ExternalInstall, incoming: &PortableSource) -> bool {
    // Offline import cannot validate a different package. Leave a local
    // installation active until the replacement is reviewed and staged.
    if old.materialized && old.digest != incoming.digest() {
        return false;
    }
    match (&old.origin, incoming) {
        (
            ExternalOrigin::Github {
                repository,
                commit,
                subdirectory,
                ..
            },
            PortableSource::Github {
                repository: other,
                commit: other_commit,
                subdirectory: other_path,
                ..
            },
        ) => {
            repository == other
                && subdirectory == other_path
                && (!old.materialized || commit == other_commit)
        }
        (ExternalOrigin::Local { .. }, PortableSource::Local { digest }) => &old.digest == digest,
        _ => false,
    }
}

fn blocked(doc: &ConfigFile, incoming: &PortableFile) -> BTreeMap<String, &'static str> {
    let mut blocked = BTreeMap::new();
    let mut reserved = BTreeSet::new();
    for item in incoming.entries() {
        let id = item.id();
        let reason =
            if doc.plugins.cleanup.get(id).is_some_and(|c| !c.is_empty()) {
                Some("plugin_cleanup_pending")
            } else {
                match item {
                    PortablePlugin::Builtin { .. } => {
                        let b = plugins::by_id(id).expect("portable validated builtin");
                        doc.mcp
                            .servers
                            .iter()
                            .any(|(key, row)| key.eq_ignore_ascii_case(b.server) && !owned(b, row))
                            .then_some("plugin_mcp_owner_conflict")
                    }
                    PortablePlugin::External { source, tools, .. } => {
                        let current = doc.plugins.external.get(id);
                        if id == "external"
                            || doc.mcp.servers.iter().any(|(key, row)| {
                                key.eq_ignore_ascii_case(id)
                                    && !matches!(&row.owner,McpOwner::ExternalPlugin(p) if p==id)
                            })
                        {
                            Some("plugin_id_conflict")
                        } else if current.is_some_and(|old| !compatible(old, source)) {
                            let same_publisher =
                                match (&current.expect("checked current").origin, source) {
                                    (
                                        ExternalOrigin::Github {
                                            repository,
                                            subdirectory,
                                            ..
                                        },
                                        PortableSource::Github {
                                            repository: other,
                                            subdirectory: other_path,
                                            ..
                                        },
                                    ) => repository == other && subdirectory == other_path,
                                    (
                                        ExternalOrigin::Local { .. },
                                        PortableSource::Local { .. },
                                    ) => true,
                                    _ => false,
                                };
                            Some(if same_publisher {
                                "needs_review_update"
                            } else {
                                "plugin_source_conflict"
                            })
                        } else if tools.iter().any(|t| {
                            let server = t.server_id.to_ascii_lowercase();
                            reserved.contains(&server)
                        || plugins::CATALOG.iter().any(|n|n.server.eq_ignore_ascii_case(&server))
                        || doc.mcp.servers.iter().any(|(key,row)|key.eq_ignore_ascii_case(&server)
                            && !matches!(&row.owner,McpOwner::ExternalPlugin(p) if p==id))
                        || doc.plugins.cleanup.values().flat_map(|p|&p.external_credentials)
                            .any(|t|t.server_id().eq_ignore_ascii_case(&server))
                        }) {
                            Some("plugin_mcp_owner_conflict")
                        } else {
                            reserved.extend(tools.iter().map(|t| t.server_id.to_ascii_lowercase()));
                            None
                        }
                    }
                }
            };
        if let Some(reason) = reason {
            blocked.insert(id.into(), reason);
        }
    }
    blocked
}

fn plan(doc: &ConfigFile, content: &str) -> Result<ImportPlan, &'static str> {
    let incoming = PortableFile::parse(content.as_bytes())?;
    let current = transferable(doc)?;
    Ok(incoming.diff(&current, &blocked(doc, &incoming)))
}

pub(crate) fn export(store: &ConfigStore, version: &str) -> Reply {
    let base = load(store, Some(version))?;
    let content = transferable(document(&base)?)?.to_json()?;
    Ok(json!({"version":version,"content":content}))
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Field {
    Enabled,
    Drive,
    Gmail,
    DriveWrite,
    GmailWrite,
    Readonly,
    Toolsets,
    WantedTools,
    LocalTools,
    WantedDeniedTools,
    LocalDeniedTools,
    BuiltinTools,
}

#[derive(PartialEq, Serialize)]
#[serde(untagged)]
enum DetailValue {
    Bool(bool),
    Names(Vec<String>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Detail {
    field: Field,
    #[serde(skip_serializing_if = "Option::is_none")]
    server_id: Option<String>,
    before: Option<DetailValue>,
    after: Option<DetailValue>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Prerequisite {
    PackageRequired,
    LocalToolConfirmation,
    WorkspaceCheckRequired,
    DriveWriteScopeRequired,
    GmailWriteScopeRequired,
    CredentialsRequired,
    OauthRequired,
}

fn add_detail(
    details: &mut Vec<Detail>,
    field: Field,
    server_id: Option<&str>,
    mut before: Option<DetailValue>,
    mut after: Option<DetailValue>,
) {
    if matches!(
        field,
        Field::WantedTools
            | Field::LocalTools
            | Field::WantedDeniedTools
            | Field::LocalDeniedTools
            | Field::BuiltinTools
    ) {
        for value in [&mut before, &mut after] {
            if let Some(DetailValue::Names(names)) = value {
                names.sort_unstable();
            }
        }
    }
    if before != after {
        details.push(Detail {
            field,
            server_id: server_id.map(str::to_owned),
            before,
            after,
        });
    }
}

fn project_builtin(doc: &mut ConfigFile, plugin: &Builtin, enabled: bool, options: PluginOptions) {
    doc.plugins
        .installed
        .insert(plugin.id.into(), PluginInstall { enabled, options });
    project(doc, plugin, None);
}

fn current_receipt<'a>(
    doc: &'a ConfigFile,
    plugin: &Builtin,
    root: &LocalDataRoot,
) -> Option<&'a clew::mcp::GoogleBinding> {
    owned_mcp(doc, plugin)
        .filter(|row| valid_projection(doc, plugin, row) && plugin.mcp_present(root))
        .and_then(google_binding)
        .filter(|receipt| !receipt.id.is_empty())
}

fn builtin_details(
    original: &ConfigFile,
    projected: &ConfigFile,
    root: &LocalDataRoot,
    vault: &McpAuthVault,
    plugin: &Builtin,
    enabled: bool,
    options: &PluginOptions,
    details: &mut Vec<Detail>,
) -> Vec<Prerequisite> {
    let old = original
        .plugins
        .installed
        .get(plugin.id)
        .map(|p| &p.options);
    for (field, read) in [
        (
            Field::Drive,
            (|o: &PluginOptions| o.drive) as fn(&PluginOptions) -> Option<bool>,
        ),
        (Field::Gmail, |o: &PluginOptions| o.gmail),
        (Field::DriveWrite, |o: &PluginOptions| o.drive_write),
        (Field::GmailWrite, |o: &PluginOptions| o.gmail_write),
        (Field::Readonly, |o: &PluginOptions| o.readonly),
    ] {
        // Older persisted configuration need not explicitly store defaults.
        let new = read(options);
        if new.is_none() {
            continue;
        }
        let default = matches!(field, Field::Drive | Field::Gmail | Field::Readonly);
        add_detail(
            details,
            field,
            None,
            old.map(|o| DetailValue::Bool(read(o).unwrap_or(default))),
            new.map(DetailValue::Bool),
        );
    }
    if options.toolsets.is_some() {
        let toolsets = |o: &PluginOptions| {
            DetailValue::Names(
                plugin
                    .toolsets(o)
                    .iter()
                    .filter_map(|set| serde_json::to_value(set).ok()?.as_str().map(str::to_owned))
                    .collect(),
            )
        };
        add_detail(
            details,
            Field::Toolsets,
            None,
            old.map(toolsets),
            Some(toolsets(options)),
        );
    }
    let next_receipt = current_receipt(projected, plugin, root);
    let tools = |o: &PluginOptions, receipt: Option<&clew::mcp::GoogleBinding>| {
        let mut tools = plugin.tools_with_workspace_write(
            o,
            receipt.is_some_and(|r| r.can_drive_write),
            receipt.is_some_and(|r| r.can_gmail_write),
        );
        if plugin.auth == AuthKind::GoogleWorkspace {
            tools.retain(|tool| receipt.is_some_and(|b| b.allows(tool)))
        }
        DetailValue::Names(tools)
    };
    add_detail(
        details,
        Field::BuiltinTools,
        Some(plugin.server),
        old.map(|o| tools(o, current_receipt(original, plugin, root))),
        Some(tools(options, next_receipt)),
    );
    let mut prerequisites = Vec::new();
    if enabled {
        match plugin.auth {
            AuthKind::GoogleWorkspace => {
                let current = next_receipt
                    .filter(|b| matches!(vault.google_status(Some(b)), Ok((_, Some(_)))));
                if current.is_none_or(|b| {
                    (options.drive_enabled() && !b.drive) || (options.gmail_enabled() && !b.gmail)
                }) {
                    prerequisites.push(Prerequisite::WorkspaceCheckRequired)
                }
                if let Some(b) = current {
                    if options.drive_enabled()
                        && options.drive_write_requested()
                        && !b.can_drive_write
                    {
                        prerequisites.push(Prerequisite::DriveWriteScopeRequired)
                    }
                    if options.gmail_enabled()
                        && options.gmail_write_requested()
                        && !b.can_gmail_write
                    {
                        prerequisites.push(Prerequisite::GmailWriteScopeRequired)
                    }
                }
            }
            AuthKind::Oauth => {
                let authorized = owned_mcp(projected, plugin)
                    .and_then(|row| OAuthBinding::for_server(plugin.server, row).ok().flatten())
                    .is_some_and(|binding| {
                        vault.status(&binding) == AuthorizationStatus::Authorized
                    });
                if !authorized {
                    prerequisites.push(Prerequisite::OauthRequired);
                }
            }
            AuthKind::GithubDevice | AuthKind::OptionalKey => {
                let saved = owned_mcp(projected, plugin).and_then(|row| active_bearer(plugin, row));
                if saved.is_some_and(|reference| {
                    vault.bearer_status(plugin, reference) != AuthorizationStatus::Authorized
                }) || (plugin.auth == AuthKind::GithubDevice && saved.is_none())
                {
                    prerequisites.push(Prerequisite::CredentialsRequired);
                }
            }
        }
    }
    prerequisites
}

fn is_applicable(row: &ImportRow) -> bool {
    matches!(
        row.disposition,
        ImportDisposition::Add | ImportDisposition::Update
    )
}

fn preview_row(
    row: &ImportRow,
    original: &ConfigFile,
    projected: &mut ConfigFile,
    root: &LocalDataRoot,
    vault: &McpAuthVault,
) -> serde_json::Value {
    let mut details = Vec::new();
    let mut prerequisites = Vec::new();
    if is_applicable(row) {
        let enabled = |p: &PortablePlugin| {
            DetailValue::Bool(match p {
                PortablePlugin::Builtin { enabled, .. }
                | PortablePlugin::External { enabled, .. } => *enabled,
            })
        };
        add_detail(
            &mut details,
            Field::Enabled,
            None,
            row.previous.as_ref().map(enabled),
            row.desired.as_ref().map(enabled),
        );
        match row.desired.as_ref().expect("applicable row") {
            PortablePlugin::Builtin {
                id,
                enabled,
                options,
            } => {
                let plugin = plugins::by_id(id).expect("portable validated builtin");
                project_builtin(projected, plugin, *enabled, options.clone());
                prerequisites = builtin_details(
                    original,
                    projected,
                    root,
                    vault,
                    plugin,
                    *enabled,
                    options,
                    &mut details,
                );
            }
            PortablePlugin::External {
                id,
                enabled,
                source,
                tools,
            } => {
                merge_external(
                    projected,
                    root,
                    id.clone(),
                    *enabled,
                    source.clone(),
                    tools.clone(),
                );
                let old = original.plugins.external.get(id);
                let next = &projected.plugins.external[id];
                let package = next.package(root, id);
                if *enabled && package.is_none() {
                    prerequisites.push(Prerequisite::PackageRequired);
                }
                let servers = old
                    .into_iter()
                    .flat_map(|p| {
                        p.wanted_tools
                            .keys()
                            .chain(p.granted_tools.keys())
                            .chain(p.wanted_denied_tools.keys())
                    })
                    .chain(next.wanted_tools.keys())
                    .chain(next.wanted_denied_tools.keys())
                    .collect::<BTreeSet<_>>();
                let mut requires_confirmation = false;
                for server in servers {
                    let old_wanted = old
                        .and_then(|p| p.wanted_tools.get(server))
                        .cloned()
                        .unwrap_or_default();
                    let new_wanted = next.wanted_tools.get(server).cloned().unwrap_or_default();
                    let old_denied = old.and_then(|p| p.wanted_denied_tools.get(server)).cloned();
                    let new_denied = next.wanted_denied_tools.get(server).cloned();
                    let local = |doc: &ConfigFile| {
                        doc.mcp
                            .servers
                            .get(server)
                            .filter(|r| r.enabled)
                            .and_then(|_| external::authority(doc, root, id, server))
                            .map(|r| (r.enabled_tools.clone(), r.denied_tools.clone()))
                            .unwrap_or_default()
                    };
                    let (old_local, old_local_denied) = local(original);
                    let (new_local, new_local_denied) = local(projected);
                    requires_confirmation |=
                        new_wanted.iter().any(|tool| !new_local.contains(tool))
                            || new_denied
                                .as_ref()
                                .is_some_and(|wanted| new_local_denied.as_ref() != Some(wanted));
                    if !new_local.is_empty() || new_local_denied.is_some() {
                        let mcp = &projected.mcp.servers[server];
                        let missing = match &mcp.transport {
                            McpTransport::OAuthHttp(_)
                                if OAuthBinding::for_server(server, mcp)
                                    .ok()
                                    .flatten()
                                    .is_none_or(|binding| {
                                        vault.status(&binding) != AuthorizationStatus::Authorized
                                    }) =>
                            {
                                Some(Prerequisite::OauthRequired)
                            }
                            McpTransport::BearerHttp(reference)
                                if vault.bearer_rejected(server, &mcp.url, reference) =>
                            {
                                Some(Prerequisite::CredentialsRequired)
                            }
                            _ => None,
                        };
                        if let Some(missing) =
                            missing.filter(|missing| !prerequisites.contains(missing))
                        {
                            prerequisites.push(missing);
                        }
                    }
                    add_detail(
                        &mut details,
                        Field::WantedTools,
                        Some(server),
                        Some(DetailValue::Names(old_wanted)),
                        Some(DetailValue::Names(new_wanted)),
                    );
                    add_detail(
                        &mut details,
                        Field::LocalTools,
                        Some(server),
                        Some(DetailValue::Names(old_local)),
                        Some(DetailValue::Names(new_local)),
                    );
                    add_detail(
                        &mut details,
                        Field::WantedDeniedTools,
                        Some(server),
                        old_denied.map(DetailValue::Names),
                        new_denied.map(DetailValue::Names),
                    );
                    add_detail(
                        &mut details,
                        Field::LocalDeniedTools,
                        Some(server),
                        old_local_denied.map(DetailValue::Names),
                        new_local_denied.map(DetailValue::Names),
                    );
                }
                if *enabled && requires_confirmation {
                    prerequisites.push(Prerequisite::LocalToolConfirmation);
                }
            }
        }
    }
    json!({"id":row.id,"kind":row.disposition,"reason":row.reason,"details":details,"prerequisites":prerequisites,
        "desired":row.desired,"previous":row.previous})
}

pub(crate) fn preview(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    content: &str,
) -> Reply {
    let base = load(store, Some(version))?;
    let original = document(&base)?;
    let p = plan(original, content)?;
    let vault = McpAuthVault::system(root, store);
    let mut projected = original.clone();
    let changes = p
        .rows
        .iter()
        .map(|row| preview_row(row, original, &mut projected, root, &vault))
        .collect::<Vec<_>>();
    Ok(json!({"version":version,"changes":changes}))
}

fn merge_external(
    doc: &mut ConfigFile,
    root: &LocalDataRoot,
    id: String,
    enabled: bool,
    source: PortableSource,
    tools: Vec<PortableToolSelection>,
) {
    let mut wanted_tools = BTreeMap::new();
    let mut wanted_denied_tools = BTreeMap::new();
    for selection in tools {
        if let Some(denied) = selection.denied_tools {
            wanted_denied_tools.insert(selection.server_id, denied);
        } else {
            wanted_tools.insert(selection.server_id, selection.enabled_tools);
        }
    }
    let old = doc.plugins.external.get(&id).cloned();
    let digest = source.digest().to_owned();
    let origin = match source {
        PortableSource::Github {
            repository,
            commit,
            reference,
            subdirectory,
            ..
        } => ExternalOrigin::Github {
            repository,
            commit,
            reference,
            subdirectory,
        },
        PortableSource::Local { .. } => ExternalOrigin::Local { path: None },
    };
    let mut wanted = ExternalInstall {
        recovery: None,
        origin,
        digest,
        enabled,
        materialized: false,
        wanted_tools,
        granted_tools: BTreeMap::new(),
        wanted_denied_tools,
        granted_denied_tools: BTreeMap::new(),
    };
    if let Some(old) = old {
        if old.digest == wanted.digest {
            // Same locked bytes: retain exact previously granted tools only when
            // still desired; imported names cannot add authority on this machine.
            if matches!(old.origin, ExternalOrigin::Local { .. }) {
                wanted.origin = old.origin;
            }
            wanted.materialized = old.materialized;
            wanted.recovery = old.recovery;
            for (server, tools) in &wanted.wanted_tools {
                if let Some(granted) = old.granted_tools.get(server) {
                    let keep = granted
                        .iter()
                        .filter(|name| tools.contains(name))
                        .cloned()
                        .collect::<Vec<_>>();
                    if !keep.is_empty() {
                        wanted.granted_tools.insert(server.clone(), keep);
                    }
                }
            }
            for (server, denied) in &wanted.wanted_denied_tools {
                if old.granted_denied_tools.get(server) == Some(denied) {
                    wanted
                        .granted_denied_tools
                        .insert(server.clone(), denied.clone());
                }
            }
            if let Some(package) = wanted.package(root, &id) {
                external::reproject(doc, root, &id, &wanted, &package);
            } else {
                for row in
                    doc.mcp.servers.values_mut().filter(
                        |r| matches!(&r.owner,McpOwner::ExternalPlugin(owner) if owner==&id),
                    )
                {
                    row.enabled = false;
                    row.enabled_tools.clear();
                }
            }
        } else {
            external::retire(doc, root, &id, &old);
        }
    }
    doc.plugins.external.insert(id, wanted);
}

pub(crate) fn apply(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    content: &str,
) -> Reply {
    store.ensure_writable().map_err(|_| "protected_path")?;
    let _lock = lifecycle_lock(root)?;
    let base = load(store, Some(version))?;
    let original = document(&base)?;
    let p = plan(original, content)?;
    let vault = McpAuthVault::system(root, store);
    if !p.rows.iter().any(is_applicable) {
        return view(&base, root, None, &vault);
    }
    let mut next = original.clone();
    let mut created = Vec::new();
    let mut external_ids = Vec::new();
    let result = (|| {
        for row in p.rows.into_iter().filter(is_applicable) {
            match row.desired.expect("applicable row") {
                PortablePlugin::Builtin {
                    id,
                    enabled,
                    options,
                } => {
                    let builtin = plugins::by_id(&id).expect("portable validated builtin");
                    let installed = original.plugins.installed.contains_key(&id);
                    if install_package(builtin, root, installed)? && !installed {
                        created.push(builtin);
                    }
                    project_builtin(&mut next, builtin, enabled, options);
                }
                PortablePlugin::External {
                    id,
                    enabled,
                    source,
                    tools,
                } => {
                    external_ids.push(id.clone());
                    merge_external(&mut next, root, id, enabled, source, tools);
                }
            }
        }
        save(store, &base, &next)
    })();
    let saved = match result {
        Ok(saved) => saved,
        Err(code) => {
            for builtin in created {
                let _ = remove_package(builtin, root);
            }
            return Err(code);
        }
    };
    view(
        &external::settle(store, root, saved, &external_ids, &vault)?,
        root,
        None,
        &vault,
    )
}
