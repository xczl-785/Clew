//! Per-Thread settings, independent of the active Agent's JSONL writer.
use super::{JsonlThreadStore, ThreadStoreError};
use crate::{RepositoryBinding, approvals::ApprovalMode};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{SystemTime, UNIX_EPOCH},
};

const SCHEMA_VERSION: u32 = 1;

#[derive(Clone, Debug)]
pub struct ThreadPermissionStore {
    inner: Arc<PermissionFile>,
}

#[derive(Debug)]
struct PermissionFile {
    thread_path: PathBuf,
    path: PathBuf,
    thread_id: String,
    mode: Mutex<ApprovalMode>,
    #[cfg(test)]
    fail_replace: std::sync::atomic::AtomicBool,
}

#[derive(Serialize, Deserialize)]
struct PermissionData {
    schema_version: u32,
    thread_id: String,
    mode: ApprovalMode,
}

impl ThreadPermissionStore {
    /// Initialize exactly one Thread's mode; existing or missing metadata is never defaulted.
    pub fn create(store: &JsonlThreadStore, mode: ApprovalMode) -> Result<Self, ThreadStoreError> {
        let owner = Self::owner(store, mode)?;
        match fs::symlink_metadata(owner.path()) {
            Ok(_) => return Err(ThreadStoreError::AlreadyExists),
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(ThreadStoreError::Io(error.kind())),
        }
        owner.write(mode)?;
        Ok(owner)
    }

    /// Read the saved mode; a missing, malformed, or foreign sidecar is an error.
    pub fn open(store: &JsonlThreadStore) -> Result<Self, ThreadStoreError> {
        let owner = Self::owner(store, ApprovalMode::Ask)?;
        let data = owner.read()?;
        *owner
            .inner
            .mode
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = data.mode;
        Ok(owner)
    }

    /// Observe a saved root Thread's mode without opening its history for writing.
    pub fn observe_saved(
        thread_path: &Path,
        repository: &RepositoryBinding,
        thread_id: &str,
    ) -> Result<ApprovalMode, ThreadStoreError> {
        let owner =
            Self::owner_from_identity(thread_path, repository, thread_id, ApprovalMode::Ask)?;
        let header = JsonlThreadStore::inspect_header(&owner.inner.thread_path)?;
        if header.thread_id != thread_id || header.subagent_origin.is_some() {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        if &header.repository != repository {
            return Err(ThreadStoreError::RepositoryMismatch);
        }
        Ok(owner.read()?.mode)
    }

    fn owner(store: &JsonlThreadStore, mode: ApprovalMode) -> Result<Self, ThreadStoreError> {
        Self::owner_from_identity(store.path(), store.repository(), store.thread_id(), mode)
    }

    fn owner_from_identity(
        thread_path: &Path,
        repository: &RepositoryBinding,
        thread_id: &str,
        mode: ApprovalMode,
    ) -> Result<Self, ThreadStoreError> {
        let thread_path = fs::canonicalize(thread_path).map_err(io_error)?;
        let path = thread_path.with_extension("permissions.json");
        super::ensure_state_outside_repository(&path, repository, false)?;
        Ok(Self {
            inner: Arc::new(PermissionFile {
                thread_path,
                path,
                thread_id: thread_id.to_owned(),
                mode: Mutex::new(mode),
                #[cfg(test)]
                fail_replace: std::sync::atomic::AtomicBool::new(false),
            }),
        })
    }

    pub fn mode(&self) -> ApprovalMode {
        *self
            .inner
            .mode
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn thread_id(&self) -> &str {
        &self.inner.thread_id
    }

    pub fn path(&self) -> &Path {
        &self.inner.path
    }

    /// Persist first, then publish the new value to every clone.
    pub fn set_mode(&self, mode: ApprovalMode) -> Result<(), ThreadStoreError> {
        let mut current = self
            .inner
            .mode
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let thread = fs::symlink_metadata(&self.inner.thread_path).map_err(io_error)?;
        if !thread.file_type().is_file() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        // A stale handle must not recreate metadata after catalog deletion or
        // overwrite another Thread's metadata at the same pathname.
        self.read()?;
        self.write(mode)?;
        *current = mode;
        Ok(())
    }

    #[cfg(test)]
    pub(super) fn fail_next_replace(&self) {
        self.inner
            .fail_replace
            .store(true, std::sync::atomic::Ordering::SeqCst);
    }

    fn read(&self) -> Result<PermissionData, ThreadStoreError> {
        let metadata = fs::metadata(self.path()).map_err(io_error)?;
        if !metadata.file_type().is_file() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let bytes = super::file_io::retry_io(|| fs::read(self.path())).map_err(io_error)?;
        let data: PermissionData =
            serde_json::from_slice(&bytes).map_err(|_| ThreadStoreError::InvalidRecord)?;
        if data.thread_id != self.thread_id() {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        Ok(data)
    }

    fn write(&self, mode: ApprovalMode) -> Result<(), ThreadStoreError> {
        let bytes = serde_json::to_vec(&PermissionData {
            schema_version: SCHEMA_VERSION,
            thread_id: self.thread_id().to_owned(),
            mode,
        })
        .expect("permission metadata serializes");
        let temporary = self.path().with_extension(format!(
            "tmp-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut file = super::file_io::retry_io(|| {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
        })
        .map_err(io_error)?;
        let written = file.write_all(&bytes).and_then(|_| file.sync_all());
        drop(file);
        #[cfg(test)]
        let written = written.and_then(|()| {
            if self
                .inner
                .fail_replace
                .swap(false, std::sync::atomic::Ordering::SeqCst)
            {
                Err(std::io::Error::other(
                    "injected permission replacement failure",
                ))
            } else {
                Ok(())
            }
        });
        let result = written.and_then(|()| {
            super::file_io::retry_io(|| crate::state_files::replace(&temporary, self.path()))
        });
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result.map_err(io_error)
    }
}

fn io_error(error: std::io::Error) -> ThreadStoreError {
    if error.kind() == ErrorKind::NotFound {
        ThreadStoreError::NotFound
    } else {
        ThreadStoreError::Io(error.kind())
    }
}
