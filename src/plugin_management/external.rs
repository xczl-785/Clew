//! Accepted external packages share the lifecycle/config CAS; package reads only
//! propose capabilities, and local runtime grants are independently bound.
use super::{
    Action, Reply, bearer, direct_dir, document, lifecycle_lock, load, load_plugin_current,
    retry_filesystem, save, view,
};
use crate::{
    app_config::ConfigFile,
    config_store::{ConfigSnapshot, ConfigStore},
    mcp_auth::{AuthorizationStatus, McpAuthVault},
    mcp_management,
};
use clew::{
    TurnCancellation,
    external_plugin_package::{self as intake, DeclaredServer, Package, PackageSource},
    local_data_root::LocalDataRoot,
    mcp::{
        McpOwner, McpProbeStatus, McpServerConfig, McpTransport,
        oauth::{OAuthBinding, OAuthConfig},
    },
    plugins::{self, ExternalCredential, ExternalInstall, ExternalOrigin, external_directory},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

// Authorization of this host operation is independent of command networking.
// Revoke the current request if the saved configuration changes during intake.
pub(super) fn gate_current(store: &ConfigStore, _version: &str) -> bool {
    load(store, None).is_ok() && store.ensure_writable().is_ok()
}

pub(super) fn intake_failure(
    store: &ConfigStore,
    version: &str,
    error: intake::IntakeError,
) -> &'static str {
    if error == intake::IntakeError::NetworkDenied {
        return load(store, Some(version)).err().unwrap_or("protected_path");
    }
    error.code()
}

fn package_limit_error(error: intake::IntakeError) -> Option<Value> {
    let message = match error {
        intake::IntakeError::LimitExceeded {
            kind,
            actual,
            limit,
        } => {
            return Some(json!({"error": {
                "code": error.code(),
                "message": format!("{} exceeds its limit: observed {actual}, limit {limit}.", kind.label()),
                "limitExceeded": {"kind": kind.code(), "actual": actual.to_string(), "limit": limit.to_string()},
            }}));
        }
        intake::IntakeError::InvalidDocument {
            field,
            line,
            column,
        } => format!(
            "{field}: invalid JSON or field type at line {line}, column {column}. Duplicate fields are not accepted."
        ),
        intake::IntakeError::InvalidField { field } => {
            format!("Missing or invalid package field: {field}.")
        }
        intake::IntakeError::HttpStatus { status } => {
            format!("Package request returned HTTP {status}.")
        }
        _ => return None,
    };
    Some(json!({"error": {"code": error.code(), "message": message}}))
}

fn supports(server: &DeclaredServer) -> bool {
    server.blocked_reason.is_none()
        && (server.stdio.is_some()
            || server.endpoint.is_some()
                && server.transport == intake::DeclaredTransport::StreamableHttp)
}

fn package_source(package: &Package) -> ExternalOrigin {
    ExternalOrigin::from_package(&package.origin)
}

fn service_document(service: &DeclaredServer) -> Value {
    let transport = match service.transport {
        intake::DeclaredTransport::StreamableHttp => "streamable_http",
        intake::DeclaredTransport::Sse => "sse",
        intake::DeclaredTransport::Stdio => "stdio",
    };
    json!({
        "id":service.id,"endpoint":service.endpoint,"transport":transport,
        "auth":if supports(service) && service.stdio.is_none() { "discover_at_connection" } else { "not_applicable" },
        "launch":service.stdio.as_ref().map(|c|json!({"command":c.command,"args":c.args,"cwd":c.cwd,"envVars":c.env_vars,"envLiterals":c.env_literals})),
        "blockedReason":service.blocked_reason
    })
}

fn preview_document(package: &Package) -> Value {
    json!({"id":package.id,"version":package.version,"description":package.description,
        "source":package.origin,"digest":package.digest,
        "services":package.servers.iter().map(service_document).collect::<Vec<_>>(),
        "skills":package.skills})
}

fn owns(id: &str, row: &McpServerConfig) -> bool {
    matches!(&row.owner, McpOwner::ExternalPlugin(owner) if owner == id)
}

fn projected(
    root: &LocalDataRoot,
    id: &str,
    wanted: &ExternalInstall,
    service: &DeclaredServer,
    transport: McpTransport,
    saved_launch: Option<&clew::mcp::McpStdioConfig>,
) -> Option<McpServerConfig> {
    if !supports(service) {
        return None;
    }
    let approved = wanted
        .granted_tools
        .get(&service.id)
        .is_some_and(|names| !names.is_empty())
        || wanted.granted_denied_tools.contains_key(&service.id);
    let transport = if let Some(config) = &service.stdio {
        let config = if approved {
            match saved_launch {
                Some(previous) => previous.clone(),
                None => clew::mcp::resolve_managed_stdio(
                    config,
                    &external_directory(root, id, &wanted.digest),
                )
                .ok()?,
            }
        } else {
            config.clone()
        };
        McpTransport::Stdio(config)
    } else if matches!(
        transport,
        McpTransport::StreamableHttp | McpTransport::BearerHttp(_) | McpTransport::OAuthHttp(_)
    ) {
        transport
    } else {
        return None;
    };
    let tools = wanted
        .granted_tools
        .get(&service.id)
        .cloned()
        .unwrap_or_default();
    let denied_tools = wanted.granted_denied_tools.get(&service.id).cloned();
    Some(McpServerConfig {
        trust_read_only_hints: false,
        invalid_config: None,
        owner: McpOwner::ExternalPlugin(id.into()),
        enabled: wanted.enabled && (!tools.is_empty() || denied_tools.is_some()),
        url: service.endpoint.clone().unwrap_or_default(),
        description: None,
        transport,
        enabled_tools: tools,
        denied_tools,
        plugin_headers: (!service.headers.is_empty()).then(|| clew::mcp::McpPluginHeaders {
            readonly: false,
            toolsets: Vec::new(),
            custom: service.headers.clone(),
        }),
        allow_resources: false,
    })
}

