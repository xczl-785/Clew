//! The single application configuration owner: editable document, versioned commit and recovery.
// UI consumers are connected in the next slice; no Agent or Thread ownership belongs here.

use crate::app_config::{AppConfig, Authentication, ConfigFile};
use crate::credentials::CredentialStore;
use clew::i18n::{Text, messages};
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component, Path, PathBuf};

mod migration;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigStoreErrorKind {
    InvalidConfiguration,
    Unreadable,
    VersionConflict,
    Busy,
    WriteProtected,
    CredentialStorage,
    WriteFailed,
    BackupUnavailable,
}

fn config_error_code(kind: ConfigStoreErrorKind) -> &'static str {
    match kind {
        ConfigStoreErrorKind::InvalidConfiguration => "invalid_configuration",
        ConfigStoreErrorKind::Unreadable => "unreadable",
        ConfigStoreErrorKind::VersionConflict => "version_conflict",
        ConfigStoreErrorKind::Busy => "busy",
        ConfigStoreErrorKind::WriteProtected => "write_protected",
        ConfigStoreErrorKind::CredentialStorage => "credential_storage",
        ConfigStoreErrorKind::WriteFailed => "write_failed",
        ConfigStoreErrorKind::BackupUnavailable => "backup_unavailable",
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ConfigStoreError {
    pub kind: ConfigStoreErrorKind,
    pub cleanup_failed: bool,
}
impl ConfigStoreError {
    pub(crate) fn message(&self) -> clew::i18n::Message {
        use clew::i18n::messages;
        let reason = match self.kind {
            ConfigStoreErrorKind::InvalidConfiguration => messages::diagnostics_config_invalid(),
            ConfigStoreErrorKind::Unreadable => messages::diagnostics_config_unreadable(),
            ConfigStoreErrorKind::VersionConflict => messages::diagnostics_config_conflict(),
            ConfigStoreErrorKind::Busy => messages::diagnostics_config_busy(),
            ConfigStoreErrorKind::WriteProtected => messages::diagnostics_config_protected(),
            ConfigStoreErrorKind::CredentialStorage => messages::diagnostics_config_credentials(),
            ConfigStoreErrorKind::WriteFailed => messages::diagnostics_config_write(),
            ConfigStoreErrorKind::BackupUnavailable => messages::diagnostics_config_backup(),
        };
        if self.cleanup_failed {
            messages::diagnostics_config_cleanup(reason)
        } else {
            reason
        }
    }
    fn new(kind: ConfigStoreErrorKind) -> Self {
        Self {
            kind,
            cleanup_failed: false,
        }
    }
}
impl std::fmt::Display for ConfigStoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self.kind {
            ConfigStoreErrorKind::InvalidConfiguration => {
                "配置字段无效；检查字段、模型协议及容量，草稿保留"
            }
            ConfigStoreErrorKind::Unreadable => "配置文件无法读取；成功重新加载前不能提交或恢复",
            ConfigStoreErrorKind::VersionConflict => {
                "配置版本已变化；草稿保留，请重新加载并确认修改"
            }
            ConfigStoreErrorKind::Busy => "另一个实例正在保存配置；等待完成后重试",
            ConfigStoreErrorKind::WriteProtected => {
                "配置路径受限或无法确认安全写入边界；检查文件位置和符号链接，使用仓库外的配置文件"
            }
            ConfigStoreErrorKind::CredentialStorage => {
                "本机凭据写入失败；检查系统凭据存储，配置未保存，草稿保留"
            }
            ConfigStoreErrorKind::WriteFailed => {
                "配置文件写入失败；检查目录权限和磁盘空间，原配置保留"
            }
            ConfigStoreErrorKind::BackupUnavailable => {
                "没有可恢复的有效备份；检查配置文件或明确新建"
            }
        };
        write!(f, "{message}")?;
        if self.cleanup_failed {
            write!(f, "；新凭据清理失败，未引用凭据可能仍留在本机存储")?;
        }
        Ok(())
    }
}

