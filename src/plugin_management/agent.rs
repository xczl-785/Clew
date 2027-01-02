//! Root-session plugin maintenance. Reuse the settings CAS, package and probe
//! checks, but only expose host status codes and the identifiers needed to act.
use super::{Action, Reply, document, edit, effective_mcp, external_install, list, load};
use crate::{config_store::ConfigStore, mcp_management};
use clew::{
    PluginManagement, PluginRequest, RepositoryBinding, TurnCancellation,
    external_plugin_package::PackageSource,
    local_data_root::LocalDataRoot,
    mcp::{McpOwner, McpProbeReport, McpProbeStatus, McpServerConfig, McpTransport},
    plugins::{self, ExternalOrigin},
};
use serde_json::{Value, json};
use std::sync::Arc;

pub(crate) fn agent_management(store: ConfigStore, root: LocalDataRoot) -> PluginManagement {
    Arc::new(move |request, cancellation| {
        let store = store.clone();
        let root = root.clone();
        Box::pin(async move { manage(&store, &root, request, cancellation).await })
    })
}

fn service_summary(service: &Value) -> Value {
    json!({"server_id":service["id"],"status":service["status"],"authorization":service["authorization"],
        "blocked_reason":service["blockedReason"],"selected_tools":service["enabledTools"],"excluded_tools":service["deniedTools"],
        "requested_tools":service["desiredTools"],"requested_exclusions":service["desiredDeniedTools"]})
}

fn summary(item: &Value, detail: bool) -> Value {
    let mut result =
        json!({"plugin_id":item["id"],"status":item["status"],"diagnostic":item["diagnostic"]});
    if detail {
        let services = if let Some(services) = item["services"].as_array() {
            services.iter().map(service_summary).collect::<Vec<_>>()
        } else if item["mcp"]["id"].is_string() {
            vec![
                json!({"server_id":item["mcp"]["id"],"status":item["mcpStatus"],"authorization":item["authorization"],
                "selected_tools":item["mcp"]["enabledTools"]}),
            ]
        } else {
            vec![]
        };
        let handoff = if item["installed"] == false && item["cleanupPending"] != true {
            Some("Install in Plugins settings")
        } else if item["enabled"] == false && item["installed"] == true {
            Some("Enable in Plugins settings if intended")
        } else if services.iter().any(|s| {
            matches!(s["authorization"].as_str(), Some("expired" | "signedOut"))
                || matches!(s["status"].as_str(), Some("needs_setup" | "auth_expired"))
        }) {
            Some("Review sign-in and service access in Plugins settings")
        } else if item["source"] == "external"
            && services
                .iter()
                .any(|s| matches!(s["status"].as_str(), Some("launch_changed" | "not_checked")))
        {
            Some("Review the launch and tool selection in Plugins settings")
        } else {
            None
        };
        result["installed"] = item["installed"].clone();
        result["enabled"] = item["enabled"].clone();
        result["skill_status"] = item["skillStatus"].clone();
        result["cleanup_pending"] = item["cleanupPending"].clone();
        result["can_restore"] = json!(item["recoveryDigest"].is_string());
        result["github_source"] = json!(item["origin"]["kind"] == "github");
        result["services"] = json!(services);
        result["owner_step"] = json!(handoff);
    }
    result
}

fn describe(view: Value, id: Option<&str>) -> Reply {
    let mut items = view["items"]
        .as_array()
        .ok_or("settings_unavailable")?
        .iter()
        .filter(|item| {
            item["id"]
                .as_str()
                .is_some_and(clew::external_plugin_package::valid_plugin_id)
        });
    let revision = &view["version"];
    if let Some(id) = id {
        let item = items
            .find(|item| item["id"] == id)
            .ok_or("plugin_not_installed")?;
        Ok(json!({"revision":revision,"plugin":summary(item,true)}))
    } else {
        Ok(
            json!({"revision":revision,"plugins":items.map(|item|summary(item,false)).collect::<Vec<_>>()}),
        )
    }
}