pub(crate) fn authority<'a>(
    doc: &'a ConfigFile,
    root: &LocalDataRoot,
    id: &str,
    server_id: &str,
) -> Option<&'a McpServerConfig> {
    let wanted = doc.plugins.external.get(id).filter(|w| w.enabled)?;
    let package = wanted.package(root, id)?;
    authority_for(doc, root, wanted, &package, server_id)
}

fn authority_for<'a>(
    doc: &'a ConfigFile,
    root: &LocalDataRoot,
    wanted: &ExternalInstall,
    package: &Package,
    server_id: &str,
) -> Option<&'a McpServerConfig> {
    let row = doc
        .mcp
        .servers
        .get(server_id)
        .filter(|r| owns(&package.id, r))?;
    let declaration = package.servers.iter().find(|s| s.id == server_id)?;
    (projected(
        root,
        &package.id,
        wanted,
        declaration,
        row.transport.clone(),
        None,
    )
    .as_ref()
        == Some(row))
    .then_some(row)
}

// A changed runner must not inherit runtime authority. A user-confirmed
// probe can still resolve it from the verified package and grant it anew.
pub(crate) fn probe_candidate(
    doc: &ConfigFile,
    root: &LocalDataRoot,
    id: &str,
    server_id: &str,
) -> Option<McpServerConfig> {
    let wanted = doc.plugins.external.get(id).filter(|w| w.enabled)?;
    let package = wanted.package(root, id)?;
    let row = doc.mcp.servers.get(server_id).filter(|row| owns(id, row))?;
    let service = package.servers.iter().find(|s| s.id == server_id)?;
    let candidate = projected(root, id, wanted, service, row.transport.clone(), None)?;
    if candidate != *row {
        let mut updated = row.clone();
        if !matches!(
            (&row.transport, &candidate.transport),
            (McpTransport::Stdio(_), McpTransport::Stdio(_))
        ) {
            return None;
        }
        updated.transport = candidate.transport.clone();
        if updated != candidate {
            return None;
        }
    }
    Some(candidate)
}

pub(super) fn admit(doc: &ConfigFile, root: &LocalDataRoot, into: &mut clew::mcp::McpConfig) {
    for (id, wanted) in doc.plugins.external.iter().filter(|(id, w)| {
        w.enabled
            && w.granted_tools
                .keys()
                .chain(w.granted_denied_tools.keys())
                .any(|key| {
                    doc.mcp
                        .servers
                        .get(key)
                        .is_some_and(|r| r.enabled && owns(id, r))
                })
    }) {
        if let Some(package) = wanted.package(root, id) {
            let package_description = package
                .description
                .as_deref()
                .and_then(clew::mcp::normalize_service_description);
            for server in &package.servers {
                if let Some(row) =
                    authority_for(doc, root, wanted, &package, &server.id).filter(|r| r.enabled)
                {
                    let mut admitted = row.clone();
                    if admitted.description.is_none() {
                        admitted.description = package_description.clone();
                    }
                    into.servers.insert(server.id.clone(), admitted);
                }
            }
        }
    }
}

fn conflict_for(doc: &ConfigFile, package: &Package) -> Result<(), &'static str> {
    if package.id == "external"
        || plugins::by_id(&package.id).is_some()
        || plugins::by_server(&package.id).is_some()
        || doc
            .mcp
            .servers
            .iter()
            .any(|(id, r)| id.eq_ignore_ascii_case(&package.id) && !owns(&package.id, r))
    {
        return Err("plugin_id_conflict");
    }
    if doc
        .plugins
        .cleanup
        .get(&package.id)
        .is_some_and(|c| !c.is_empty())
    {
        return Err("plugin_cleanup_pending");
    }
    if let Some(old) = doc.plugins.external.get(&package.id) {
        let source = package_source(package);
        // Import of a local digest intentionally has no machine path. Only the
        // same agreed bytes can rebind it to a selected local directory.
        let rebind = matches!(old.origin, ExternalOrigin::Local { path: None })
            && matches!(source, ExternalOrigin::Local { .. })
            && old.digest == package.digest;
        if !rebind && !old.origin.same_publisher(&source) {
            return Err("plugin_source_conflict");
        }
        if !old.materialized && old.digest != package.digest {
            return Err("plugin_source_changed");
        }
    }
    let mut known = BTreeSet::new();
    for service in &package.servers {
        let normalized = service.id.to_ascii_lowercase();
        if !known.insert(normalized.clone())
            || plugins::CATALOG
                .iter()
                .any(|b| b.server.eq_ignore_ascii_case(&normalized))
            || doc
                .mcp
                .servers
                .iter()
                .any(|(id, row)| id.eq_ignore_ascii_case(&normalized) && !owns(&package.id, row))
            || doc
                .plugins
                .cleanup
                .values()
                .flat_map(|p| &p.external_credentials)
                .any(|c| c.server_id().eq_ignore_ascii_case(&normalized))
        {
            return Err("plugin_mcp_owner_conflict");
        }
    }
    Ok(())
}

pub(crate) async fn registry(store: &ConfigStore, url: &str) -> Reply {
    let base = load(store, None)?;
    store.ensure_writable().map_err(|_| "protected_path")?;
    let version = base.desktop_revision();
    let report = intake::registry_report_with_network_gate(url, || gate_current(store, &version))
        .await
        .map_err(|err| intake_failure(store, &version, err))?;
    Ok(json!({"entries":report.entries,"diagnostics":report.diagnostics}))
}

pub(crate) async fn preview(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    source: &PackageSource,
) -> Reply {
    let before = load(store, Some(version))?;
    if !matches!(source, PackageSource::Local { .. }) {
        store.ensure_writable().map_err(|_| "protected_path")?;
    }
    let vault = McpAuthVault::system(root, store);
    let package = match intake::inspect_with_github_access(
        source,
        || gate_current(store, version),
        || vault.github_package_access(true),
    )
    .await
    {
        Ok(package) => package,
        Err(error) => {
            return package_limit_error(error).ok_or_else(|| intake_failure(store, version, error));
        }
    };
    let current = load_plugin_current(store, &before, &package.id)?;
    conflict_for(document(&current)?, &package)?;
    Ok(json!({"version":current.desktop_revision(),"package":preview_document(&package)}))
}

