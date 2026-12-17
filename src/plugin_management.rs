//! One owner for built-in plugin intent and its MCP projection. ConfigStore's
//! byte version arbitrates against concurrent manual MCP, Skills, and model edits.
use crate::{
    app_config::ConfigFile,
    config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind},
    mcp_auth::McpAuthVault,
};
use clew::{
    RepositoryBinding, TurnCancellation,
    local_data_root::LocalDataRoot,
    mcp::{McpConfig, McpOwner, McpProbeStatus, McpServerConfig, McpTransport},
    plugins::{
        self, CONTEXT7 as ID, CONTEXT7_ENDPOINT as ENDPOINT, CONTEXT7_FILES as FILES,
        CONTEXT7_SERVER as SERVER, CONTEXT7_SKILL as SKILL, CONTEXT7_SKILL_DESCRIPTION,
        CONTEXT7_TOOLS as TOOLS, PluginInstall,
    },
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::{self, File, OpenOptions},
    io::ErrorKind,
    path::Path,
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
fn owned(row: &McpServerConfig) -> bool {
    matches!(&row.owner,McpOwner::Plugin(id) if id==ID)
}
fn owned_mcp(doc: &ConfigFile) -> Option<&McpServerConfig> {
    doc.mcp.servers.get(SERVER).filter(|row| owned(row))
}
fn bearer(row: &McpServerConfig) -> Option<&str> {
    match &row.transport {
        McpTransport::BearerHttp(reference) => Some(reference),
        _ => None,
    }
}
fn server(enabled: bool, transport: McpTransport) -> McpServerConfig {
    McpServerConfig {
        owner: McpOwner::Plugin(ID.into()),
        enabled,
        transport,
        url: ENDPOINT.into(),
        enabled_tools: TOOLS.iter().map(|tool| (*tool).into()).collect(),
        allow_resources: false,
    }
}
fn project(doc: &mut ConfigFile, enabled: bool) {
    let row = match doc.mcp.servers.get(SERVER) {
        Some(saved) if owned(saved) => Some(server(enabled, saved.transport.clone())),
        Some(_) => None, // a manual or foreign owner wins; Skills remain independently mounted
        None if doc
            .mcp
            .servers
            .values()
            .any(|row| matches!(&row.owner, McpOwner::Plugin(_))) =>
        {
            None
        }
        None => Some(server(enabled, McpTransport::StreamableHttp)),
    };
    if let Some(row) = row {
        doc.mcp.servers.insert(SERVER.into(), row);
    }
}
pub(crate) fn effective_mcp(doc: &ConfigFile, root: Option<&LocalDataRoot>) -> McpConfig {
    let mut out = doc.mcp.clone();
    out.servers.retain(|id, row| {
        row.owner == McpOwner::Manual
            || (id == SERVER
                && owned(row)
                && doc.plugins.enabled(ID)
                && root.is_none_or(plugins::mcp_present)
                && matches!(
                    row.transport,
                    McpTransport::StreamableHttp | McpTransport::BearerHttp(_)
                )
                && *row == server(true, row.transport.clone()))
    });
    out
}
fn view(
    base: &ConfigSnapshot,
    root: &LocalDataRoot,
    checked: Option<Result<(), &'static str>>,
) -> Reply {
    let doc = document(base)?;
    let pending = doc.plugins.cleanup_pending || !doc.plugins.retired_credentials.is_empty();
    let installed = doc.plugins.installed.contains_key(ID);
    let enabled = doc.plugins.enabled(ID);
    let mcp = owned_mcp(doc);
    let credential = mcp.and_then(bearer).is_some();
    let skill_ready = installed && plugins::skill_present(root);
    let skill_enabled = skill_ready
        && !doc
            .skills
            .disabled
            .iter()
            .any(|path| path == &plugins::skill_root(root).join("SKILL.md"));
    let skill_status = if !installed {
        "not_installed"
    } else if !enabled || !skill_enabled && skill_ready {
        "disabled"
    } else if skill_ready {
        "mounted"
    } else {
        "error"
    };
    let mcp_ready = enabled
        && effective_mcp(doc, Some(root))
            .servers
            .get(SERVER)
            .is_some_and(owned);
    let (mcp_status, diagnostic) = match (installed, enabled, mcp_ready, checked) {
        (false, _, _, _) => ("unavailable", None),
        (_, false, _, _) => ("disabled", None),
        (_, _, false, _) => (
            "error",
            Some(if mcp.is_none() {
                "plugin_mcp_owner_conflict"
            } else {
                "plugin_mcp_package_invalid"
            }),
        ),
        (_, _, _, Some(Ok(()))) => ("connected", None),
        (_, _, _, Some(Err(code))) => ("error", Some(code)),
        _ => ("not_checked", None),
    };
    let status = if pending || mcp_status == "error" {
        "error"
    } else if !installed {
        "not_installed"
    } else if !enabled {
        "disabled"
    } else if mcp_status == "connected" {
        "connected"
    } else {
        "enabled"
    };
    Ok(json!({"version":base.desktop_revision(),"items":[{
        "id":ID,"name":"Context7","description":"Up-to-date documentation and code examples for libraries and frameworks.",
        "version":"1.0.0","homepage":"https://context7.com","status":status,
        "installed":installed || doc.plugins.cleanup_pending,"enabled":enabled,"hasCredential":credential,
        "mcpStatus":mcp_status,"skillStatus":skill_status,
        "diagnostic":if pending {Some("plugin_cleanup_pending")} else {diagnostic},
        "mcp":{"id":SERVER,"transport":"streamable_http","endpoint":ENDPOINT,"enabledTools":TOOLS},
        "skill":{"name":SKILL,"description":CONTEXT7_SKILL_DESCRIPTION}
    }]}))
}
pub(crate) fn list(store: &ConfigStore, root: &LocalDataRoot) -> Reply {
    view(&load(store, None)?, root, None)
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
    let f = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .map_err(|_| "plugin_write_failed")?;
    f.try_lock().map_err(|_| "busy")?;
    Ok(f)
}
fn install_package(root: &LocalDataRoot) -> Result<(), &'static str> {
    if plugins::context7_endpoint(FILES[1].1).is_none() {
        return Err("plugin_mcp_package_invalid");
    }
    let target = plugins::directory(root);
    if fs::symlink_metadata(&target).is_ok() {
        return Err("plugin_directory_exists");
    }
    let parent = target.parent().ok_or("protected_path")?;
    let stage = tempfile::Builder::new()
        .prefix(".context7-install-")
        .tempdir_in(parent)
        .map_err(|_| "plugin_write_failed")?;
    for (name, data) in FILES {
        let file = stage.path().join(name);
        fs::create_dir_all(file.parent().ok_or("protected_path")?)
            .map_err(|_| "plugin_write_failed")?;
        fs::write(file, data).map_err(|_| "plugin_write_failed")?;
    }
    fs::rename(stage.path(), target).map_err(|_| "plugin_write_failed")
}
fn remove_package(root: &LocalDataRoot) -> Result<(), &'static str> {
    let target = plugins::directory(root);
    match fs::symlink_metadata(&target) {
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) if direct_dir(&target) => {
            fs::remove_dir_all(target).map_err(|_| "plugin_cleanup_pending")
        }
        _ => Err("plugin_cleanup_pending"),
    }
}