#[derive(Clone)]
pub(crate) struct ConfigSnapshot {
    version: Option<Vec<u8>>,
    readable: bool,
    pub document: Result<ConfigFile, Text>,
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
    /// Opaque compare token for local clients. Neither raw configuration nor
    /// credentials are exposed. Use the original snapshot for the actual CAS.
    pub(crate) fn desktop_revision(&self) -> String {
        match &self.version {
            None => "missing".into(),
            Some(bytes) => ring::digest::digest(&ring::digest::SHA256, bytes)
                .as_ref()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
        }
    }
    pub fn version(&self) -> ConfigVersion {
        ConfigVersion {
            bytes: self.version.clone(),
            readable: self.readable,
        }
    }
    pub fn unreadable(error: impl Into<Text>) -> Self {
        Self {
            version: None,
            readable: false,
            document: Err(error.into()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct ConfigStore {
    path: PathBuf,
    repository: Option<PathBuf>,
}

impl ConfigStore {
    pub(crate) fn repository(&self) -> Option<&Path> {
        self.repository.as_deref()
    }
    pub fn new(path: impl AsRef<Path>, repository: Option<&Path>) -> Result<Self, String> {
        Ok(Self {
            path: resolve_path(path.as_ref())?,
            repository: repository.map(resolve_path).transpose()?,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn ensure_writable(&self) -> Result<(), ConfigStoreError> {
        self.check_write_boundary()
    }

    pub fn load_model_state(&self) -> Result<Option<Vec<u8>>, Text> {
        self.load_model_file(false)
    }
    pub fn load_model_cache(&self) -> Result<Option<Vec<u8>>, Text> {
        self.load_model_file(true)
    }
    fn load_model_file(&self, cache: bool) -> Result<Option<Vec<u8>>, Text> {
        let path = self.auxiliary(if cache {
            ".model-cache.json"
        } else {
            ".model-state.json"
        });
        if fs::metadata(&path).is_ok_and(|metadata| metadata.len() > 8 * 1024 * 1024) {
            return Err(messages::management_memory_oversized().into());
        }
        read_optional(&path).map_err(|_| messages::management_memory_read().into())
    }
    /// Read the existing credential-free model metadata for the Desktop
    /// projection without constructing Accounts (which refreshes on startup).
    pub(crate) fn desktop_model_memory(&self) -> Option<crate::model_memory::ModelMemory> {
        let state = self.read_desktop_file(".model-state.json", 8 * 1024 * 1024)?;
        let mut memory = crate::model_memory::ModelMemory::decode(&state).ok()?;
        memory
            .restore_cache(&self.read_desktop_file(".model-cache.json", 8 * 1024 * 1024)?)
            .ok()?;
        Some(memory)
    }

    pub(crate) fn model_reference_bytes(&self) -> Option<Vec<u8>> {
        self.read_desktop_file(".models-dev-reference-v3.json", 32 * 1024 * 1024)
    }

    /// Public reference data is independent of the config contents, but still
    /// uses the application config lock and the existing atomic replace path.
    pub(crate) fn publish_model_reference(
        &self,
        expected: Option<&[u8]>,
        body: &[u8],
    ) -> Result<(), String> {
        let path = self.auxiliary(".models-dev-reference-v3.json");
        let temporary = self.auxiliary(".models-dev-reference-v3.tmp");
        let validate = || -> Result<(), String> {
            self.check_write_boundary().map_err(|e| e.to_string())?;
            for path in [&path, &temporary] {
                if resolve_path(path)? != *path
                    || self
                        .repository
                        .as_ref()
                        .is_some_and(|root| path.starts_with(root))
                {
                    return Err("model reference location is protected".to_owned());
                }
            }
            Ok(())
        };
        validate()?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.auxiliary(".lock"))
            .map_err(|_| "cannot open reference coordination lock")?;
        lock.try_lock()
            .map_err(|_| "model reference is being saved elsewhere")?;
        validate()?;
        if self.model_reference_bytes().as_deref() != expected {
            return Err(
                "model reference refreshed elsewhere; retaining the accepted version".into(),
            );
        }
        match fs::remove_file(&temporary) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err("cannot recover model reference temporary file".into()),
        }
        write_new_temporary(&temporary, body)?;
        let result = replace_file(&temporary, &path);
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }

    pub(crate) fn desktop_can_restore(&self) -> bool {
        self.desktop_backup().is_some()
    }

    pub(crate) fn desktop_restore(
        &self,
        base: &ConfigSnapshot,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        self.logged_change("restore", || {
            self.check_write_boundary()?;
            let bytes = self
                .desktop_backup()
                .ok_or_else(|| ConfigStoreError::new(ConfigStoreErrorKind::BackupUnavailable))?;
            self.commit_explicit_restore(base, bytes)
        })
    }

    fn desktop_backup(&self) -> Option<Vec<u8>> {
        let bytes = self.read_desktop_file(".bak", 4 * 1024 * 1024)?;
        decode(&bytes).ok()?;
        Some(bytes)
    }

    fn read_desktop_file(&self, suffix: &str, bytes: u64) -> Option<Vec<u8>> {
        let path = self.auxiliary(suffix);
        let original = fs::symlink_metadata(&path).ok()?;
        if !original.is_file() || original.len() > bytes || resolve_path(&path).ok()? != path {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        let file = options.open(&path).ok()?;
        let opened = file.metadata().ok()?;
        if !opened.is_file() || opened.len() > bytes {
            return None;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if (original.dev(), original.ino()) != (opened.dev(), opened.ino())
                || opened.nlink() != 1
            {
                return None;
            }
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
            if opened.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return None;
            }
        }
        let mut buf = Vec::new();
        file.take(bytes + 1).read_to_end(&mut buf).ok()?;
        (buf.len() as u64 <= bytes).then_some(buf)
    }
    pub fn save_model_state(
        &self,
        base: &ConfigSnapshot,
        expected: Option<&[u8]>,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.save_model_file(false, base, expected, bytes)
    }
    pub fn save_model_cache(
        &self,
        base: &ConfigSnapshot,
        expected: Option<&[u8]>,
        bytes: &[u8],
    ) -> Result<(), String> {
        self.save_model_file(true, base, expected, bytes)
    }
    fn save_model_file(
        &self,
        cache: bool,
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
        self.check_memory_boundary(cache)?;
        fs::create_dir_all(
            self.path
                .parent()
                .ok_or("configuration path needs a parent")?,
        )
        .map_err(|_| "cannot create model memory directory")?;
        self.check_memory_boundary(cache)?;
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
            self.check_memory_boundary(cache)?;
            if read_optional(&self.path)? != base.version {
                return Err("configuration changed before model memory save".to_owned());
            }
            if self
                .load_model_file(cache)
                .map_err(|_| "cannot read model memory cache")?
                .as_deref()
                != expected
            {
                return Err(
                    "model memory changed in another instance; cached result was not overwritten"
                        .to_owned(),
                );
            }
            Ok(())
        };
        check()?;
        let temporary = self.auxiliary(if cache {
            ".model-cache.tmp"
        } else {
            ".model-state.tmp"
        });
        match fs::remove_file(&temporary) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(_) => return Err("cannot recover model memory temporary file".to_owned()),
        }
        write_new_temporary(&temporary, bytes)?;
        let result = check().and_then(|()| {
            replace_file(
                &temporary,
                &self.auxiliary(if cache {
                    ".model-cache.json"
                } else {
                    ".model-state.json"
                }),
            )
        });
        if result.is_err() {
            let _ = fs::remove_file(temporary);
        }
        result
    }
    fn check_memory_boundary(&self, cache: bool) -> Result<(), String> {
        self.check_write_boundary()
            .map_err(|error| error.to_string())?;
        for suffix in if cache {
            [".model-cache.json", ".model-cache.tmp"]
        } else {
            [".model-state.json", ".model-state.tmp"]
        } {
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

    pub fn load(&self) -> Result<ConfigSnapshot, Text> {
        let operation = clew::logging::new_operation_id();
        let _span =
            tracing::info_span!("configuration", operation_id = operation.as_str()).entered();
        tracing::info!(event = "configuration_load_started");
        let result = self.load_unobserved();
        match &result {
            Ok(snapshot) if snapshot.document.is_ok() => {
                tracing::info!(event = "configuration_load_finished", result = "success")
            }
            Ok(_) => tracing::error!(
                event = "configuration_load_finished",
                result = "failed",
                reason = "invalid_configuration"
            ),
            Err(_) => tracing::error!(
                event = "configuration_load_finished",
                result = "failed",
                reason = "unreadable"
            ),
        }
        result
    }

    // Polling callers report state changes rather than each unchanged disk read.
    pub fn load_unobserved(&self) -> Result<ConfigSnapshot, Text> {
        let version = read_optional(&self.path)
            .map_err(|_| messages::diagnostics_config_read(self.path.display().to_string()))?;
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
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        self.logged_change("save", || self.save_inner(base, document))
    }

    fn save_inner(
        &self,
        base: &ConfigSnapshot,
        document: &ConfigFile,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        AppConfig::from_document_text(document)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::InvalidConfiguration))?;
        self.commit(base, migration::encode_save(base, document)?)
    }

    pub fn restore(&self, base: &ConfigSnapshot) -> Result<ConfigSnapshot, ConfigStoreError> {
        self.logged_change("restore", || self.restore_inner(base))
    }

    fn restore_inner(&self, base: &ConfigSnapshot) -> Result<ConfigSnapshot, ConfigStoreError> {
        let bytes = read_optional(&self.auxiliary(".bak"))
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::BackupUnavailable))?
            .ok_or_else(|| ConfigStoreError::new(ConfigStoreErrorKind::BackupUnavailable))?;
        decode(&bytes)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::BackupUnavailable))?;
        self.commit_explicit_restore(base, bytes)
    }

    fn logged_change(
        &self,
        stage: &'static str,
        change: impl FnOnce() -> Result<ConfigSnapshot, ConfigStoreError>,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        let operation = clew::logging::new_operation_id();
        let _span = tracing::info_span!("configuration", operation_id = operation.as_str(), stage)
            .entered();
        let started = std::time::Instant::now();
        tracing::info!(event = "configuration_change_started");
        let result = change();
        match &result {
            Ok(_) => tracing::info!(
                event = "configuration_change_finished",
                result = "success",
                elapsed_ms = started.elapsed().as_millis() as u64
            ),
            Err(error) => tracing::error!(
                event = "configuration_change_finished",
                result = "failed",
                reason = config_error_code(error.kind),
                elapsed_ms = started.elapsed().as_millis() as u64
            ),
        }
        result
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
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        let service = document
            .models
            .services
            .get_mut(service_id)
            .ok_or_else(|| ConfigStoreError::new(ConfigStoreErrorKind::InvalidConfiguration))?;
        let reference = credentials
            .create(secret)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::CredentialStorage))?;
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

    /// All application-owned files that restricted commands must not modify.
    pub(crate) fn command_protected_paths(&self) -> Vec<PathBuf> {
        std::iter::once(self.path.clone())
            .chain(
                [
                    ".lock",
                    ".tmp",
                    ".bak",
                    ".bak.tmp",
                    ".rejected",
                    ".rejected.tmp",
                    ".model-state.json",
                    ".model-state.tmp",
                    ".model-cache.json",
                    ".model-cache.tmp",
                    ".models-dev-reference-v3.json",
                    ".models-dev-reference-v3.tmp",
                ]
                .into_iter()
                .map(|suffix| self.auxiliary(suffix)),
            )
            .collect()
    }

    fn check_write_boundary(&self) -> Result<(), ConfigStoreError> {
        for path in [
            self.path.clone(),
            self.auxiliary(".lock"),
            self.auxiliary(".tmp"),
            self.auxiliary(".bak"),
            self.auxiliary(".bak.tmp"),
            self.auxiliary(".rejected"),
            self.auxiliary(".rejected.tmp"),
        ] {
            let resolved = resolve_path(&path)
                .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteProtected))?;
            if self
                .repository
                .as_ref()
                .is_some_and(|root| resolved.starts_with(root))
            {
                return Err(ConfigStoreError::new(ConfigStoreErrorKind::WriteProtected));
            }
            if fs::symlink_metadata(&path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
                return Err(ConfigStoreError::new(ConfigStoreErrorKind::WriteProtected));
            }
        }
        Ok(())
    }

    fn commit(
        &self,
        base: &ConfigSnapshot,
        bytes: Vec<u8>,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        self.commit_with_io(base, bytes, create_temporary, replace_file)
    }

    fn commit_with_io(
        &self,
        base: &ConfigSnapshot,
        bytes: Vec<u8>,
        open_temporary: impl Fn(&Path) -> std::io::Result<fs::File>,
        replace_current: impl FnOnce(&Path, &Path) -> Result<(), String>,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        tracing::debug!(
            event = "configuration_commit_check",
            stage = "version_and_write_boundary"
        );
        if !base.readable {
            return Err(ConfigStoreError::new(ConfigStoreErrorKind::Unreadable));
        }
        self.check_write_boundary()?; // Reject before creating directories, lock or temporary files.
        let parent = self
            .path
            .parent()
            .ok_or_else(|| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
        fs::create_dir_all(parent)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
        self.check_write_boundary()?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.auxiliary(".lock"))
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
        lock.try_lock().map_err(|error| {
            ConfigStoreError::new(match error {
                std::fs::TryLockError::WouldBlock => ConfigStoreErrorKind::Busy,
                std::fs::TryLockError::Error(_) => ConfigStoreErrorKind::WriteFailed,
            })
        })?;
        if read_optional(&self.path)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::Unreadable))?
            != base.version
        {
            return Err(ConfigStoreError::new(ConfigStoreErrorKind::VersionConflict));
        }
        self.check_write_boundary()?;
        // The lock proves no cooperating save still owns these exact scratch files.
        for suffix in [".tmp", ".bak.tmp", ".rejected.tmp"] {
            match fs::remove_file(self.auxiliary(suffix)) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => return Err(ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed)),
            }
        }
        let temporary = self.auxiliary(".tmp");
        write_temporary_with(&temporary, &bytes, &open_temporary)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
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
                write_temporary_with(&backup_temporary, previous, &open_temporary)
                    .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
                let replacement = replace_file(&backup_temporary, &backup);
                if replacement.is_err() {
                    let _ = fs::remove_file(&backup_temporary);
                }
                replacement
                    .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
            }
            // External editors do not honor the lock; narrow but cannot eliminate their race.
            if read_optional(&self.path)
                .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::Unreadable))?
                != base.version
            {
                return Err(ConfigStoreError::new(ConfigStoreErrorKind::VersionConflict));
            }
            self.check_write_boundary()?;
            replace_current(&temporary, &self.path)
                .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))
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
    result: Result<ConfigSnapshot, ConfigStoreError>,
    references: &[String],
    credentials: &impl CredentialStore,
) -> Result<ConfigSnapshot, ConfigStoreError> {
    let mut cleanup_failed = false;
    for reference in references {
        if credentials.delete(reference).is_err() {
            cleanup_failed = true;
        }
    }
    result.map_err(|mut error| {
        error.cleanup_failed = cleanup_failed;
        error
    })
}