// Settings-only read: callers send installed ids, never arbitrary URLs or
// refs. Expired grants are intentionally not refreshed by passive checks.
pub(crate) async fn update_status(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    plugin_ids: &[String],
) -> Reply {
    use futures::StreamExt;
    let snap = load(store, Some(version))?;
    let doc = document(&snap)?;
    let vault = McpAuthVault::system(root, store);
    // Multiple subpackages can track the same branch. Resolve it once,
    // then compare each installation with its own pinned commit.
    let mut jobs = BTreeMap::new();
    let mut items = Vec::new();
    for id in plugin_ids.iter().collect::<BTreeSet<_>>() {
        let Some(saved) = doc
            .plugins
            .external
            .get(id)
            .filter(|item| item.materialized)
        else {
            continue;
        };
        let ExternalOrigin::Github {
            repository,
            commit,
            reference,
            ..
        } = &saved.origin
        else {
            continue;
        };
        if reference.as_deref().is_some_and(intake::fixed_reference) {
            items.push(json!({"id": id, "commit": commit, "status": "pinned"}));
        } else {
            jobs.entry((repository, reference.as_deref()))
                .or_insert_with(Vec::new)
                .push((id, commit));
        }
    }
    let mut checks =
        futures::stream::iter(jobs.into_iter().map(|((repository, reference), group)| {
            let vault = &vault;
            async move {
                let remote = intake::github_head(
                    repository,
                    reference,
                    || load(store, None).is_ok(),
                    || vault.github_package_access(false),
                )
                .await;
                (remote, group)
            }
        }))
        .buffer_unordered(3);
    while let Some((remote, group)) = checks.next().await {
        let Ok(remote) = remote else { continue };
        for (id, commit) in group {
            let status = if &remote == commit {
                "current"
            } else {
                "available"
            };
            items.push(json!({"id": id,"commit": remote,"status":status}));
        }
    }
    Ok(json!({"version": version, "items": items}))
}

fn create_dir(path: &Path) -> Result<(), &'static str> {
    match fs::create_dir(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::AlreadyExists && direct_dir(path) => Ok(()),
        Err(err) if err.kind() == ErrorKind::AlreadyExists => Err("protected_path"),
        Err(_) => Err("plugin_write_failed"),
    }
}

fn materialize(
    root: &LocalDataRoot,
    package: &Package,
    repair: bool,
) -> Result<bool, &'static str> {
    let base = root.path().join("plugins/external");
    let identity = base.join(&package.id);
    create_dir(&base)?;
    create_dir(&identity)?;
    let destination = identity.join(&package.digest);
    if fs::symlink_metadata(&destination).is_ok() {
        // A crash between safe stage placement and CAS can leave exactly this immutable
        // payload; it is not mounted before the next explicit confirmation writes intent.
        if intake::read_installed(&destination, package.origin.clone())
            .is_ok_and(|existing| existing.id == package.id && existing.digest == package.digest)
        {
            return Ok(false);
        }
        if !repair {
            return Err("plugin_directory_exists");
        }
    }
    let stage = tempfile::Builder::new()
        .prefix(".install-")
        .tempdir_in(&identity)
        .map_err(|_| "plugin_write_failed")?;
    for (relative, bytes) in &package.files {
        let path = stage.path().join(relative);
        fs::create_dir_all(path.parent().ok_or("protected_path")?)
            .map_err(|_| "plugin_write_failed")?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .map_err(|_| "plugin_write_failed")?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|_| "plugin_write_failed")?;
    }
    let staged = intake::read_installed(stage.path(), package.origin.clone())
        .map_err(intake::IntakeError::code)?;
    if staged.digest != package.digest {
        return Err("plugin_source_changed");
    }
    super::publish_package(stage, &destination, repair)?;
    Ok(true)
}

fn remove_digest(
    root: &LocalDataRoot,
    id: &str,
    digest: &str,
    retained: bool,
) -> Result<(), &'static str> {
    if !intake::valid_plugin_id(id) || id == "external" || !intake::valid_digest(digest) {
        return Err("protected_path");
    }
    if !retained {
        remove_revision_directory(&external_directory(root, id, digest))?;
    }
    remove_revision_directory(&plugins::external_trials(root, id, digest))?;
    for runtime in ["npm", "uv"] {
        remove_revision_directory(
            &root
                .path()
                .join("runner-cache")
                .join(runtime)
                .join(id)
                .join(digest),
        )?;
    }
    Ok(())
}

fn remove_revision_directory(path: &Path) -> Result<(), &'static str> {
    match fs::symlink_metadata(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) if direct_dir(path) => {
            retry_filesystem(|| fs::remove_dir_all(path)).map_err(|_| "plugin_cleanup_pending")?;
            if let Some(parent) = path.parent() {
                let _ = fs::remove_dir(parent);
            }
            Ok(())
        }
        _ => Err("plugin_cleanup_pending"),
    }
}

fn release_credential(pending: &mut plugins::Cleanup, server_id: &str, row: &McpServerConfig) {
    if let Some(reference) = bearer(row) {
        pending
            .external_credentials
            .push(ExternalCredential::Bearer {
                server_id: server_id.into(),
                endpoint: row.url.clone(),
                reference: reference.into(),
            });
    }
    if matches!(row.transport, McpTransport::OAuthHttp(_)) {
        pending
            .external_credentials
            .push(ExternalCredential::OAuth {
                server_id: server_id.into(),
                endpoint: row.url.clone(),
            });
    }
}

pub(super) fn retire(doc: &mut ConfigFile, root: &LocalDataRoot, id: &str, old: &ExternalInstall) {
    let pending = doc.plugins.cleanup.entry(id.into()).or_default();
    doc.mcp.servers.retain(|server_id, row| {
        if owns(id, row) {
            release_credential(pending, server_id, row);
            false
        } else {
            true
        }
    });
    for digest in std::iter::once(&old.digest)
        .filter(|_| old.materialized)
        .chain(old.recovery.iter().map(|r| &r.digest))
    {
        if !pending.external_digests.contains(digest) {
            pending.external_digests.push(digest.clone());
        }
        let path = external_directory(root, id, digest);
        doc.skills
            .disabled
            .retain(|choice| !plugins::skill_path_within(choice, &path));
    }
    if pending.is_empty() {
        doc.plugins.cleanup.remove(id);
    }
}

