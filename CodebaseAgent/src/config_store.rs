//! The single application configuration owner: editable document, versioned commit and recovery.
// UI consumers are connected in the next slice; no Agent or Thread ownership belongs here.

use crate::app_config::{AppConfig, Authentication, ConfigFile};
use crate::credentials::CredentialStore;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Component, Path, PathBuf};

#[derive(Clone)]
pub(crate) struct ConfigSnapshot {
    version: Option<Vec<u8>>,
    readable: bool,
    pub document: Result<ConfigFile, String>,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct ConfigVersion {
    bytes: Option<Vec<u8>>,
    readable: bool,
}

impl std::fmt::Debug for ConfigVersion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ConfigVersion(REDACTED)")
    }
}

impl ConfigSnapshot {
    pub fn version(&self) -> ConfigVersion {
        ConfigVersion {
            bytes: self.version.clone(),
            readable: self.readable,
        }
    }
    pub fn unreadable(error: String) -> Self {
        Self {
            version: None,
            readable: false,
            document: Err(error),
        }
    }
}

pub(crate) struct ConfigStore {
    path: PathBuf,
    repository: Option<PathBuf>,
}

impl ConfigStore {
    pub fn new(path: impl AsRef<Path>, repository: Option<&Path>) -> Result<Self, String> {
        Ok(Self {
            path: resolve_path(path.as_ref())?,
            repository: repository.map(resolve_path).transpose()?,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn ensure_writable(&self) -> Result<(), String> {
        self.check_write_boundary()
    }

    pub fn load_model_memory(&self) -> Result<Option<Vec<u8>>, String> {
        let path = self.auxiliary(".model-memory.json");
        if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 8 * 1024 * 1024) {
            return Err("模型记忆缓存过大，未采用".to_owned());
        }
        read_optional(&path).map_err(|_| "模型记忆缓存读取失败，配置仍可使用".to_owned())
    }
    pub fn save_model_memory(
        &self,
        base: &ConfigSnapshot,
        expected: Option<&[u8]>,
        bytes: &[u8],
    ) -> Result<(), String> {
        if !base.readable {
            return Err("配置尚未成功读取，模型记忆未写入".to_owned());
        }
        if bytes.len() > 8 * 1024 * 1024 {
            return Err("模型记忆缓存超过大小限制".to_owned());
        }
        self.check_memory_boundary()?;
        fs::create_dir_all(
            self.path
                .parent()
                .ok_or("configuration path needs a parent")?,
        )
        .map_err(|_| "cannot create model memory directory")?;
        self.check_memory_boundary()?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.auxiliary(".lock"))
            .map_err(|_| "cannot open model memory coordination lock")?;
        lock.try_lock()
            .map_err(|_| "configuration/model memory is being saved by another instance")?;
        let check = || -> Result<(), String> {
            self.check_memory_boundary()?;
            if read_optional(&self.path)? != base.version {
                return Err("configuration changed before model memory save".to_owned());
            }
            if self.load_model_memory()?.as_deref() != expected {
                return Err(
                    "model memory changed in another instance; cached result was not overwritten"
                        .to_owned(),
                );
            }
            Ok(())
        };
        check()?;
        let temporary = self.auxiliary(".model-memory.tmp");
        match fs::remove_file(&temporary) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err("cannot recover model memory temporary file".to_owned()),
        }
        write_new_temporary(&temporary, bytes)?;
        let result =
            check().and_then(|()| replace_file(&temporary, &self.auxiliary(".model-memory.json")));
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
    fn check_memory_boundary(&self) -> Result<(), String> {
        self.check_write_boundary()?;
        for suffix in [".model-memory.json", ".model-memory.tmp"] {
            let path = self.auxiliary(suffix);
            let resolved = resolve_path(&path)?;
            if self
                .repository
                .as_ref()
                .is_some_and(|root| resolved.starts_with(root))
            {
                return Err(
                    "model memory writes inside the bound repository are forbidden".to_owned(),
                );
            }
            if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
                return Err("model memory paths cannot be symbolic links".to_owned());
            }
        }
        Ok(())
    }