fn decode(bytes: &[u8]) -> Result<ConfigFile, Text> {
    // Serde's unknown-field text can include user input; expose location but never echo JSON content.
    let document: ConfigFile = serde_json::from_slice(bytes).map_err(|error| {
        messages::diagnostics_config_structure(error.column() as u64, error.line() as u64)
    })?;
    AppConfig::from_document_text(&document)?;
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
    write_temporary_with(path, bytes, &create_temporary)
}

fn create_temporary(path: &Path) -> std::io::Result<fs::File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

fn write_temporary_with(
    path: &Path,
    bytes: &[u8],
    create: &impl Fn(&Path) -> std::io::Result<fs::File>,
) -> Result<(), String> {
    let mut file = create(path).map_err(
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

#[cfg(test)]
pub(crate) fn default_config_path() -> Result<PathBuf, String> {
    clew::local_data_root::LocalDataRoot::resolve()
        .map(|root| root.config_path())
        .map_err(|error| format!("{error}; select a file with --config"))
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
    #[test]
    fn cleanup_failure_remains_visible_in_each_language() {
        let error = super::ConfigStoreError {
            kind: super::ConfigStoreErrorKind::VersionConflict,
            cleanup_failed: true,
        };
        let message = error.message();
        for (locale, draft, cleanup) in [
            (
                "en",
                "draft retained",
                "Unreferenced credentials may remain",
            ),
            ("zh-Hans", "草稿保留", "未引用凭据可能仍留"),
            ("zh-Hant", "草稿已保留", "未引用的憑證可能仍留"),
        ] {
            let rendered = clew::i18n::LocaleSnapshot::new(locale)
                .unwrap()
                .format(&message);
            assert!(rendered.contains(draft), "{rendered}");
            assert!(rendered.contains(cleanup), "{rendered}");
        }
        assert_eq!(error.kind, super::ConfigStoreErrorKind::VersionConflict);
        assert!(error.cleanup_failed);
    }
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;

    #[test]
    fn commit_failures_have_typed_causes_and_keep_disk_untouched() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let unreadable = ConfigSnapshot::unreadable("secret raw read reason".to_owned());
        let error = store
            .save(&unreadable, &ConfigFile::default())
            .err()
            .unwrap();
        assert_eq!(error.kind, ConfigStoreErrorKind::Unreadable);
        assert!(!error.to_string().contains("secret"));
        let base = store.load().unwrap();
        fs::write(store.path(), b"{}").unwrap();
        let error = store.save(&base, &ConfigFile::default()).err().unwrap();
        assert_eq!(error.kind, ConfigStoreErrorKind::VersionConflict);
        assert_eq!(fs::read(store.path()).unwrap(), b"{}");
    }

    #[test]
    fn credential_failures_are_safe_and_cleanup_keeps_primary_cause() {
        struct BrokenCredentials {
            create_fails: bool,
        }
        impl CredentialStore for BrokenCredentials {
            fn read(&self, _: &str) -> Result<Option<String>, String> {
                Ok(None)
            }
            fn create(&self, _: &str) -> Result<String, String> {
                if self.create_fails {
                    Err("共享 fake-secret raw platform reason".to_owned())
                } else {
                    Ok("new-reference".to_owned())
                }
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                Err("fake-secret cleanup reason".to_owned())
            }
        }
        let fixture = Fixture::new();
        let store = fixture.store();
        fs::write(store.path(), include_str!("../config.example.json")).unwrap();
        let base = store.load().unwrap();
        let document = base.document.as_ref().unwrap().clone();
        let error = store
            .save_with_secret(
                &base,
                document.clone(),
                "deepseek",
                "fake-secret",
                &BrokenCredentials { create_fails: true },
            )
            .err()
            .unwrap();
        assert_eq!(error.kind, ConfigStoreErrorKind::CredentialStorage);
        assert!(!format!("{error:?} {error}").contains("fake-secret"));
        assert!(!error.cleanup_failed);
        fs::write(store.path(), b"{}").unwrap();
        let error = store
            .save_with_secret(
                &base,
                document,
                "deepseek",
                "fake-secret",
                &BrokenCredentials {
                    create_fails: false,
                },
            )
            .err()
            .unwrap();
        assert_eq!(error.kind, ConfigStoreErrorKind::VersionConflict);
        assert!(error.cleanup_failed);
        assert!(!format!("{error:?} {error}").contains("fake-secret"));
        assert_eq!(fs::read(store.path()).unwrap(), b"{}");
    }

    #[test]
    fn recovery_failures_are_backup_errors_and_blocked_write_is_write_failure() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let base = store.load().unwrap();
        assert_eq!(
            store.restore(&base).err().unwrap().kind,
            ConfigStoreErrorKind::BackupUnavailable
        );
        fs::write(store.auxiliary(".bak"), b"invalid-backup").unwrap();
        assert_eq!(
            store.restore(&base).err().unwrap().kind,
            ConfigStoreErrorKind::BackupUnavailable
        );
        fs::remove_file(store.auxiliary(".bak")).unwrap();
        fs::create_dir(store.auxiliary(".lock")).unwrap();
        assert_eq!(
            store
                .save(&base, &ConfigFile::default())
                .err()
                .unwrap()
                .kind,
            ConfigStoreErrorKind::WriteFailed
        );
        assert!(!store.path().exists());
    }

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
    fn model_state_uses_new_filename_and_ignores_legacy_memory() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let snapshot = store.load().unwrap();
        fs::write(store.auxiliary(".model-memory.json"), b"legacy").unwrap();
        assert!(store.load_model_state().unwrap().is_none());
        assert!(store.load_model_cache().unwrap().is_none());
        store.save_model_state(&snapshot, None, b"state").unwrap();
        assert!(store.auxiliary(".model-state.json").is_file());
        assert_eq!(
            fs::read(store.auxiliary(".model-memory.json")).unwrap(),
            b"legacy"
        );
    }
    #[test]
    fn model_state_and_cache_have_independent_versions() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let base = store.load().unwrap();
        store.save_model_state(&base, None, b"state").unwrap();
        store.save_model_cache(&base, None, b"cache").unwrap();
        store
            .save_model_state(&base, Some(b"state"), b"state2")
            .unwrap();
        assert_eq!(store.load_model_cache().unwrap().unwrap(), b"cache");
        assert!(store.save_model_cache(&base, None, b"stale-cache").is_err());
        assert_eq!(store.load_model_state().unwrap().unwrap(), b"state2");
        let protected = store.command_protected_paths();
        for suffix in [
            ".model-state.json",
            ".model-state.tmp",
            ".model-cache.json",
            ".model-cache.tmp",
        ] {
            assert!(protected.contains(&store.auxiliary(suffix)));
        }
    }
    #[test]
    fn model_memory_commit_is_separate_conflict_checked_and_readonly_guarded() {
        let fixture = Fixture::new();
        let store = fixture.store();
        let base = store.load().unwrap();
        store.save_model_state(&base, None, b"first").unwrap();
        assert!(!store.path().exists());
        assert_eq!(store.load_model_state().unwrap().unwrap(), b"first");
        assert!(store.save_model_state(&base, None, b"lost-update").is_err());
        fs::write(store.path(), b"{}").unwrap();
        assert!(
            store
                .save_model_state(&base, Some(b"first"), b"stale-config")
                .is_err()
        );
        let repo = fixture.0.join("repo");
        fs::create_dir(&repo).unwrap();
        let bound = ConfigStore::new(repo.join("new/config.json"), Some(&repo)).unwrap();
        let snapshot = bound.load().unwrap();
        assert!(
            bound
                .save_model_state(&snapshot, None, b"forbidden")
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
                .kind
                == ConfigStoreErrorKind::Unreadable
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
        let mut example: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        example.tools.parallel_limit = Some(1);
        fs::write(store.path(), serde_json::to_vec(&example).unwrap()).unwrap();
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
        assert_eq!(config.parallel_tools(), Some(1));
        assert_eq!(config.resolve_model(None).unwrap().profile_name, "strata");
        assert!(
            config
                .resolve_model(None)
                .unwrap()
                .display_name
                .starts_with("Local renamed")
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
            store.save(&snapshot, document).err().unwrap().kind
                == ConfigStoreErrorKind::VersionConflict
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
                .kind
                == ConfigStoreErrorKind::Busy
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
        changed.tools.parallel_limit = Some(2);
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
        assert_eq!(restored.document.unwrap().tools.parallel_limit, Some(1));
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
        let assert_write_protected = |path: PathBuf| {
            let store = ConfigStore::new(path, Some(&repo)).unwrap();
            let snapshot = store.load().unwrap();
            assert!(
                store
                    .save(&snapshot, snapshot.document.as_ref().unwrap())
                    .err()
                    .unwrap()
                    .kind
                    == ConfigStoreErrorKind::WriteProtected
            );
        };
        assert_write_protected(repo.join("config.json"));
        assert_write_protected(repo.join("new/deep/config.json"));
        let via_missing_ancestor = repo.join("new/../config.json");
        // Windows resolves `new/..` to the existing repository before the write guard.
        if cfg!(windows) {
            assert_write_protected(via_missing_ancestor);
        } else {
            assert_eq!(
                ConfigStore::new(via_missing_ancestor, Some(&repo))
                    .err()
                    .as_deref(),
                Some("invalid application config path")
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
        assert!(error.kind == ConfigStoreErrorKind::VersionConflict);
        assert!(!error.to_string().contains("fake-secret"));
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
        document.tools.parallel_limit = Some(2);
        store.save(&base, &document).unwrap();
        fs::write(store.auxiliary(".tmp"), b"another crash write").unwrap();
        let restored = store.restore(&store.load().unwrap()).unwrap();
        assert_eq!(restored.document.unwrap().tools.parallel_limit, Some(1));
        for suffix in [".tmp", ".bak.tmp", ".rejected.tmp"] {
            assert!(!store.auxiliary(suffix).exists());
        }
    }

    #[test]
    #[cfg_attr(
        windows,
        ignore = "requires Windows symbolic-link privilege; run explicitly with --ignored on a supported host"
    )]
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
                .kind
                == ConfigStoreErrorKind::WriteProtected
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
                .kind
                == ConfigStoreErrorKind::WriteProtected
        );
        assert_eq!(fs::read(inside).unwrap(), b"unchanged");
        assert!(!store.path().exists());
        assert!(!store.auxiliary(".tmp").exists());
    }
}