pub(super) fn settle(
    store: &ConfigStore,
    root: &LocalDataRoot,
    saved: ConfigSnapshot,
    ids: &[String],
    vault: &McpAuthVault,
) -> Result<ConfigSnapshot, &'static str> {
    let mut next = document(&saved)?.clone();
    let mut changed = false;
    for id in ids {
        let Some(pending) = next.plugins.cleanup.get_mut(id) else {
            continue;
        };
        let saved_counts = (
            pending.external_credentials.len(),
            pending.external_digests.len(),
        );
        pending
            .external_credentials
            .retain(|retired| match retired {
                ExternalCredential::Bearer {
                    server_id,
                    endpoint,
                    reference,
                } => vault.clear_bearer(server_id, endpoint, reference).is_err(),
                ExternalCredential::OAuth {
                    server_id,
                    endpoint,
                } => vault
                    .purge_external_plugin_oauth(id, server_id, endpoint)
                    .is_err(),
            });
        pending.external_digests.retain(|digest| {
            let current = next.plugins.external.get(id);
            let retained = current
                .and_then(|want| want.recovery.as_ref())
                .is_some_and(|r| r.digest == *digest);
            current.is_some_and(|want| want.digest == *digest && want.materialized)
                || remove_digest(root, id, digest, retained).is_err()
        });
        changed |= saved_counts
            != (
                pending.external_credentials.len(),
                pending.external_digests.len(),
            );
        if pending.is_empty() {
            next.plugins.cleanup.remove(id);
            changed = true;
        }
    }
    if changed {
        save(store, &saved, &next)
    } else {
        Ok(saved)
    }
}

pub(super) fn reproject(
    doc: &mut ConfigFile,
    root: &LocalDataRoot,
    id: &str,
    wanted: &ExternalInstall,
    package: &Package,
) {
    for service in &package.servers {
        let existing = doc.mcp.servers.get(&service.id);
        if existing.is_some_and(|r| !owns(id, r)) {
            continue;
        }
        let transport = existing
            .filter(|r| service.endpoint.as_deref() == Some(&r.url))
            .map_or(McpTransport::StreamableHttp, |r| r.transport.clone());
        // Toggling this plugin or importing choices cannot approve a new
        // program from PATH. Runtime admission separately resolves and compares.
        let saved_launch = existing.and_then(|r| match &r.transport {
            McpTransport::Stdio(config) => Some(config),
            _ => None,
        });
        if let Some(row) = projected(root, id, wanted, service, transport, saved_launch) {
            doc.mcp.servers.insert(service.id.clone(), row);
        }
    }
}

fn source_commit_matches(source: &PackageSource, pinned: &str) -> bool {
    matches!(source, PackageSource::Github { reference: Some(commit), .. } if commit.eq_ignore_ascii_case(pinned))
}

pub(crate) async fn install(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    source: &PackageSource,
    expected_id: &str,
    expected_digest: &str,
    tracked_reference: Option<&str>,
) -> Reply {
    if !intake::valid_plugin_id(expected_id) || !intake::valid_digest(expected_digest) {
        return Err("invalid_plugin_edit");
    }
    match source {
        PackageSource::Github { reference, .. } => {
            if !reference.as_deref().is_some_and(intake::valid_commit)
                || tracked_reference.is_some_and(|reference| {
                    !intake::valid_reference(reference)
                        || (intake::fixed_reference(reference)
                            && !source_commit_matches(source, reference))
                })
            {
                return Err("invalid_plugin_source");
            }
        }
        PackageSource::Local { .. } if tracked_reference.is_some() => {
            return Err("invalid_plugin_source");
        }
        _ => {}
    }
    let preview_base = load(store, Some(version))?;
    let portable_ref = document(&preview_base)?.plugins.external.get(expected_id)
        .filter(|item| item.digest == expected_digest)
        .and_then(|item| match &item.origin {
            ExternalOrigin::Github { repository, commit, reference, subdirectory }
                if matches!(source, PackageSource::Github { repository: requested, reference: Some(wanted), subdirectory: requested_path }
                    if requested == repository && wanted == commit && requested_path == subdirectory) => Some(reference.clone()),
            _ => None,
        });
    if !matches!(source, PackageSource::Local { .. }) {
        store.ensure_writable().map_err(|_| "protected_path")?;
    }
    let vault = McpAuthVault::system(root, store);
    let mut package = match intake::inspect_with_github_access(
        source,
        || gate_current(store, version),
        || vault.github_package_access(true),
    )
    .await
    {
        Ok(package) => package,
        Err(error) => {
            return package_limit_error(error).ok_or_else(|| intake_failure(store, version, error));
        }
    };
    if let intake::PackageOrigin::Github { reference, .. } = &mut package.origin {
        *reference = portable_ref.unwrap_or_else(|| tracked_reference.map(str::to_owned));
    }
    if package.id != expected_id || package.digest != expected_digest {
        return Err("plugin_source_changed");
    }
    store.ensure_writable().map_err(|_| "protected_path")?;
    let _lock = lifecycle_lock(root)?;
    let base = load_plugin_current(store, &preview_base, expected_id)?;
    let id = &package.id;
    let vault = McpAuthVault::system(root, store);
    let base = if document(&base)?.plugins.cleanup.contains_key(id) {
        settle(store, root, base, std::slice::from_ref(id), &vault)?
    } else {
        base
    };
    activate(store, root, base, &package, &vault, false)
}

