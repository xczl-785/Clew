mod archive;
#[path = "desktop_catalog.rs"]
pub mod desktop;

use std::env;
use std::ffi::OsString;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::local_data_root::LocalDataRoot;
use crate::repository::RepositoryBinding;
use crate::thread_store::{
    JsonlThreadStore, ThreadInspection, ThreadStoreError, acquire_thread_lock,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationCatalogError {
    ApplicationDataUnavailable,
    StateInsideRepository,
    InvalidConversationPath,
    InvalidConversationId,
    ThreadNotFound,
    AmbiguousThreadId,
    CurrentThread,
    ThreadAlreadyActive,
    ThreadArchived,
    ThreadNotArchived,
    InvalidArchiveState,
    Io(ErrorKind),
    ThreadStore(ThreadStoreError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationArchiveFilter {
    Active,
    Archived,
    /// Retains malformed marker rows for diagnostics; they cannot be resumed.
    All,
}

#[derive(Debug, Clone)]
pub struct ConversationCatalogEntry {
    path: PathBuf,
    thread_id: Option<String>,
    history_len: Option<usize>,
    modified: Option<SystemTime>,
    inspect_error: Option<ThreadStoreError>,
    user_messages: Vec<String>,
    custom_title: Option<String>,
    archived: Result<bool, ConversationCatalogError>,
}

impl ConversationCatalogEntry {
    /// Validated metadata observed at the time this entry was listed.
    pub fn archived(&self) -> Result<bool, ConversationCatalogError> {
        self.archived.clone()
    }

    pub fn custom_title(&self) -> Option<&str> {
        self.custom_title.as_deref()
    }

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
    /// Resolve one complete root Thread ID within the existing managed storage.
    /// Discovery is read-only and never follows linked partitions or imports files.
    pub fn find_thread(
        root: &LocalDataRoot,
        thread_id: &str,
    ) -> Result<ThreadInspection, ConversationCatalogError> {
        let inspection = Self::find_thread_any(root, thread_id)?;
        Self::ensure_resumable(inspection.path())?;
        Ok(inspection)
    }

    /// Read-only discovery even for an archived root (e.g. to restore it).
    pub fn find_thread_any(
        root: &LocalDataRoot,
        thread_id: &str,
    ) -> Result<ThreadInspection, ConversationCatalogError> {
        catalog_operation("find_thread", || {
            if !valid_thread_id(thread_id) {
                return Err(ConversationCatalogError::InvalidConversationId);
            }
            let threads = root.threads_dir();
            let metadata = match fs::symlink_metadata(&threads) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    return Err(ConversationCatalogError::ThreadNotFound);
                }
                Err(error) => return Err(ConversationCatalogError::Io(error.kind())),
            };
            if !metadata.is_dir() || metadata.file_type().is_symlink() {
                return Err(ConversationCatalogError::InvalidConversationPath);
            }
            let threads = fs::canonicalize(threads)
                .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
            let app_root = fs::canonicalize(root.path())
                .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
            if threads.parent() != Some(app_root.as_path()) {
                return Err(ConversationCatalogError::InvalidConversationPath);
            }
            let entries = fs::read_dir(&threads)
                .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
            let mut candidates = Vec::new();
            for entry in entries {
                let entry = match entry {
                    Ok(entry) => entry,
                    Err(_) => {
                        tracing::warn!("unreadable conversation partition skipped");
                        continue;
                    }
                };
                let kind = match entry.file_type() {
                    Ok(kind) => kind,
                    Err(_) => {
                        tracing::warn!("unreadable conversation partition skipped");
                        continue;
                    }
                };
                if !kind.is_dir() || kind.is_symlink() {
                    continue;
                }
                let partition = match fs::canonicalize(entry.path()) {
                    Ok(path) => path,
                    Err(_) => {
                        tracing::warn!("unreadable conversation partition skipped");
                        continue;
                    }
                };
                if partition.parent() != Some(threads.as_path()) {
                    continue;
                }
                let path = partition.join(format!("{thread_id}.jsonl"));
                let metadata = match fs::symlink_metadata(&path) {
                    Ok(metadata) => metadata,
                    Err(error) if error.kind() == ErrorKind::NotFound => continue,
                    Err(_) => {
                        tracing::warn!("unreadable conversation skipped");
                        continue;
                    }
                };
                if !metadata.is_file() || metadata.file_type().is_symlink() {
                    continue;
                }
                let path = match fs::canonicalize(path) {
                    Ok(path) => path,
                    Err(_) => {
                        tracing::warn!("unreadable conversation skipped");
                        continue;
                    }
                };
                if path.parent() != Some(partition.as_path()) {
                    continue;
                }
                candidates.push(path);
            }
            let path = match candidates.len() {
                0 => return Err(ConversationCatalogError::ThreadNotFound),
                1 => candidates.pop().unwrap(),
                _ => return Err(ConversationCatalogError::AmbiguousThreadId),
            };
            let inspection =
                JsonlThreadStore::inspect(&path).map_err(ConversationCatalogError::ThreadStore)?;
            if inspection.thread_id() != thread_id
                || inspection.subagent_origin().is_some()
                || path.parent().and_then(Path::file_name)
                    != Some(std::ffi::OsStr::new(&workspace_key(
                        inspection.repository().root(),
                    )))
            {
                return Err(ConversationCatalogError::InvalidConversationPath);
            }
            Ok(inspection)
        })
    }

    pub fn for_repository(repository: RepositoryBinding) -> Result<Self, ConversationCatalogError> {
        let root = LocalDataRoot::resolve()
            .map_err(|_| ConversationCatalogError::ApplicationDataUnavailable)?;
        Self::with_data_root(&root, repository)
    }

    pub fn with_data_root(
        root: &LocalDataRoot,
        repository: RepositoryBinding,
    ) -> Result<Self, ConversationCatalogError> {
        Self::at(root.path(), repository)
    }

    /// Open existing managed directories without initializing any storage.
    /// A missing partition is an empty view; linked or non-directory state
    /// is an error, not another data source.
    pub fn open_existing(
        root: &LocalDataRoot,
        repository: RepositoryBinding,
    ) -> Result<Option<Self>, ConversationCatalogError> {
        let prospective = canonicalize_with_missing_tail(root.path())?;
        if prospective.starts_with(repository.root()) {
            return Err(ConversationCatalogError::StateInsideRepository);
        }
        let Some(app) = existing_directory(root.path(), None)? else {
            return Ok(None);
        };
        if app.starts_with(repository.root()) {
            return Err(ConversationCatalogError::StateInsideRepository);
        }
        let Some(threads) = existing_directory(&app.join("threads"), Some(&app))? else {
            return Ok(None);
        };
        let Some(workspace_dir) = existing_directory(
            &threads.join(workspace_key(repository.root())),
            Some(&threads),
        )?
        else {
            return Ok(None);
        };
        Ok(Some(Self {
            repository,
            workspace_dir,
        }))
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
            &LocalDataRoot::new(app_data_dir.clone()).threads_dir(),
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
        catalog_operation("create", || self.create_inner(thread_id))
    }

    fn create_inner(&self, thread_id: &str) -> Result<JsonlThreadStore, ConversationCatalogError> {
        if !valid_thread_id(thread_id) {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        let path = self.workspace_dir.join(format!("{thread_id}.jsonl"));
        JsonlThreadStore::create(path, thread_id, &self.repository)
            .map_err(ConversationCatalogError::ThreadStore)
    }

    /// Existing resume pickers enumerate active conversations; archive
    /// inspection and recovery use explicit filters.
    pub fn list(&self) -> Result<Vec<ConversationCatalogEntry>, ConversationCatalogError> {
        self.list_with_filter(ConversationArchiveFilter::Active)
    }

    pub fn list_with_filter(
        &self,
        filter: ConversationArchiveFilter,
    ) -> Result<Vec<ConversationCatalogEntry>, ConversationCatalogError> {
        let entries = fs::read_dir(&self.workspace_dir)
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        let mut conversations = Vec::new();
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    tracing::warn!("unreadable conversation entry skipped");
                    continue;
                }
            };
            let path = entry.path();
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            if path.extension().and_then(|value| value.to_str()) != Some("jsonl") {
                continue;
            }
            let archived = archive::read(&path);
            if !match filter {
                ConversationArchiveFilter::Active => archived == Ok(false),
                ConversationArchiveFilter::Archived => archived == Ok(true),
                ConversationArchiveFilter::All => true,
            } {
                continue;
            }
            let modified = entry
                .metadata()
                .ok()
                .and_then(|value| value.modified().ok());
            let custom_title = read_title(&path);
            match JsonlThreadStore::inspect(&path) {
                Ok(inspection)
                    if inspection.repository() == &self.repository
                        && inspection.subagent_origin().is_none()
                        && path.file_stem().and_then(|stem| stem.to_str())
                            == Some(inspection.thread_id()) =>
                {
                    conversations.push(ConversationCatalogEntry {
                        custom_title,
                        archived,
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
                    custom_title,
                    archived,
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

    /// Read archive state of an existing managed root, independently of titles.
    pub fn archived(&self, path: impl AsRef<Path>) -> Result<bool, ConversationCatalogError> {
        let path = path.as_ref();
        self.validate_archive_root(path)?;
        archive::read(path)
    }

    /// Observer check for an already verified managed path. A caller intending
    /// to open a writer must repeat under the same thread lock before repair.
    pub fn ensure_resumable(path: impl AsRef<Path>) -> Result<(), ConversationCatalogError> {
        if archive::read(path.as_ref())? {
            return Err(ConversationCatalogError::ThreadArchived);
        }
        Ok(())
    }

    pub fn archive(&self, path: impl AsRef<Path>) -> Result<(), ConversationCatalogError> {
        catalog_operation("archive", || self.set_archive(path.as_ref(), true))
    }

    pub fn restore(&self, path: impl AsRef<Path>) -> Result<(), ConversationCatalogError> {
        catalog_operation("restore", || self.set_archive(path.as_ref(), false))
    }

    fn set_archive(&self, path: &Path, archived: bool) -> Result<(), ConversationCatalogError> {
        self.validate_archive_root(path)?;
        let _lock = acquire_thread_lock(path).map_err(catalog_lock_error)?;
        // Both validation and marker write are protected against CLI/Desktop
        // writers or another lifecycle operation winning the lock.
        let id = self.validate_archive_root(path)?;
        archive::set(path, &id, archived)
    }

    fn validate_archive_root(&self, path: &Path) -> Result<String, ConversationCatalogError> {
        self.validate_path(path).map_err(|e| match e {
            ConversationCatalogError::Io(ErrorKind::NotFound) => {
                ConversationCatalogError::ThreadNotFound
            }
            other => other,
        })?;
        let h = JsonlThreadStore::inspect_header(path)
            .map_err(ConversationCatalogError::ThreadStore)?;
        if h.repository != self.repository
            || h.subagent_origin.is_some()
            || !is_managed_root_path(path, &h.repository, &h.thread_id)
        {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        Ok(h.thread_id)
    }

    /// Read only the display title, without loading conversation history.
    pub fn title(&self, path: &Path) -> Result<Option<String>, ConversationCatalogError> {
        self.validate_path(path)?;
        Ok(read_title(path))
    }

    /// Display metadata never changes conversation facts or their activity timestamp.
    pub fn rename(
        &self,
        path: impl AsRef<Path>,
        title: &str,
    ) -> Result<(), ConversationCatalogError> {
        catalog_operation("rename", || self.rename_inner(path, title))
    }

    fn rename_inner(
        &self,
        path: impl AsRef<Path>,
        title: &str,
    ) -> Result<(), ConversationCatalogError> {
        let path = path.as_ref();
        self.validate_path(path)?;
        let title_path = path.with_extension("title.json");
        let _lock =
            acquire_thread_lock(&title_path).map_err(ConversationCatalogError::ThreadStore)?;
        self.validate_path(path)?; // A concurrent deletion may have won before the lock.
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        // A manual reset is also a decision: retain a tombstone to reject late
        // automatic results and prevent generation after restarting.
        self.write_title(
            &title_path,
            &TitleMetadata {
                title: (!title.is_empty()).then_some(title),
                generation_request: None,
            },
        )
    }

    /// Auxiliary generation is only completed by a saved title. An old pending
    /// attempt is retryable; a manual title/reset remains a permanent decision.
    pub fn begin_generated_title(
        &self,
        path: &Path,
        _request: &str,
    ) -> Result<bool, ConversationCatalogError> {
        self.validate_path(path)?;
        let title_path = path.with_extension("title.json");
        let _lock =
            acquire_thread_lock(&title_path).map_err(ConversationCatalogError::ThreadStore)?;
        self.validate_path(path)?;
        Ok(read_title_metadata(path).is_none_or(|metadata| {
            metadata.title.is_none() && metadata.generation_request.is_some()
        }))
    }

    /// Save to the originating conversation only; manual edits and deletion win.
    pub fn finish_generated_title(
        &self,
        path: &Path,
        request: &str,
        title: &str,
    ) -> Result<bool, ConversationCatalogError> {
        self.validate_path(path)?;
        let title_path = path.with_extension("title.json");
        let _lock =
            acquire_thread_lock(&title_path).map_err(ConversationCatalogError::ThreadStore)?;
        self.validate_path(path)?;
        if read_title_metadata(path).is_some_and(|metadata| {
            metadata.title.is_some() || metadata.generation_request.is_none()
        }) {
            return Ok(false);
        }
        let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
        if title.is_empty() {
            return Ok(false);
        }
        self.write_title(
            &title_path,
            &TitleMetadata {
                title: Some(title.chars().take(48).collect()),
                generation_request: Some(request.into()),
            },
        )?;
        Ok(true)
    }

    fn write_title(
        &self,
        title_path: &Path,
        metadata: &TitleMetadata,
    ) -> Result<(), ConversationCatalogError> {
        let bytes = serde_json::to_vec(metadata).expect("title metadata is serializable");
        write_metadata(title_path, &bytes)
    }

    fn validate_path(&self, path: &Path) -> Result<(), ConversationCatalogError> {
        if path.parent() != Some(self.workspace_dir.as_path())
            || path.extension().and_then(|value| value.to_str()) != Some("jsonl")
            || fs::symlink_metadata(path)
                .map_err(|error| ConversationCatalogError::Io(error.kind()))?
                .file_type()
                .is_symlink()
        {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        let canonical =
            fs::canonicalize(path).map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        if canonical.parent() != Some(self.workspace_dir.as_path()) || !canonical.is_file() {
            return Err(ConversationCatalogError::InvalidConversationPath);
        }
        Ok(())
    }

    /// Returns a cleanup warning only after the conversation itself was deleted.
    pub fn delete(
        &self,
        path: impl AsRef<Path>,
        current: Option<&Path>,
    ) -> Result<Option<ErrorKind>, ConversationCatalogError> {
        catalog_operation("delete", || {
            let result = self.delete_inner(path, current, false);
            if matches!(&result, Ok(Some(_))) {
                tracing::warn!(
                    event = "conversation_cleanup_failed",
                    reason = "metadata_cleanup"
                );
            }
            result
        })
    }

    /// Desktop's irreversible action is limited to archived roots. The marker
    /// is checked under the same writer lease as deletion, so restore wins.
    pub fn delete_archived(
        &self,
        path: impl AsRef<Path>,
    ) -> Result<Option<ErrorKind>, ConversationCatalogError> {
        catalog_operation("delete_archived", || self.delete_inner(path, None, true))
    }

    fn delete_inner(
        &self,
        path: impl AsRef<Path>,
        current: Option<&Path>,
        archived_only: bool,
    ) -> Result<Option<ErrorKind>, ConversationCatalogError> {
        let path = path.as_ref();
        self.validate_path(path)?;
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
        let lock = acquire_thread_lock(&canonical_path).map_err(catalog_lock_error)?;
        self.validate_path(&canonical_path)?;
        if archived_only && !archive::read(&canonical_path)? {
            return Err(ConversationCatalogError::ThreadNotArchived);
        }
        let title_path = canonical_path.with_extension("title.json");
        let _metadata_lock =
            acquire_thread_lock(&title_path).map_err(ConversationCatalogError::ThreadStore)?;
        fs::remove_file(&canonical_path)
            .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
        // Deletion already succeeded: a metadata cleanup error must not revive the session.
        let warning = remove_metadata(&title_path).err().map(|error| error.kind());
        let edit_warning = remove_metadata(&canonical_path.with_extension("edit-history"))
            .err()
            .map(|error| error.kind());
        let permission_warning =
            remove_metadata(&canonical_path.with_extension("permissions.json"))
                .err()
                .map(|error| error.kind());
        let model_warning =
            remove_metadata(&crate::thread_store::working_model::path(&canonical_path))
                .err()
                .map(|error| error.kind());
        let archive_warning = remove_metadata(&archive::path(&canonical_path))
            .err()
            .map(|error| error.kind());
        let image_warning = crate::thread_store::images::delete_owned(&canonical_path)
            .err()
            .map(|error| error.kind());
        drop(lock);
        Ok(warning
            .or(edit_warning)
            .or(permission_warning)
            .or(model_warning)
            .or(archive_warning)
            .or(image_warning))
    }
}

fn catalog_lock_error(error: ThreadStoreError) -> ConversationCatalogError {
    match error {
        ThreadStoreError::ThreadAlreadyActive => ConversationCatalogError::ThreadAlreadyActive,
        other => ConversationCatalogError::ThreadStore(other),
    }
}

/// Check the native managed layout; arbitrary standalone JSONL files and child
/// logs do not acquire a new dependency on neighbouring archive metadata.
pub(crate) fn is_managed_root_path(
    path: &Path,
    repository: &RepositoryBinding,
    thread_id: &str,
) -> bool {
    valid_thread_id(thread_id)
        && path.extension().and_then(|ext| ext.to_str()) == Some("jsonl")
        && path.file_stem().and_then(|id| id.to_str()) == Some(thread_id)
        && path
            .parent()
            .and_then(Path::file_name)
            .and_then(|p| p.to_str())
            == Some(workspace_key(repository.root()).as_str())
        && path
            .parent()
            .and_then(Path::parent)
            .and_then(Path::file_name)
            .and_then(|p| p.to_str())
            == Some("threads")
}

fn write_metadata(path: &Path, bytes: &[u8]) -> Result<(), ConversationCatalogError> {
    let temporary = path.with_extension(format!(
        "tmp-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)
        .map_err(|error| ConversationCatalogError::Io(error.kind()))?;
    let result = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = result.and_then(|_| crate::state_files::replace(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result.map_err(|error| ConversationCatalogError::Io(error.kind()))
}

pub(crate) fn write_fork_title(path: &Path, title: &str) -> Result<(), ConversationCatalogError> {
    let bytes = serde_json::to_vec(&TitleMetadata {
        title: Some(title.to_owned()),
        generation_request: None,
    })
    .expect("title metadata is serializable");
    write_metadata(&path.with_extension("title.json"), &bytes)
}

fn read_title(path: &Path) -> Option<String> {
    let title = read_title_metadata(path)?.title?;
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    (!title.is_empty()).then_some(title)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct TitleMetadata {
    title: Option<String>,
    generation_request: Option<String>,
}

fn read_title_metadata(path: &Path) -> Option<TitleMetadata> {
    let path = path.with_extension("title.json");
    if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
        return None;
    }
    const MAX_TITLE_BYTES: u64 = 16 * 1024;
    let mut bytes = Vec::new();
    fs::File::open(path)
        .ok()?
        .take(MAX_TITLE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_TITLE_BYTES {
        // Oversized user metadata is not permission to overwrite a manual title.
        return Some(TitleMetadata {
            title: None,
            generation_request: None,
        });
    }
    // Previously saved manual titles were plain JSON strings.
    if let Ok(title) = serde_json::from_slice::<String>(&bytes) {
        return Some(TitleMetadata {
            title: Some(title),
            generation_request: None,
        });
    }
    serde_json::from_slice(&bytes).ok()
}

fn remove_metadata(path: &Path) -> std::io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

fn existing_directory(
    path: &Path,
    parent: Option<&Path>,
) -> Result<Option<PathBuf>, ConversationCatalogError> {
    let metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(ConversationCatalogError::Io(error.kind())),
    };
    if !metadata.is_dir() || metadata.file_type().is_symlink() {
        return Err(ConversationCatalogError::InvalidConversationPath);
    }
    let canonical =
        fs::canonicalize(path).map_err(|error| ConversationCatalogError::Io(error.kind()))?;
    if parent.is_some_and(|parent| canonical.parent() != Some(parent)) {
        return Err(ConversationCatalogError::InvalidConversationPath);
    }
    Ok(Some(canonical))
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

fn workspace_key(path: &Path) -> String {
    let mut hash = 0xcbf29ce484222325_u64;
    for byte in path.to_string_lossy().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    format!("{hash:016x}")
}

pub(crate) fn valid_thread_id(thread_id: &str) -> bool {
    !thread_id.is_empty()
        && thread_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn catalog_operation<T>(
    stage: &'static str,
    action: impl FnOnce() -> Result<T, ConversationCatalogError>,
) -> Result<T, ConversationCatalogError> {
    let operation_id = crate::logging::new_operation_id();
    let span = tracing::info_span!(
        "conversation_operation",
        operation_id = operation_id.as_str(),
        stage
    );
    let _entered = span.enter();
    let started = std::time::Instant::now();
    tracing::info!(event = "conversation_operation_started");
    let result = action();
    let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    match &result {
        Ok(_) => tracing::info!(
            event = "conversation_operation_finished",
            result = "success",
            elapsed_ms
        ),
        Err(error) => {
            let reason = match error {
                ConversationCatalogError::ApplicationDataUnavailable => {
                    "application_data_unavailable"
                }
                ConversationCatalogError::StateInsideRepository => "state_inside_repository",
                ConversationCatalogError::InvalidConversationPath => "invalid_path",
                ConversationCatalogError::InvalidConversationId => "invalid_id",
                ConversationCatalogError::ThreadNotFound => "thread_not_found",
                ConversationCatalogError::AmbiguousThreadId => "ambiguous_thread_id",
                ConversationCatalogError::CurrentThread => "current_thread",
                ConversationCatalogError::ThreadAlreadyActive => "thread_active",
                ConversationCatalogError::ThreadArchived => "thread_archived",
                ConversationCatalogError::ThreadNotArchived => "thread_not_archived",
                ConversationCatalogError::InvalidArchiveState => "invalid_archive_state",
                ConversationCatalogError::Io(_) => "io",
                ConversationCatalogError::ThreadStore(_) => "thread_store",
            };
            if matches!(
                error,
                ConversationCatalogError::Io(_)
                    | ConversationCatalogError::ThreadStore(_)
                    | ConversationCatalogError::ApplicationDataUnavailable
            ) {
                tracing::error!(
                    event = "conversation_operation_finished",
                    result = "failure",
                    elapsed_ms,
                    reason
                );
            } else {
                tracing::warn!(
                    event = "conversation_operation_finished",
                    result = "rejected",
                    elapsed_ms,
                    reason
                );
            }
        }
    }
    result
}