    pub fn load(&self) -> Result<ConfigSnapshot, String> {
        let version = read_optional(&self.path)?;
        let document = decode(version.as_deref().unwrap_or(b"{}"));
        Ok(ConfigSnapshot {
            version,
            document,
            readable: true,
        })
    }

    pub fn save(
        &self,
        base: &ConfigSnapshot,
        document: &ConfigFile,
    ) -> Result<ConfigSnapshot, String> {
        AppConfig::from_document(document)?;
        let mut bytes =
            serde_json::to_vec_pretty(document).map_err(|_| "cannot encode application config")?;
        bytes.push(b'\n');
        self.commit(base, bytes)
    }

    pub fn restore(&self, base: &ConfigSnapshot) -> Result<ConfigSnapshot, String> {
        let bytes = read_optional(&self.auxiliary(".bak"))?
            .ok_or_else(|| "no application config backup is available".to_owned())?;
        decode(&bytes)?;
        self.commit(base, bytes)
    }

    /// A replacement credential always gets a new reference before configuration commit.
    #[allow(dead_code)] // The editor is connected in slice 2; transaction behavior is already tested.
    pub fn save_with_secret(
        &self,
        base: &ConfigSnapshot,
        mut document: ConfigFile,
        service_id: &str,
        secret: &str,
        credentials: &impl CredentialStore,
    ) -> Result<ConfigSnapshot, String> {
        let service = document
            .models
            .services
            .get_mut(service_id)
            .ok_or_else(|| "unknown service for local credential".to_owned())?;
        let reference = credentials.create(secret)?;
        service.auth = Authentication::LocalCredential {
            reference: reference.clone(),
        };
        let result = self.save(base, &document);
        if result.is_err() {
            return rollback_credentials(result, &[reference], credentials);
        }
        result
    }

    fn auxiliary(&self, suffix: &str) -> PathBuf {
        let mut path = self.path.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    }

    fn check_write_boundary(&self) -> Result<(), String> {
        for path in [
            self.path.clone(),
            self.auxiliary(".lock"),
            self.auxiliary(".tmp"),
            self.auxiliary(".bak"),
            self.auxiliary(".bak.tmp"),
            self.auxiliary(".rejected"),
            self.auxiliary(".rejected.tmp"),
        ] {
            let resolved = resolve_path(&path)?;
            if self
                .repository
                .as_ref()
                .is_some_and(|root| resolved.starts_with(root))
            {
                return Err(
                    "application config writes inside the bound repository are forbidden"
                        .to_owned(),
                );
            }
            if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
                return Err(
                    "application config auxiliary paths cannot be symbolic links".to_owned(),
                );
            }
        }
        Ok(())
    }

    fn commit(&self, base: &ConfigSnapshot, bytes: Vec<u8>) -> Result<ConfigSnapshot, String> {
        if !base.readable {
            return Err("配置上次读取失败；成功重新加载前不能提交或恢复".to_owned());
        }
        self.check_write_boundary()?; // Reject before creating directories, lock or temporary files.
        let parent = self
            .path
            .parent()
            .ok_or_else(|| "configuration path needs a parent".to_owned())?;
        fs::create_dir_all(parent).map_err(|_| "cannot create application config directory")?;
        self.check_write_boundary()?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.auxiliary(".lock"))
            .map_err(|_| "cannot open application config lock")?;
        lock.try_lock()
            .map_err(|_| "application config is being saved by another instance")?;
        if read_optional(&self.path)? != base.version {
            return Err("application config changed externally; reload before saving".to_owned());
        }
        self.check_write_boundary()?;
        // The lock proves no cooperating save still owns these exact scratch files.
        for suffix in [".tmp", ".bak.tmp", ".rejected.tmp"] {
            match fs::remove_file(self.auxiliary(suffix)) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err("cannot recover application config temporary file".to_owned()),
            }
        }
        let temporary = self.auxiliary(".tmp");
        write_new_temporary(&temporary, &bytes)?;
        let result = (|| {
            if let Some(previous) = &base.version {
                // Never replace a valid recovery backup with a malformed current file.
                let suffix = if decode(previous).is_ok() {
                    ".bak"
                } else {
                    ".rejected"
                };
                let backup = self.auxiliary(suffix);
                let backup_temporary = self.auxiliary(&format!("{suffix}.tmp"));
                write_new_temporary(&backup_temporary, previous)?;
                let replacement = replace_file(&backup_temporary, &backup);
                if replacement.is_err() {
                    let _ = fs::remove_file(&backup_temporary);
                }
                replacement?;
            }
            // External editors do not honor the lock; narrow but cannot eliminate their race.
            if read_optional(&self.path)? != base.version {
                return Err(
                    "application config changed externally; reload before saving".to_owned(),
                );
            }
            self.check_write_boundary()?;
            replace_file(&temporary, &self.path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result?;
        Ok(ConfigSnapshot {
            document: decode(&bytes),
            version: Some(bytes),
            readable: true,
        })
    }
}

fn rollback_credentials(
    result: Result<ConfigSnapshot, String>,
    references: &[String],
    credentials: &impl CredentialStore,
) -> Result<ConfigSnapshot, String> {
    let mut cleanup_failed = false;
    for reference in references {
        if credentials.delete(reference).is_err() {
            cleanup_failed = true;
        }
    }
    result.map_err(|error| {
        if cleanup_failed {
            format!("{error}; unreferenced local credential cleanup failed")
        } else {
            error
        }
    })
}

fn decode(bytes: &[u8]) -> Result<ConfigFile, String> {
    // Serde's unknown-field text can include user input; expose location but never echo JSON content.
    let document: ConfigFile = serde_json::from_slice(bytes).map_err(|error| {
        format!(
            "invalid application config structure at line {}, column {}",
            error.line(),
            error.column()
        )
    })?;
    AppConfig::from_document(&document)?;
    Ok(document)
}

fn read_optional(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(format!("cannot read application config {}", path.display())),
    }
}