fn activate(
    store: &ConfigStore,
    root: &LocalDataRoot,
    base: ConfigSnapshot,
    package: &Package,
    vault: &McpAuthVault,
    restoring: bool,
) -> Reply {
    let old = document(&base)?;
    let id = &package.id;
    conflict_for(old, package)?;
    let prior = old.plugins.external.get(id);
    let same_snapshot = prior.filter(|w| w.materialized && w.digest == package.digest);
    // The current configuration remains authoritative until this candidate
    // has passed on-disk validation and the single configuration CAS succeeds.
    let created = !restoring && materialize(root, package, same_snapshot.is_some())?;
    let mut next = old.clone();
    if let Some(current) = same_snapshot {
        // A repair replaces exact locked bytes, not account or tool choices.
        // Reconcile services disabled while the package was missing.
        let origin = package_source(package);
        reproject(&mut next, root, id, current, package);
        if current.origin == origin && next.mcp == old.mcp {
            return view(&base, root, None, vault);
        }
        next.plugins.external.get_mut(id).unwrap().origin = origin;
        return view(&save(store, &base, &next)?, root, None, vault);
    }
    let mut recovery = None;
    if let Some(previous) = prior.filter(|w| w.materialized) {
        // The first update can retain a pristine predecessor. Once there is
        // one, replace it only after real calls succeeded on every service.
        if !restoring {
            recovery = previous
                .recovery
                .clone()
                .filter(|r| r.digest != package.digest);
            if let Some(current) = previous.package(root, id)
                && (previous.recovery.is_none() || plugins::external_verified(root, &current))
            {
                recovery = Some(plugins::ExternalRecovery {
                    origin: previous.origin.clone(),
                    digest: previous.digest.clone(),
                });
            }
        }
        retire(&mut next, root, id, previous);
        // Restoring (or installing the same revision explicitly) promotes
        // the retained directory. Never schedule the new active payload for deletion.
        if let Some(pending) = next.plugins.cleanup.get_mut(id) {
            pending.external_digests.retain(|d| *d != package.digest);
        }
        if let Some(retained) = &recovery {
            let kept = external_directory(root, id, &retained.digest);
            next.skills.disabled.extend(
                old.skills
                    .disabled
                    .iter()
                    .filter(|p| plugins::skill_path_within(p, &kept))
                    .cloned(),
            );
        }
        // Disabled Skill choices are path-based. Carry only matching Skills
        // over to the new version so an update never re-enables a muted Skill.
        let prior_skills = external_directory(root, id, &previous.digest).join("skills");
        let updated_skills = external_directory(root, id, &package.digest).join("skills");
        for skill in &package.skills {
            let file = Path::new(&skill.name).join("SKILL.md");
            if old
                .skills
                .disabled
                .iter()
                .any(|p| plugins::same_skill_path(p, &prior_skills.join(&file)))
                || old
                    .skills
                    .disabled
                    .iter()
                    .any(|p| plugins::same_skill_path(p, &updated_skills.join(&file)))
            {
                next.skills.disabled.push(updated_skills.join(file));
            }
        }
    }
    let fresh_install = prior.is_none();
    let mut wanted = ExternalInstall {
        origin: package_source(package),
        recovery,
        digest: package.digest.clone(),
        enabled: prior.is_none_or(|w| w.enabled),
        materialized: true,
        wanted_tools: prior.map(|w| w.wanted_tools.clone()).unwrap_or_default(),
        granted_tools: BTreeMap::new(),
        wanted_denied_tools: prior
            .map(|w| w.wanted_denied_tools.clone())
            .unwrap_or_default(),
        granted_denied_tools: BTreeMap::new(),
    };
    let supports_id = |server: &String, _: &mut Vec<String>| {
        package
            .servers
            .iter()
            .any(|s| s.id == *server && supports(s))
    };
    wanted.wanted_tools.retain(supports_id);
    wanted.wanted_denied_tools.retain(supports_id);
    if fresh_install {
        // The user just confirmed exact package bytes. HTTP discovery still goes
        // through endpoint policy, credential scope and schema admission.
        // STDIO requires its existing separately approved project launch.
        for service in package.servers.iter().filter(|service| supports(service)) {
            wanted
                .wanted_denied_tools
                .insert(service.id.clone(), Vec::new());
            if service.stdio.is_none() {
                wanted
                    .granted_denied_tools
                    .insert(service.id.clone(), Vec::new());
            }
        }
    }
    reproject(&mut next, root, id, &wanted, package);
    let trials = plugins::external_trials(root, id, &package.digest);
    let record_trials = wanted.recovery.is_some() && !package.servers.is_empty();
    next.plugins.external.insert(id.clone(), wanted);
    let saved = match (|| {
        if record_trials {
            create_dir(&trials)?;
        }
        save(store, &base, &next)
    })() {
        Ok(doc) => doc,
        Err(code) => {
            if record_trials {
                let _ = fs::remove_dir(&trials);
            }
            if created {
                let _ = remove_revision_directory(&external_directory(root, id, &package.digest));
            }
            return Err(code);
        }
    };
    let settled = settle(store, root, saved, std::slice::from_ref(id), vault)?;
    view(&settled, root, None, vault)
}

pub(super) fn edit(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    action: Action,
) -> Reply {
    if !matches!(
        action,
        Action::Enable
            | Action::Disable
            | Action::Uninstall
            | Action::RetryCleanup
            | Action::Restore
    ) {
        return Err("invalid_plugin_edit");
    }
    store.ensure_writable().map_err(|_| "protected_path")?;
    let _lock = lifecycle_lock(root)?;
    let base = load(store, Some(version))?;
    let old = document(&base)?;
    let vault = McpAuthVault::system(root, store);
    let mut next = old.clone();
    match action {
        Action::Restore => {
            let recovery = old
                .plugins
                .external
                .get(id)
                .and_then(|wanted| wanted.recovery.as_ref())
                .ok_or("invalid_plugin_edit")?;
            let package = recovery.package(root, id).ok_or("plugin_source_changed")?;
            return activate(store, root, base, &package, &vault, true);
        }
        Action::RetryCleanup => {
            let settled = settle(store, root, base, &[id.into()], &vault)?;
            return view(&settled, root, None, &vault);
        }
        Action::Enable | Action::Disable => {
            let mut wanted = next
                .plugins
                .external
                .get(id)
                .cloned()
                .ok_or("plugin_not_installed")?;
            wanted.enabled = matches!(action, Action::Enable);
            if let Some(package) = wanted.package(root, id) {
                reproject(&mut next, root, id, &wanted, &package);
            } else {
                // Broken/missing package does not let any stale saved row stay enabled.
                for row in next.mcp.servers.values_mut().filter(|r| owns(id, r)) {
                    row.enabled = false;
                }
            }
            next.plugins.external.insert(id.into(), wanted);
        }
        Action::Uninstall => {
            if let Some(wanted) = next.plugins.external.remove(id) {
                retire(&mut next, root, id, &wanted);
            } else if !old.plugins.cleanup.get(id).is_some_and(|c| {
                !c.external_credentials.is_empty() || !c.external_digests.is_empty()
            }) {
                return Err("plugin_not_installed");
            }
        }
        _ => return Err("invalid_plugin_edit"),
    }
    let saved = save(store, &base, &next)?;
    view(
        &settle(store, root, saved, &[id.into()], &vault)?,
        root,
        None,
        &vault,
    )
}

