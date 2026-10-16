use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::repository::RepositoryBinding;
use crate::thread_store::{JsonlThreadStore, ThreadStoreError, acquire_thread_lock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationCatalogError {
    ApplicationDataUnavailable,
    StateInsideRepository,
    InvalidConversationPath,
    CurrentThread,
    ThreadAlreadyActive,
    Io(ErrorKind),
    ThreadStore(ThreadStoreError),
}

#[derive(Debug, Clone)]
pub struct ConversationCatalogEntry {
    path: PathBuf,
    thread_id: Option<String>,
    history_len: Option<usize>,
    modified: Option<SystemTime>,
    inspect_error: Option<ThreadStoreError>,
    user_messages: Vec<String>,
}

impl ConversationCatalogEntry {
    pub fn user_messages(&self) -> &[String] {
        &self.user_messages
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn thread_id(&self) -> Option<&str> {
        self.thread_id.as_deref()
    }

    pub fn history_len(&self) -> Option<usize> {
        self.history_len
    }

    pub fn modified(&self) -> Option<SystemTime> {
        self.modified
    }

    pub fn inspect_error(&self) -> Option<&ThreadStoreError> {
        self.inspect_error.as_ref()
    }
}

#[derive(Debug, Clone)]
pub struct ConversationCatalog {
    repository: RepositoryBinding,
    workspace_dir: PathBuf,
}

impl ConversationCatalog {
    pub fn for_repository(repository: RepositoryBinding) -> Result<Self, ConversationCatalogError> {
        let app_data = platform_application_data_dir()?;
        Self::at(app_data, repository)
    }

    pub fn at(
        app_data_dir: impl AsRef<Path>,
        repository: RepositoryBinding,
    ) -> Result<Self, ConversationCatalogError> {
        let prospective_app_data = canonicalize_with_missing_tail(app_data_dir.as_ref())?;
        if prospective_app_data.starts_with(repository.root()) {
            return Err(ConversationCatalogError::StateInsideRepository);
        }
        fs::create_dir_all(&prospective_app_data)
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        let app_data_dir = fs::canonicalize(&prospective_app_data)
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        if app_data_dir.starts_with(repository.root()) {
            return Err(ConversationCatalogError::StateInsideRepository);
        }
        let threads_dir = ensure_direct_child_directory(
            &app_data_dir,
            &app_data_dir.join("threads"),
            &repository,
        )?;
        let workspace_dir = ensure_direct_child_directory(
            &threads_dir,
            &threads_dir.join(workspace_key(repository.root())),
            &repository,
        )?;
        if workspace_dir.starts_with(repository.root()) {
            return Err(ConversationCatalogError::StateInsideRepository);
        }
        Ok(Self {
            repository,
            workspace_dir,
        })
    }

    pub fn repository(&self) -> &RepositoryBinding {
        &self.repository
    }

    pub fn workspace_dir(&self) -> &Path {
        &self.workspace_dir
    }

    pub fn create(&self, thread_id: &str) -> Result<JsonlThreadStore, ConversationCatalogError> {
        if thread_id.is_empty()
            || !thread_id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
        {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        let path = self.workspace_dir.join(format!("{thread_id}.jsonl"));
        JsonlThreadStore::create(path, thread_id, &self.repository)
            .map_err(ConversationCatalogError::ThreadStore)
    }

    pub fn list(&self) -> Result<Vec<ConversationCatalogEntry>, ConversationCatalogError> {
        let entries = fs::read_dir(&self.workspace_dir)
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        let mut conversations = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| ConversationCatalogError::Io(error.kind()))?;
            let path = entry.path();
            if !entry
                .file_type()
                .map_err(|error| ConversationCatalogError::Io(error.kind()))?
                .is_file()
            {
                continue;
            }
            if path.extension().and_then(|value| value.to_str()) != Some("jsonl") {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|value| value.modified().ok());
            match JsonlThreadStore::inspect(&path) {
                Ok(inspection) if inspection.repository().root() == self.repository.root() => {
                    conversations.push(ConversationCatalogEntry {
                        path,
                        thread_id: Some(inspection.thread_id().to_owned()),
                        history_len: Some(inspection.history_len()),
                        modified,
                        inspect_error: None,
                        user_messages: inspection.user_messages().to_vec(),
                    });
                }
                Ok(_) => {}
                Err(error) => conversations.push(ConversationCatalogEntry {
                    path,
                    thread_id: None,
                    history_len: None,
                    modified,
                    inspect_error: Some(error),
                    user_messages: Vec::new(),
                }),
            }
        }
        conversations.sort_by(|left, right| {
            right
                .modified
                .cmp(&left.modified)
                .then_with(|| left.path.cmp(&right.path))
        });
        Ok(conversations)
    }

    pub fn delete(
        &self,
        path: impl AsRef<Path>,
        current: Option<&Path>,
    ) -> Result<(), ConversationCatalogError> {
        let path = path.as_ref();
        if path.parent() != Some(self.workspace_dir.as_path())
            || path.extension().and_then(|value| value.to_str()) != Some("jsonl")
        {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        if current == Some(path) {
            return Err(ConversationCatalogError::CurrentThread);
        }
        let canonical_path =
            fs::canonicalize(path).map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        if canonical_path.parent() != Some(self.workspace_dir.as_path()) {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        let lock = acquire_thread_lock(&canonical_path).map_err(|error| match error {
            ThreadStoreError::ThreadAlreadyActive => ConversationCatalogError::ThreadAlreadyActive,
            other => ConversationCatalogError::ThreadStore(other),
        })?;
        fs::remove_file(&canonical_path)
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        drop(lock);
        Ok(())
    }
}

fn ensure_direct_child_directory(
    expected_parent: &Path,
    path: &Path,
    repository: &RepositoryBinding,
) -> Result<PathBuf, ConversationCatalogError> {
    match fs::symlink_metadata(path) {
        Ok(_) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {
            fs::create_dir(path).map_err(|error| ConversationCatalogError::Io(error.kind()))?
        }
        Err(error) => return Err(ConversationCatalogError::Io(error.kind())),
    }
    let canonical =
        fs::canonicalize(path).map_err(|error| ConversationCatalogError::Io(error.kind()))?;
    if canonical.parent() != Some(expected_parent) {
        return Err(ConversationCatalogError::InvalidConversationPath);
    }
    if canonical.starts_with(repository.root()) {
        return Err(ConversationCatalogError::StateInsideRepository);
    }
    Ok(canonical)
}

fn canonicalize_with_missing_tail(path: &Path) -> Result<PathBuf, ConversationCatalogError> {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        env::current_dir()
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?
            .join(path)
    };
    let mut existing = absolute.as_path();
    let mut missing = Vec::<OsString>::new();
    loop {
        match fs::symlink_metadata(existing) {
            Ok(_) => break,
            Err(error) if error.kind() == ErrorKind::NotFound => {
                let name = existing
                    .file_name()
                    .ok_or(ConversationCatalogError::InvalidConversationPath)?;
                missing.push(name.to_os_string());
                existing = existing
                    .parent()
                    .ok_or(ConversationCatalogError::InvalidConversationPath)?;
            }
            Err(error) => return Err(ConversationCatalogError::Io(error.kind())),
        }
    }
    let mut canonical =
        fs::canonicalize(existing).map_err(|error| ConversationCatalogError::Io(error.kind()))?;
    for component in missing.iter().rev() {
        canonical.push(component);
    }
    Ok(canonical)
}

fn platform_application_data_dir() -> Result<PathBuf, ConversationCatalogError> {
    #[cfg(target_os = "windows")]
    {
        return non_empty_environment_path("LOCALAPPDATA").map(|path| path.join("CodebaseAgent"));
    }
    #[cfg(target_os = "macos")]
    {
        return non_empty_environment_path("HOME")
            .map(|path| path.join("Library/Application Support/CodebaseAgent"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        if let Ok(path) = non_empty_environment_path("XDG_DATA_HOME") {
            return Ok(path.join("codebase-agent"));
        }
        return non_empty_environment_path("HOME")
            .map(|path| path.join(".local/share/codebase-agent"));
    }
    #[allow(unreachable_code)]
    Err(ConversationCatalogError::ApplicationDataUnavailable)
}

fn non_empty_environment_path(name: &str) -> Result<PathBuf, ConversationCatalogError> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or(ConversationCatalogError::ApplicationDataUnavailable)
}

fn workspace_key(path: &Path) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}