trait PluginCredentials {
    fn create(&self, secret: &str) -> Result<String, &'static str>;
    fn clear(&self, reference: &str) -> Result<(), &'static str>;
}
impl PluginCredentials for McpAuthVault {
    fn create(&self, secret: &str) -> Result<String, &'static str> {
        self.create_bearer(SERVER, ENDPOINT, secret)
            .map_err(|error| match error {
                clew::mcp::oauth::OAuthError::InvalidToken => "plugin_invalid_credential",
                _ => "plugin_credential_unavailable",
            })
    }
    fn clear(&self, reference: &str) -> Result<(), &'static str> {
        self.clear_bearer(SERVER, ENDPOINT, reference)
            .map_err(|_| "plugin_cleanup_pending")
    }
}

pub(crate) fn edit(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    action: Action,
    secret: Option<&str>,
) -> Reply {
    edit_with(
        store,
        root,
        version,
        id,
        action,
        secret,
        &McpAuthVault::system(root, store),
    )
}
fn edit_with(
    store: &ConfigStore,
    root: &LocalDataRoot,
    version: &str,
    id: &str,
    action: Action,
    secret: Option<&str>,
    vault: &impl PluginCredentials,
) -> Reply {
    if id != ID || (matches!(action, Action::CredentialSave) != secret.is_some()) {
        return Err("invalid_plugin_edit");
    }
    store.ensure_writable().map_err(|_| "protected_path")?;
    let _lock = lifecycle_lock(root)?;
    let base = load(store, Some(version))?;
    let old = document(&base)?;
    let mut next = old.clone();
    let installed = old.plugins.installed.contains_key(ID);
    let mut created_ref = None;
    let mut created_files = false;
    match action {
        Action::Install => {
            if installed {
                return view(&base, root, None);
            }
            if old.plugins.cleanup_pending {
                return Err("plugin_cleanup_pending");
            }
            install_package(root)?;
            created_files = true;
            next.plugins
                .installed
                .insert(ID.into(), PluginInstall { enabled: true });
            project(&mut next, true);
        }
        Action::Enable | Action::Disable => {
            let wanted = next
                .plugins
                .installed
                .get_mut(ID)
                .ok_or("plugin_not_installed")?;
            let enabled = matches!(action, Action::Enable);
            wanted.enabled = enabled;
            project(&mut next, enabled);
        }
        Action::CredentialSave | Action::CredentialClear => {
            if !installed {
                return Err("plugin_not_installed");
            }
            let entry = next
                .mcp
                .servers
                .get_mut(SERVER)
                .filter(|row| owned(row))
                .ok_or("plugin_mcp_owner_conflict")?;
            if let Some(old) = bearer(entry) {
                next.plugins.retired_credentials.push(old.into());
            }
            if let Some(secret) = secret {
                let reference = vault.create(secret)?;
                created_ref = Some(reference.clone());
                entry.transport = McpTransport::BearerHttp(reference);
            } else {
                entry.transport = McpTransport::StreamableHttp;
            }
        }
        Action::Uninstall => {
            if !installed && !old.plugins.cleanup_pending {
                return view(&base, root, None);
            }
            next.plugins.installed.remove(ID);
            next.plugins.cleanup_pending = true;
            if let Some(row) = owned_mcp(&next) {
                if let Some(old) = bearer(row) {
                    next.plugins.retired_credentials.push(old.into());
                }
                next.mcp.servers.remove(SERVER);
            }
            let owned_path = plugins::directory(root);
            next.skills
                .disabled
                .retain(|path| !path.starts_with(&owned_path));
        }
    }
    let saved = match save(store, &base, &next) {
        Ok(saved) => saved,
        Err(err) => {
            if created_files {
                let _ = remove_package(root);
            }
            if let Some(reference) = created_ref.as_deref() {
                let _ = vault.clear(reference);
            }
            return Err(err);
        }
    };
    // Roll-forward cleanup remains explicitly retryable after loss of access or crash.
    // No result asserts full uninstall until files and retired protected entries are gone.
    let mut settled = document(&saved)?.clone();
    let before = settled.plugins.retired_credentials.len();
    settled
        .plugins
        .retired_credentials
        .retain(|reference| vault.clear(reference).is_err());
    let mut changed = settled.plugins.retired_credentials.len() != before;
    if settled.plugins.cleanup_pending
        && settled.plugins.retired_credentials.is_empty()
        && remove_package(root).is_ok()
    {
        settled.plugins.cleanup_pending = false;
        changed = true;
    }
    if changed {
        return view(&save(store, &saved, &settled)?, root, None);
    }
    view(&saved, root, None)
}