pub(crate) async fn probe(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    service_id: &str,
) -> Reply {
    let report = mcp_management::check_external(
        store,
        version,
        id,
        service_id,
        root,
        &TurnCancellation::new(),
    )
    .await
    .map_err(mcp_management::EditError::code)?;
    Ok(probe_view(version, &report))
}

pub(super) fn probe_view(version: &str, report: &clew::mcp::McpProbeReport) -> Value {
    let status = match report.status {
        McpProbeStatus::Available => "available",
        McpProbeStatus::NeedsAuthorization => "needs_authorization",
        McpProbeStatus::PolicyDenied => "policy_denied",
        McpProbeStatus::InsufficientScope => "insufficient_scope",
        McpProbeStatus::Cancelled => "cancelled",
        _ => "unavailable",
    };
    json!({"version":version,"status":status,"diagnostic":report.code,"tools":report.tools})
}

pub(super) enum ToolSelection {
    Allow(Vec<String>),
    Deny(Vec<String>),
}

impl ToolSelection {
    fn needs_probe(&self) -> bool {
        !matches!(self, Self::Allow(tools) if tools.is_empty())
    }

    fn names(&self) -> &[String] {
        match self {
            Self::Allow(names) | Self::Deny(names) => names,
        }
    }
}

pub(crate) async fn set_tools(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    service_id: &str,
    enabled_tools: Option<Vec<String>>,
    denied_tools: Option<Vec<String>>,
) -> Reply {
    let mut selection = match (enabled_tools, denied_tools) {
        (Some(tools), None) => ToolSelection::Allow(tools),
        (None, Some(tools)) => ToolSelection::Deny(tools),
        _ => return Err("invalid_external_tool_selection"),
    };
    if selection
        .names()
        .iter()
        .any(|name| !intake::valid_tool(name))
        || selection.names().iter().collect::<BTreeSet<_>>().len() != selection.names().len()
    {
        return Err("invalid_external_tool_selection");
    }
    if let ToolSelection::Deny(names) = &mut selection {
        names.sort_unstable();
    }
    // A host-side reprobe checks the current package and credential binding.
    // Discover-all still requires this proof even when its denylist is empty.
    let report = if selection.needs_probe() {
        Some(
            mcp_management::check_external_binding(
                store,
                version,
                id,
                service_id,
                root,
                &TurnCancellation::new(),
            )
            .await
            .map_err(mcp_management::EditError::code)?,
        )
    } else {
        None
    };
    save_probed_tools_with_launch(
        store,
        root,
        version,
        id,
        service_id,
        selection,
        report.as_ref().map(|(report, _)| report),
        report.as_ref().and_then(|(_, launch)| launch.as_ref()),
    )
}

#[cfg(test)]
pub(super) fn set_probed_tools(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    service_id: &str,
    tools: Vec<String>,
    report: Option<&clew::mcp::McpProbeReport>,
) -> Reply {
    save_probed_tools(
        store,
        root,
        version,
        id,
        service_id,
        ToolSelection::Allow(tools),
        report,
    )
}

// A proof comes only from the host-side probe above, never from Desktop IPC.
#[cfg(test)]
pub(super) fn save_probed_tools(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    service_id: &str,
    selection: ToolSelection,
    report: Option<&clew::mcp::McpProbeReport>,
) -> Reply {
    save_probed_tools_with_launch(
        store, root, version, id, service_id, selection, report, None,
    )
}