fn write_new_temporary(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(
            |_| "cannot create application config temporary file; previous save may need cleanup",
        )?;
    let result = file
        .write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "cannot write application config temporary file".to_owned());
    drop(file);
    if result.is_err() {
        let _ = fs::remove_file(path);
    }
    result
}

#[cfg(windows)]
fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let source: Vec<u16> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let destination: Vec<u16> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    if unsafe {
        MoveFileExW(
            source.as_ptr(),
            destination.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    } == 0
    {
        Err("cannot replace application config; previous configuration was retained".to_owned())
    } else {
        Ok(())
    }
}

#[cfg(not(windows))]
fn replace_file(source: &Path, destination: &Path) -> Result<(), String> {
    fs::rename(source, destination).map_err(|_| {
        "cannot replace application config; previous configuration was retained".to_owned()
    })
}

pub(crate) fn default_config_path() -> Result<PathBuf, String> {
    #[cfg(windows)]
    let directory = environment_path("LOCALAPPDATA")?.join("CodebaseAgent");
    #[cfg(target_os = "macos")]
    let directory = environment_path("HOME")?.join("Library/Application Support/CodebaseAgent");
    #[cfg(all(unix, not(target_os = "macos")))]
    let directory = environment_path("XDG_DATA_HOME")
        .map(|root| root.join("codebase-agent"))
        .or_else(|_| {
            environment_path("HOME").map(|root| root.join(".local/share/codebase-agent"))
        })?;
    Ok(directory.join("config.json"))
}

fn environment_path(variable: &str) -> Result<PathBuf, String> {
    std::env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| format!("{variable} is unavailable; select a file with --config"))
}