pub(crate) async fn check(
    store: &ConfigStore,
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    version: &str,
    id: &str,
) -> Reply {
    if id != ID {
        return Err("invalid_plugin_edit");
    }
    let base = load(store, Some(version))?;
    let doc = document(&base)?;
    if !doc.plugins.enabled(ID)
        || !effective_mcp(doc, Some(root))
            .servers
            .get(SERVER)
            .is_some_and(owned)
    {
        return view(&base, root, None);
    }
    let report = crate::mcp_management::check(
        store,
        version,
        SERVER,
        repo,
        Some(root),
        &TurnCancellation::new(),
    )
    .await
    .map_err(crate::mcp_management::EditError::code)?;
    let check = if report.status == McpProbeStatus::Available
        && TOOLS.iter().all(|wanted| {
            report
                .tools
                .iter()
                .any(|tool| tool.name == *wanted && tool.schema_supported)
        }) {
        Ok(())
    } else {
        Err(report.code.unwrap_or("plugin_tools_unavailable"))
    };
    view(&load(store, Some(version))?, root, Some(check))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::BTreeMap,
    };

    #[derive(Default)]
    struct Vault {
        records: RefCell<BTreeMap<String, String>>,
        count: Cell<usize>,
        failed_purge: Cell<bool>,
    }
    impl PluginCredentials for Vault {
        fn create(&self, secret: &str) -> Result<String, &'static str> {
            self.count.set(self.count.get() + 1);
            let reference = format!("mcp-bearer-fixture-{}", self.count.get());
            self.records
                .borrow_mut()
                .insert(reference.clone(), secret.into());
            Ok(reference)
        }
        fn clear(&self, reference: &str) -> Result<(), &'static str> {
            if self.failed_purge.get() {
                return Err("storage unavailable");
            }
            self.records.borrow_mut().remove(reference);
            Ok(())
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
            edit_with(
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

    #[test]
    fn lifecycle_updates_live_skill_roots_and_keeps_manual_rows_and_secret_values_outside_config() {
        let f = Fixture::new();
        let base = load(&f.store, None).unwrap();
        let mut doc = document(&base).unwrap().clone();
        let mut manual = server(true, McpTransport::StreamableHttp);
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
            edit_with(&f.store, &f.root, &old, ID, Action::Disable, None, &f.vault),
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
        fs::write(plugins::directory(&f.root).join("mcp.json"), "broken").unwrap();
        let state = list(&f.store, &f.root).unwrap();
        assert_eq!(state["items"][0]["mcpStatus"], "error");
        assert!(f.mounted_skill(&skills));

        let unloaded = f.run(Action::Uninstall, None);
        assert_eq!(unloaded["items"][0]["status"], "not_installed");
        assert!(!plugins::directory(&f.root).exists());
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
        fn create(&self, secret: &str) -> Result<String, &'static str> {
            self.create(secret).map_err(|_| "private_keychain_write")
        }
        fn clear(&self, reference: &str) -> Result<(), &'static str> {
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
            edit_with(&f.store, &f.root, &f.version(), ID, action, secret, &vault).unwrap()
        };
        let secret = "ctx7sk-isolated-native-test";
        apply(Action::Install, None);
        let saved = apply(Action::CredentialSave, Some(secret));
        let doc = load(&f.store, None)
            .unwrap()
            .document
            .unwrap_or_else(|_| panic!("valid document"));
        let reference = bearer(owned_mcp(&doc).unwrap()).unwrap();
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
        let mut manual = server(true, McpTransport::StreamableHttp);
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
}