fn save_probed_tools_with_launch(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    service_id: &str,
    selection: ToolSelection,
    report: Option<&clew::mcp::McpProbeReport>,
    launch: Option<&clew::mcp::McpStdioConfig>,
) -> Reply {
    if selection.needs_probe() {
        let report = report.ok_or("plugin_tools_unavailable")?;
        if report.status != McpProbeStatus::Available
            || matches!(&selection, ToolSelection::Allow(tools) if tools.iter().any(|selected| {
                !report.tools.iter().any(|tool| tool.schema_supported && tool.name == *selected)
            }))
        {
            return Err(report.code.unwrap_or("plugin_tools_unavailable"));
        }
    }
    let _lock = lifecycle_lock(root)?;
    let base = load(store, Some(version))?;
    let mut next = document(&base)?.clone();
    let candidate =
        probe_candidate(&next, root, id, service_id).ok_or("plugin_mcp_owner_conflict")?;
    let mut wanted = next.plugins.external[id].clone();
    let package = wanted.package(root, id).ok_or("plugin_package_invalid")?;
    wanted.wanted_tools.remove(service_id);
    wanted.granted_tools.remove(service_id);
    wanted.wanted_denied_tools.remove(service_id);
    wanted.granted_denied_tools.remove(service_id);
    match selection {
        ToolSelection::Allow(tools) if !tools.is_empty() => {
            wanted.wanted_tools.insert(service_id.into(), tools.clone());
            wanted.granted_tools.insert(service_id.into(), tools);
        }
        ToolSelection::Deny(tools) => {
            wanted
                .wanted_denied_tools
                .insert(service_id.into(), tools.clone());
            wanted.granted_denied_tools.insert(service_id.into(), tools);
        }
        ToolSelection::Allow(_) => {}
    }
    let service = package
        .servers
        .iter()
        .find(|s| s.id == service_id)
        .ok_or("plugin_mcp_owner_conflict")?;
    let row = projected(root, id, &wanted, service, candidate.transport, None)
        .ok_or("plugin_tools_unavailable")?;
    next.mcp.servers.insert(service_id.into(), row);
    if let Some(launch) = launch
        && !matches!(next.mcp.servers.get(service_id).map(|row| &row.transport),
            Some(McpTransport::Stdio(candidate)) if candidate == launch)
    {
        return Err("version_conflict");
    }
    next.plugins.external.insert(id.into(), wanted);
    let vault = McpAuthVault::system(root, store);
    view(&save(store, &base, &next)?, root, None, &vault)
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum AuthAction {
    #[serde(rename = "oauth_prepare")]
    OAuthPrepare,
    #[serde(rename = "oauth_disconnect")]
    OAuthDisconnect,
    BearerSave,
    Clear,
}

fn clear_runtime_grant(doc: &mut ConfigFile, id: &str, server_id: &str) -> bool {
    let existed = doc.plugins.external.get_mut(id).is_some_and(|p| {
        let allow = p.granted_tools.remove(server_id).is_some();
        let deny = p.granted_denied_tools.remove(server_id).is_some();
        allow || deny
    });
    if let Some(row) = doc.mcp.servers.get_mut(server_id) {
        row.enabled_tools.clear();
        row.denied_tools = None;
        row.enabled = false;
    }
    existed
}

pub(crate) fn edit_auth(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    server_id: &str,
    action: AuthAction,
    secret: Option<&str>,
) -> Reply {
    if matches!(action, AuthAction::BearerSave) != secret.is_some() {
        return Err("invalid_plugin_edit");
    }
    store.ensure_writable().map_err(|_| "protected_path")?;
    let _lock = lifecycle_lock(root)?;
    let base = load(store, Some(version))?;
    let mut next = document(&base)?.clone();
    if action == AuthAction::OAuthPrepare && next.plugins.cleanup.get(id).is_some_and(|p|
        p.external_credentials.iter().any(|c| matches!(c, ExternalCredential::OAuth {server_id: pending, ..} if pending == server_id))) {
        return Err("plugin_cleanup_pending");
    }
    let old = authority(&next, root, id, server_id)
        .ok_or("plugin_mcp_owner_conflict")?
        .clone();
    let vault = McpAuthVault::system(root, store);
    if matches!(old.transport, McpTransport::Stdio(_)) {
        return Err("invalid_plugin_edit");
    }
    let scoped = McpAuthVault::system(root, store).for_external_probe(server_id, version);
    if matches!(
        action,
        AuthAction::OAuthDisconnect | AuthAction::OAuthPrepare
    ) && matches!(old.transport, McpTransport::OAuthHttp(_))
    {
        let binding = OAuthBinding::for_server(server_id, &old)
            .ok()
            .flatten()
            .ok_or("invalid_plugin_edit")?;
        if action == AuthAction::OAuthDisconnect {
            scoped
                .disconnect_external_oauth(&binding, version)
                .map_err(|_| "plugin_credential_unavailable")?;
        } else if scoped.status(&binding) == AuthorizationStatus::Authorized {
            return view(&base, root, None, &vault);
        }
        // Explicit reauthorization can change account. Leave the desired
        // selection visible, but don't transfer local tool grants to it.
        let current = if clear_runtime_grant(&mut next, id, server_id) {
            save(store, &base, &next)?
        } else {
            load(store, Some(version))?
        };
        return view(&current, root, None, &vault);
    }
    if action == AuthAction::OAuthDisconnect {
        return Err("invalid_plugin_edit");
    }
    let change = if matches!(old.transport, McpTransport::OAuthHttp(_)) {
        let binding = OAuthBinding::for_server(server_id, &old)
            .ok()
            .flatten()
            .ok_or("invalid_plugin_edit")?;
        Some(
            scoped
                .prepare_external_destination(&binding, version)
                .map_err(|error| {
                    if error == clew::mcp::oauth::OAuthError::Required {
                        "plugin_disconnect_oauth_first"
                    } else {
                        "plugin_credential_unavailable"
                    }
                })?,
        )
    } else {
        None
    };
    let mut created = None;
    let target = match action {
        AuthAction::OAuthPrepare => McpTransport::OAuthHttp(OAuthConfig::default()),
        AuthAction::Clear => McpTransport::StreamableHttp,
        AuthAction::BearerSave => {
            let reference = match vault.create_bearer(
                server_id,
                &old.url,
                secret.ok_or("invalid_plugin_edit")?,
            ) {
                Ok(reference) => reference,
                Err(_) => {
                    if let Some(change) = change {
                        let _ = change.finish(false);
                    }
                    return Err("plugin_credential_unavailable");
                }
            };
            created = Some(reference.clone());
            McpTransport::BearerHttp(reference)
        }
        AuthAction::OAuthDisconnect => return Err("invalid_plugin_edit"),
    };
    if old.transport == target {
        return view(&base, root, None, &vault);
    }
    if let Some(reference) = bearer(&old) {
        next.plugins
            .cleanup
            .entry(id.into())
            .or_default()
            .external_credentials
            .push(ExternalCredential::Bearer {
                server_id: server_id.into(),
                endpoint: old.url.clone(),
                reference: reference.into(),
            });
    }
    // Access under a different credential is not a proven copy of the previous
    // connection. Preserve desired choices but require fresh explicit discovery.
    clear_runtime_grant(&mut next, id, server_id);
    next.mcp
        .servers
        .get_mut(server_id)
        .ok_or("plugin_mcp_owner_conflict")?
        .transport = target;
    let saved = save(store, &base, &next);
    if let Some(change) = change {
        change
            .finish(saved.is_ok())
            .map_err(|_| "plugin_credential_unavailable")?;
    }
    let saved = match saved {
        Ok(saved) => saved,
        Err(code) => {
            if let Some(reference) = created.as_deref() {
                if vault.clear_bearer(server_id, &old.url, reference).is_err() {
                    persist_orphan(
                        store,
                        id,
                        ExternalCredential::Bearer {
                            server_id: server_id.into(),
                            endpoint: old.url.clone(),
                            reference: reference.into(),
                        },
                    );
                }
            }
            return Err(code);
        }
    };
    view(
        &settle(store, root, saved, &[id.into()], &vault)?,
        root,
        None,
        &vault,
    )
}

fn persist_orphan(store: &ConfigStore, id: &str, retired: ExternalCredential) {
    if let Ok(current) = load(store, None)
        && let Ok(doc) = document(&current)
    {
        let mut next = doc.clone();
        next.plugins
            .cleanup
            .entry(id.into())
            .or_default()
            .external_credentials
            .push(retired);
        let _ = save(store, &current, &next);
    }
}

pub(super) fn items(
    base: &ConfigSnapshot,
    root: &LocalDataRoot,
) -> Result<Vec<Value>, &'static str> {
    let store = ConfigStore::new(root.config_path(), None).map_err(|_| "protected_path")?;
    let vault = McpAuthVault::system(root, &store);
    let doc = document(base)?;
    let mut items = Vec::new();
    for (id, wanted) in &doc.plugins.external {
        let package = wanted.package(root, id);
        let mut services = Vec::new();
        if let Some(p) = &package {
            for s in &p.servers {
                let mut value = service_document(s);
                if let Some(config) = &s.stdio {
                    match clew::mcp::resolve_managed_stdio(
                        config,
                        &external_directory(root, id, &wanted.digest),
                    ) {
                        Ok(config) => {
                            value["launch"] = json!({"command":config.command,"args":config.args,"cwd":config.cwd,"envVars":config.env_vars,"envLiterals":config.env_literals});
                        }
                        Err(error) => {
                            value["launch"] = Value::Null;
                            value["launchUnavailable"] = json!(match error {
                                clew::mcp::McpError::RunnerUnavailable => "mcp_runner_unavailable",
                                _ => "plugin_unsafe_path",
                            });
                        }
                    }
                }
                let row = authority_for(doc, root, wanted, p, &s.id);
                let auth_mode = match row.map(|r| &r.transport) {
                    Some(McpTransport::OAuthHttp(_)) => "oauth",
                    Some(McpTransport::BearerHttp(_)) => "bearer",
                    _ => "none",
                };
                let oauth = row
                    .and_then(|r| OAuthBinding::for_server(&s.id, r).ok().flatten())
                    .map(|binding| vault.status(&binding));
                let rejected = row.and_then(bearer).is_some_and(|r| {
                    s.endpoint
                        .as_deref()
                        .is_some_and(|url| vault.bearer_rejected(&s.id, url, r))
                });
                let active = row.is_some_and(|r| r.enabled);
                let oauth_status = oauth.map(|s| match s {
                    AuthorizationStatus::SignedOut => "signedOut",
                    AuthorizationStatus::Authorized => "authorized",
                    AuthorizationStatus::ReauthorizationRequired => "expired",
                    AuthorizationStatus::Unavailable => "unavailable",
                });
                let status = if !supports(s) {
                    "blocked"
                } else if !wanted.enabled {
                    "disabled"
                } else if s.stdio.is_some() && row.is_none() && !value["launch"].is_null() {
                    "launch_changed"
                } else if oauth == Some(AuthorizationStatus::ReauthorizationRequired) || rejected {
                    "auth_expired"
                } else if matches!(
                    oauth,
                    Some(AuthorizationStatus::SignedOut | AuthorizationStatus::Unavailable)
                ) {
                    "needs_setup"
                } else if active {
                    "enabled"
                } else {
                    "not_checked"
                };
                value["authMode"] = json!(auth_mode);
                value["authorization"] = json!(oauth_status);
                value["hasCredential"] =
                    json!(auth_mode == "bearer" || oauth == Some(AuthorizationStatus::Authorized));
                value["enabledTools"] =
                    json!(row.map(|r| r.enabled_tools.as_slice()).unwrap_or_default());
                value["desiredTools"] = json!(wanted.wanted_tools.get(&s.id));
                value["deniedTools"] = json!(row.and_then(|r| r.denied_tools.as_deref()));
                value["desiredDeniedTools"] = json!(wanted.wanted_denied_tools.get(&s.id));
                value["status"] = json!(status);
                services.push(value);
            }
        }
        let cleanup = doc.plugins.cleanup.get(id).is_some_and(|p| !p.is_empty());
        let summary = if cleanup {
            "error"
        } else if !wanted.enabled {
            "disabled"
        } else if package.is_none() {
            "needs_setup"
        } else {
            "enabled"
        };
        let skills = package
            .as_ref()
            .map(|p| p.skills.as_slice())
            .unwrap_or_default();
        items.push(json!({"id":id,"name":id,"source":"external","origin":wanted.origin,
            "digest":wanted.digest,"recoveryDigest":wanted.recovery.as_ref().map(|r|&r.digest),"description":package.as_ref().and_then(|p|p.description.as_deref()),
            "version":package.as_ref().and_then(|p|p.version.as_deref()),"icon":"external",
            "status":summary,"authKind":"none","hasCredential":false,"options":[],
            "installed":true,"enabled":wanted.enabled,"cleanupPending":cleanup,"packageReady":package.is_some(),
            "mcpStatus":if !wanted.enabled {"disabled"} else if package.is_none(){"needs_setup"} else {"not_checked"},
            "skillStatus":if !wanted.enabled {"disabled"} else if skills.is_empty(){"unavailable"} else {"mounted"},
            "diagnostic":if cleanup{Some("plugin_cleanup_pending")}else if package.is_none(){Some("plugin_external_package_missing")}else{None},
            "services":services,"skills":skills}));
    }
    // A failure is owned by the removed plugin and visible until retried.
    for (id, pending) in &doc.plugins.cleanup {
        if !doc.plugins.external.contains_key(id)
            && (!pending.external_credentials.is_empty() || !pending.external_digests.is_empty())
        {
            items.push(json!({"id":id,"name":id,"source":"external","icon":"external","status":"error",
                "authKind":"none","hasCredential":false,"options":[],"installed":false,"enabled":false,
                "cleanupPending":true,"packageReady":false,"mcpStatus":"unavailable","skillStatus":"unavailable",
                "diagnostic":"plugin_cleanup_pending","services":[],"skills":[]}));
        }
    }
    Ok(items)
}
