//! Transactional merge of the portable desired state, not an install/credential shortcut.
use super::{
    Reply, document, external, install_package, lifecycle_lock, load, owned, project,
    remove_package, save, view,
};
use crate::{
    app_config::ConfigFile,
    config_store::ConfigStore,
    mcp_auth::McpAuthVault,
    plugin_portable::{
        ImportDisposition, ImportPlan, PortableFile, PortablePlugin, PortableSource,
        PortableToolSelection,
    },
};
use clew::{
    local_data_root::LocalDataRoot,
    mcp::{McpOwner, McpTransport},
    plugins::{self, ExternalInstall, ExternalOrigin, PluginInstall},
};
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
            ExternalOrigin::Github { repository, commit } => PortableSource::Github {
                repository: repository.clone(),
                commit: commit.clone(),
                digest,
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
            })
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
    match (&old.origin, incoming) {
        (
            ExternalOrigin::Github { repository, .. },
            PortableSource::Github {
                repository: other, ..
            },
        ) => repository == other,
        (ExternalOrigin::Local { .. }, PortableSource::Local { digest }) => &old.digest == digest,
        _ => false,
    }
}

fn blocked(doc: &ConfigFile, incoming: &PortableFile) -> BTreeMap<String, &'static str> {
    let mut blocked = BTreeMap::new();
    let mut capacity = doc.plugins.external.len();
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
                            Some("plugin_source_conflict")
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
                        } else if current.is_none() && capacity >= plugins::MAX_EXTERNAL_PLUGINS {
                            Some("plugin_external_quota")
                        } else {
                            capacity += usize::from(current.is_none());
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

pub(crate) fn preview(store: &ConfigStore, version: &str, content: &str) -> Reply {
    let base = load(store, Some(version))?;
    let p = plan(document(&base)?, content)?;
    let changes = p
        .rows
        .into_iter()
        .map(|row| {
            json!({"id":row.id,"kind":row.disposition,"reason":row.reason,
        "desired":row.desired,"previous":row.previous})
        })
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
    let wanted_tools: BTreeMap<_, _> = tools
        .into_iter()
        .map(|row| (row.server_id, row.enabled_tools))
        .collect();
    let old = doc.plugins.external.get(&id).cloned();
    let digest = source.digest().to_owned();
    let origin = match source {
        PortableSource::Github {
            repository, commit, ..
        } => ExternalOrigin::Github { repository, commit },
        PortableSource::Local { .. } => ExternalOrigin::Local { path: None },
    };
    let mut wanted = ExternalInstall {
        origin,
        digest,
        enabled,
        materialized: false,
        wanted_tools,
        granted_tools: BTreeMap::new(),
    };
    if let Some(old) = old {
        if old.digest == wanted.digest {
            // Same locked bytes: retain exact previously granted tools only when
            // still desired; imported names cannot add authority on this machine.
            if matches!(old.origin, ExternalOrigin::Local { .. }) {
                wanted.origin = old.origin;
            }
            wanted.materialized = old.materialized;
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
            if let Some(package) = wanted.package(root, &id) {
                external::reproject(doc, &id, &wanted, &package);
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
    if !p.rows.iter().any(|r| {
        matches!(
            r.disposition,
            ImportDisposition::Add | ImportDisposition::Update
        )
    }) {
        return view(&base, root, None, &vault);
    }
    let mut next = original.clone();
    let mut created = Vec::new();
    let mut external_ids = Vec::new();
    let result = (|| {
        for row in p.rows.into_iter().filter(|r| {
            matches!(
                r.disposition,
                ImportDisposition::Add | ImportDisposition::Update
            )
        }) {
            match row.desired {
                PortablePlugin::Builtin {
                    id,
                    enabled,
                    options,
                } => {
                    let builtin = plugins::by_id(&id).expect("portable validated builtin");
                    if install_package(builtin, root)? {
                        created.push(builtin);
                    }
                    let changed = next.plugins.installed.get(&id).is_none_or(|p| {
                        p.options.drive_enabled() != options.drive_enabled()
                            || p.options.gmail_enabled() != options.gmail_enabled()
                    });
                    if changed
                        && next.mcp.servers.get(builtin.server).is_some_and(|r| {
                            owned(builtin, r)
                                && matches!(&r.transport, McpTransport::GuidedLocalCli(_))
                        })
                    {
                        next.mcp.servers.remove(builtin.server);
                    }
                    next.plugins
                        .installed
                        .insert(id, PluginInstall { enabled, options });
                    project(&mut next, builtin, None);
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