async fn manage(
    store: &ConfigStore,
    root: &LocalDataRoot,
    request: PluginRequest,
    cancel: TurnCancellation,
) -> Reply {
    if cancel.is_cancelled() {
        return Err("cancelled");
    }
    // Never interpret repository-provided configuration as host authority.
    if request.action == "list" {
        return describe(list(store, root)?, None);
    }
    let id = request.plugin_id.as_deref().ok_or("invalid_plugin_edit")?;
    if request.action == "inspect" {
        return describe(list(store, root)?, Some(id));
    }
    store.ensure_writable().map_err(|_| "protected_path")?;
    let revision = request.revision.as_deref().ok_or("version_conflict")?;
    let base = load(store, Some(revision))?;
    let doc = document(&base)?;
    let changed = match request.action.as_str() {
        "check_update" => {
            if !doc.plugins.external.get(id).is_some_and(|w| {
                w.materialized && matches!(w.origin, ExternalOrigin::Github { .. })
            }) {
                return Err("invalid_plugin_source");
            }
            let ids = [id.to_owned()];
            let view = tokio::select! {
                biased;
                _=cancel.cancelled()=>return Err("cancelled"),
                result=super::external_update_status(store,root,revision,&ids)=>result?,
            };
            let status = view["items"][0]["status"].as_str().unwrap_or("unavailable");
            return Ok(json!({"revision":revision,"plugin_id":id,"tracked_commit":status}));
        }
        "check" => {
            // Only the runtime-admitted projection may launch. A settings
            // probe may review an unapproved runner, whereas this tool cannot.
            let live = effective_mcp(doc, Some(root));
            let mut candidates = live.servers.iter().filter(|(server, row)| {
                let owned = match &row.owner {
                    McpOwner::Plugin(owner) | McpOwner::ExternalPlugin(owner) => owner == id,
                    McpOwner::Manual => false,
                };
                row.enabled
                    && owned
                    && request
                        .server_id
                        .as_ref()
                        .is_none_or(|requested| requested == *server)
            });
            let (server, row) = candidates.next().ok_or("plugin_service_not_enabled")?;
            if candidates.next().is_some() {
                return Err("plugin_server_id_required");
            }
            let repository = if matches!(
                row.transport,
                McpTransport::Stdio(_) | McpTransport::GoogleWorkspace(_)
            ) {
                Some(
                    RepositoryBinding::new(store.repository().ok_or("project_required")?)
                        .map_err(|_| "project_required")?,
                )
            } else {
                None
            };
            let report = mcp_management::check(
                store,
                revision,
                server,
                repository.as_ref(),
                Some(root),
                &cancel,
            )
            .await
            .map_err(mcp_management::EditError::code)?;
            return Ok(probe_summary(id, revision, server, row, &report));
        }
        "retry_cleanup" => {
            if !doc.plugins.cleanup.contains_key(id) {
                return Err("plugin_cleanup_not_pending");
            }
            let updated = edit(store, root, revision, id, Action::RetryCleanup, None, None)?;
            let pending = updated["items"].as_array().is_some_and(|items| {
                items
                    .iter()
                    .any(|p| p["id"] == id && p["cleanupPending"] == true)
            });
            return Ok(
                json!({"revision":updated["version"],"plugin_id":id,"cleanup_pending":pending}),
            );
        }
        "restore" => edit(store, root, revision, id, Action::Restore, None, None)?,
        "repair" if plugins::by_id(id).is_some() && doc.plugins.installed.contains_key(id) => {
            edit(store, root, revision, id, Action::Install, None, None)?
        }
        "repair" => {
            let installed = doc
                .plugins
                .external
                .get(id)
                .filter(|item| item.materialized)
                .ok_or("plugin_not_installed")?;
            if doc.plugins.cleanup.contains_key(id) {
                return Err("plugin_cleanup_pending");
            }
            let (source, tracked) = match &installed.origin {
                ExternalOrigin::Github {
                    repository,
                    commit,
                    reference,
                    subdirectory,
                } => (
                    PackageSource::Github {
                        repository: repository.clone(),
                        reference: Some(commit.clone()),
                        subdirectory: subdirectory.clone(),
                    },
                    reference.as_deref(),
                ),
                ExternalOrigin::Local { path: Some(path) } => (
                    PackageSource::Local {
                        path: path.clone(),
                        subdirectory: None,
                    },
                    None,
                ),
                _ => return Err("invalid_plugin_source"),
            };
            tokio::select! {
                biased;
                _=cancel.cancelled()=>return Err("cancelled"),
                result=external_install(store,root,revision,&source,id,&installed.digest,tracked)=>result?,
            }
        }
        _ => return Err("invalid_plugin_edit"),
    };
    describe(changed, Some(id))
}

fn probe_summary(
    id: &str,
    revision: &str,
    server: &str,
    row: &McpServerConfig,
    report: &McpProbeReport,
) -> Value {
    let selected = match &row.denied_tools {
        Some(denied) => report
            .tools
            .iter()
            .filter(|t| !denied.contains(&t.name))
            .map(|t| t.name.clone())
            .collect(),
        None => row.enabled_tools.clone(),
    };
    let mut available = Vec::new();
    let mut unavailable = Vec::new();
    let diagnostic = report.selected_diagnostic(&selected);
    let mut result =
        json!({"revision":revision,"plugin_id":id,"status":report.status,"diagnostic":diagnostic});
    if report.status == McpProbeStatus::Available {
        for name in selected {
            match report.tools.iter().find(|t| t.name == name) {
                Some(tool) if tool.schema_supported => available.push(name),
                Some(tool) => unavailable.push(json!({
                    "name":name, "diagnostic":tool.schema_diagnostic.as_ref().map(|d| d.code)
                })),
                None => unavailable.push(json!({"name":name,"diagnostic":"tool_not_listed"})),
            }
        }
        result["server_id"] = json!(server);
        result["available_tools"] = json!(available);
        result["unavailable_tools"] = json!(unavailable);
    }
    if matches!(
        report.status,
        McpProbeStatus::NeedsAuthorization | McpProbeStatus::InsufficientScope
    ) {
        result["owner_step"] = json!("Review sign-in and service access in Plugins settings");
    }
    result
}