fn resolve_path(path: &Path) -> Result<PathBuf, String> {
    let absolute = if path.is_absolute() {
        path.to_owned()
    } else {
        std::env::current_dir()
            .map_err(|_| "cannot resolve current directory")?
            .join(path)
    };
    let mut existing = absolute.as_path();
    let mut missing = Vec::new();
    loop {
        match fs::symlink_metadata(existing) {
            Ok(_) => break,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                missing.push(
                    existing
                        .file_name()
                        .ok_or("invalid application config path")?
                        .to_owned(),
                );
                existing = existing.parent().ok_or("invalid application config path")?;
            }
            Err(_) => return Err("cannot resolve application config path".to_owned()),
        }
    }
    let mut resolved =
        fs::canonicalize(existing).map_err(|_| "cannot resolve application config path")?;
    for part in missing.iter().rev() {
        for component in Path::new(part).components() {
            match component {
                Component::ParentDir => {
                    resolved.pop();
                }
                Component::CurDir => {}
                Component::Normal(name) => resolved.push(name),
                _ => return Err("invalid application config path".to_owned()),
            }
        }
    }
    Ok(resolved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path =
                std::env::temp_dir().join(format!("config-owner-{}-{stamp}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
        fn store(&self) -> ConfigStore {
            ConfigStore::new(self.0.join("settings.json"), None).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            fs::remove_dir_all(&self.0).unwrap();
        }
    }
    #[test]
    fn model_memory_commit_is_separate_conflict_checked_and_readonly_guarded() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let base = store.load().unwrap();
        store.save_model_memory(&base, None, b"first").unwrap();
        assert!(!store.path().exists());
        assert_eq!(store.load_model_memory().unwrap().unwrap(), b"first");
        assert!(
            store
                .save_model_memory(&base, None, b"lost-update")
                .is_err()
        );
        fs::write(store.path(), b"{}").unwrap();
        assert!(
            store
                .save_model_memory(&base, Some(b"first"), b"stale-config")
                .is_err()
        );
        let repo = fixture.0.join("repo");
        fs::create_dir(&repo).unwrap();
        let bound = ConfigStore::new(repo.join("new/config.json"), Some(&repo)).unwrap();
        let snapshot = bound.load().unwrap();
        assert!(
            bound
                .save_model_memory(&snapshot, None, b"forbidden")
                .is_err()
        );
        assert_eq!(fs::read_dir(repo).unwrap().count(), 0);
    }
    #[derive(Default)]
    struct FakeCredentials {
        values: RefCell<BTreeMap<String, String>>,
        sequence: std::cell::Cell<u32>,
    }
    impl CredentialStore for FakeCredentials {
        fn read(&self, reference: &str) -> Result<Option<String>, String> {
            Ok(self.values.borrow().get(reference).cloned())
        }
        fn create(&self, secret: &str) -> Result<String, String> {
            let sequence = self.sequence.get() + 1;
            self.sequence.set(sequence);
            let reference = format!("fake-key-{sequence}");
            self.values
                .borrow_mut()
                .insert(reference.clone(), secret.to_owned());
            Ok(reference)
        }
        fn delete(&self, reference: &str) -> Result<(), String> {
            self.values.borrow_mut().remove(reference);
            Ok(())
        }
    }

    #[test]
    fn missing_and_broken_files_are_observable_without_creating_defaults() {
        let fixture = Fixture::new();
        let store = fixture.store();
        assert!(store.load().unwrap().document.is_ok());
        assert!(!store.path().exists());
        fs::write(store.path(), b"broken").unwrap();
        let snapshot = store.load().unwrap();
        assert!(snapshot.document.is_err());
        assert_eq!(fs::read(store.path()).unwrap(), b"broken");
        assert!(!store.auxiliary(".lock").exists());
    }

    #[test]
    fn unreadable_snapshot_cannot_be_treated_as_a_missing_file_for_submission() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let unreadable = ConfigSnapshot::unreadable("temporary read failure".to_owned());
        assert!(
            store
                .save(&unreadable, &ConfigFile::default())
                .err()
                .unwrap()
                .contains("重新加载")
        );
        assert!(!store.path().exists());
        assert!(!store.auxiliary(".lock").exists());
        fs::write(store.path(), b"{}").unwrap();
        assert!(store.save(&unreadable, &ConfigFile::default()).is_err());
        assert_eq!(fs::read(store.path()).unwrap(), b"{}");
        let readable = store.load().unwrap();
        assert!(
            store
                .save(&readable, readable.document.as_ref().unwrap())
                .is_ok()
        );
    }

    #[test]
    fn editing_preserves_unrelated_tools_and_stable_ids_with_missing_credentials() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let text = include_str!("../config.example.json")
            .replace("\"parallel_limit\": 2", "\"parallel_limit\": 1");
        fs::write(store.path(), text).unwrap();
        let snapshot = store.load().unwrap();
        let mut document = snapshot.document.as_ref().unwrap().clone();
        document
            .models
            .profiles
            .get_mut("strata")
            .unwrap()
            .display_name = Some("Local renamed".to_owned());
        document.models.services.get_mut("deepseek").unwrap().auth =
            Authentication::LocalCredential {
                reference: "missing-local-key".to_owned(),
            };
        document.models.default_profile = Some("strata".to_owned());
        let saved = store.save(&snapshot, &document).unwrap();
        let config = AppConfig::from_document(saved.document.as_ref().unwrap()).unwrap();
        assert_eq!(config.parallel_tools(), 1);
        assert_eq!(config.resolve_model(None).unwrap().profile_name, "strata");
        assert!(
            config
                .resolve_model(None)
                .unwrap()
                .identity()
                .starts_with("Local renamed ·")
        );
        assert_eq!(
            saved.document.unwrap().models.profiles["strata"].service,
            "strata"
        );
    }

    #[test]
    fn external_changes_and_another_instance_lock_refuse_stale_saves() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let snapshot = store.load().unwrap();
        let document = snapshot.document.as_ref().unwrap();
        fs::write(store.path(), b"{\"tools\":{\"parallel_limit\":1}}").unwrap();
        assert!(
            store
                .save(&snapshot, document)
                .err()
                .unwrap()
                .contains("changed externally")
        );
        let snapshot = store.load().unwrap();
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(store.auxiliary(".lock"))
            .unwrap();
        lock.try_lock().unwrap();
        assert!(
            store
                .save(&snapshot, snapshot.document.as_ref().unwrap())
                .err()
                .unwrap()
                .contains("another instance")
        );
        drop(lock);
        assert!(!store.auxiliary(".tmp").exists());
    }

    #[test]
    fn failed_replacement_retains_old_file_and_valid_backup_restores_a_broken_file() {
        let fixture = Fixture::new();
        let store = fixture.store();
        fs::write(store.path(), b"{\"tools\":{\"parallel_limit\":1}}").unwrap();
        let snapshot = store.load().unwrap();
        let mut changed = snapshot.document.as_ref().unwrap().clone();
        changed.tools.parallel_limit = 2;
        // A real blocked backup path fails after temporary creation and before configuration replacement.
        fs::create_dir(store.auxiliary(".bak")).unwrap();
        assert!(store.save(&snapshot, &changed).is_err());
        assert_eq!(
            fs::read(store.path()).unwrap(),
            snapshot.version.clone().unwrap()
        );
        assert!(!store.auxiliary(".tmp").exists());
        fs::remove_dir(store.auxiliary(".bak")).unwrap();
        store.save(&snapshot, &changed).unwrap();
        fs::write(store.path(), b"broken after external edit").unwrap();
        let broken = store.load().unwrap();
        assert!(broken.document.is_err());
        let restored = store.restore(&broken).unwrap();
        assert_eq!(restored.document.unwrap().tools.parallel_limit, 1);
        assert_eq!(
            fs::read(store.auxiliary(".rejected")).unwrap(),
            b"broken after external edit"
        );
    }

    #[test]
    fn bound_repository_writes_are_rejected_before_any_directory_or_lock_creation() {
        let fixture = Fixture::new();
        let repo = fixture.0.join("repo");
        fs::create_dir(&repo).unwrap();
        for path in [
            repo.join("config.json"),
            repo.join("new/deep/config.json"),
            repo.join("new/../config.json"),
        ] {
            let store = ConfigStore::new(&path, Some(&repo)).unwrap();
            let snapshot = store.load().unwrap();
            assert!(
                store
                    .save(&snapshot, snapshot.document.as_ref().unwrap())
                    .err()
                    .unwrap()
                    .contains("bound repository")
            );
        }
        assert_eq!(fs::read_dir(repo).unwrap().count(), 0);
    }

    #[test]
    fn credential_commit_conflict_keeps_old_key_and_cleans_only_new_reference() {
        let fixture = Fixture::new();
        let store = fixture.store();
        fs::write(store.path(), include_str!("../config.example.json")).unwrap();
        let credentials = FakeCredentials::default();
        let old_ref = credentials.create("old-fake-secret").unwrap();
        let base = store.load().unwrap();
        let mut document = base.document.as_ref().unwrap().clone();
        document.models.services.get_mut("deepseek").unwrap().auth =
            Authentication::LocalCredential {
                reference: old_ref.clone(),
            };
        let base = store.save(&base, &document).unwrap();
        fs::write(store.path(), b"{}").unwrap();
        let error = store
            .save_with_secret(&base, document, "deepseek", "new-fake-secret", &credentials)
            .err()
            .unwrap();
        assert!(error.contains("changed externally"));
        assert!(!error.contains("fake-secret"));
        assert_eq!(
            credentials.read(&old_ref).unwrap().as_deref(),
            Some("old-fake-secret")
        );
        assert_eq!(credentials.values.borrow().len(), 1);
        assert_eq!(fs::read(store.path()).unwrap(), b"{}");
    }

    #[test]
    fn crash_leftover_temporary_files_do_not_block_save_or_restore() {
        let fixture = Fixture::new();
        let store = fixture.store();
        fs::write(store.path(), b"{\"tools\":{\"parallel_limit\":1}}").unwrap();
        for suffix in [".tmp", ".bak.tmp", ".rejected.tmp"] {
            fs::write(store.auxiliary(suffix), b"partial crash write").unwrap();
        }
        let base = store.load().unwrap();
        let mut document = base.document.as_ref().unwrap().clone();
        document.tools.parallel_limit = 2;
        store.save(&base, &document).unwrap();
        fs::write(store.auxiliary(".tmp"), b"another crash write").unwrap();
        let restored = store.restore(&store.load().unwrap()).unwrap();
        assert_eq!(restored.document.unwrap().tools.parallel_limit, 1);
        for suffix in [".tmp", ".bak.tmp", ".rejected.tmp"] {
            assert!(!store.auxiliary(suffix).exists());
        }
    }

    #[test]
    fn repository_aliases_and_auxiliary_symlinks_cannot_bypass_write_guard() {
        let fixture = Fixture::new();
        let repo = fixture.0.join("repo");
        fs::create_dir(&repo).unwrap();
        let alias = fixture.0.join("repo-alias");
        #[cfg(windows)]
        std::os::windows::fs::symlink_dir(&repo, &alias).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&repo, &alias).unwrap();
        let store = ConfigStore::new(alias.join("new/config.json"), Some(&repo)).unwrap();
        let base = store.load().unwrap();
        assert!(
            store
                .save(&base, base.document.as_ref().unwrap())
                .err()
                .unwrap()
                .contains("bound repository")
        );
        assert_eq!(fs::read_dir(&repo).unwrap().count(), 0);
        let store = fixture.store();
        let inside = repo.join("lock-target");
        fs::write(&inside, b"unchanged").unwrap();
        #[cfg(windows)]
        std::os::windows::fs::symlink_file(&inside, store.auxiliary(".lock")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&inside, store.auxiliary(".lock")).unwrap();
        let store = ConfigStore::new(store.path(), Some(&repo)).unwrap();
        let base = store.load().unwrap();
        assert!(
            store
                .save(&base, base.document.as_ref().unwrap())
                .err()
                .unwrap()
                .contains("bound repository")
        );
        assert_eq!(fs::read(inside).unwrap(), b"unchanged");
        assert!(!store.path().exists());
        assert!(!store.auxiliary(".tmp").exists());
    }
}
