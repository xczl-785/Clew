use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

mod edit;
pub use edit::RepositoryEditAccess;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryError {
    RootNotFound,
    RootNotDirectory,
    AbsolutePathNotAllowed,
    ParentTraversalNotAllowed,
    NotFound,
    PathEscapesRepository,
    AccessDenied,
    NotAFile,
    FileTooLarge,
    BinaryFile,
    Io(ErrorKind),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryPath {
    relative_path: PathBuf,
    canonical_path: PathBuf,
}

impl RepositoryPath {
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }

    pub fn canonical_path(&self) -> &Path {
        &self.canonical_path
    }
}

/// Stable repository identity and path boundary, independent of session authorization.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryBinding {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryFile {
    relative_path: PathBuf,
    text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepositoryEntryKind {
    File,
    Directory,
    Symlink,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryEntry {
    relative_path: PathBuf,
    kind: RepositoryEntryKind,
}

impl RepositoryEntry {
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }

    pub fn kind(&self) -> RepositoryEntryKind {
        self.kind
    }
}

impl RepositoryFile {
    pub fn relative_path(&self) -> &Path {
        &self.relative_path
    }

    pub fn text(&self) -> &str {
        &self.text
    }
}

impl RepositoryBinding {
    pub fn new(root: impl AsRef<Path>) -> Result<Self, RepositoryError> {
        let root = root.as_ref();
        let metadata = fs::metadata(root).map_err(map_root_error)?;
        if !metadata.is_dir() {
            return Err(RepositoryError::RootNotDirectory);
        }

        let root = fs::canonicalize(root).map_err(map_root_error)?;
        Ok(Self { root })
    }

    /// History remains readable after an owned no-change checkout is reclaimed.
    /// This never creates files or grants execution access to a missing directory.
    pub fn for_history(root: impl AsRef<Path>) -> Result<Self, RepositoryError> {
        let root = root.as_ref();
        match Self::new(root) {
            Ok(binding) => Ok(binding),
            Err(error) => {
                if !root.exists()
                    && crate::worktrees::ManagedWorktree::for_path(root)
                        .ok()
                        .flatten()
                        .is_some_and(|record| matches!(record.state.as_str(), "cleaned" | "merged"))
                {
                    Ok(Self {
                        root: root.to_owned(),
                    })
                } else {
                    Err(error)
                }
            }
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Resolve a repository-relative path; use RepositoryAccess for authorized I/O.
    pub fn resolve(
        &self,
        relative_path: impl AsRef<Path>,
    ) -> Result<RepositoryPath, RepositoryError> {
        resolve_under(self.root(), relative_path.as_ref())
    }
}

fn resolve_under(root: &Path, path: &Path) -> Result<RepositoryPath, RepositoryError> {
    let relative_path = normalize_relative_path(path)?;
    let canonical_path = fs::canonicalize(root.join(&relative_path)).map_err(map_target_error)?;
    if !canonical_path.starts_with(root) {
        return Err(RepositoryError::PathEscapesRepository);
    }
    Ok(RepositoryPath {
        relative_path,
        canonical_path,
    })
}

#[derive(Debug, Clone)]
struct ToolDirectory {
    root: PathBuf,
    lexical_alias: Option<PathBuf>,
}

/// A session-scoped read view. Binding owns identity; permissions own authorization.
#[derive(Debug, Clone)]
pub struct RepositoryAccess {
    binding: RepositoryBinding,
    permissions: crate::permissions::EffectivePermissions,
    tool_directory: Option<ToolDirectory>,
}

pub struct RepositoryListing {
    pub entries: Vec<RepositoryEntry>,
    pub skipped_entries: usize,
}

impl RepositoryAccess {
    pub(crate) fn read_only(binding: RepositoryBinding) -> Self {
        let permissions = crate::permissions::EffectivePermissions::repository_read_only(
            binding.root().to_path_buf(),
        );
        Self {
            binding,
            permissions,
            tool_directory: None,
        }
    }

    pub fn new(
        binding: RepositoryBinding,
        permissions: crate::permissions::EffectivePermissions,
    ) -> Result<Self, RepositoryError> {
        if binding.root() != permissions.workspace() {
            return Err(RepositoryError::PathEscapesRepository);
        }
        Ok(Self {
            binding,
            permissions,
            tool_directory: None,
        })
    }

    pub fn root(&self) -> &Path {
        self.tool_directory
            .as_ref()
            .map_or_else(|| self.binding.root(), |cwd| cwd.root.as_path())
    }
    pub fn permissions(&self) -> &crate::permissions::EffectivePermissions {
        &self.permissions
    }
    pub fn binding(&self) -> &RepositoryBinding {
        &self.binding
    }

    /// A call can select a root without changing the Session's binding or
    /// effective permissions. Preserve its lexical spelling for deny checks.
    pub(crate) fn for_tool_cwd(&self, cwd: Option<&Path>) -> Result<Self, RepositoryError> {
        let Some(cwd) = cwd else {
            return Ok(self.clone());
        };
        let root = resolve_tool_directory(&self.permissions, cwd)?;
        Ok(Self {
            tool_directory: Some(ToolDirectory {
                lexical_alias: (cwd != root).then(|| cwd.to_owned()),
                root,
            }),
            ..self.clone()
        })
    }

    pub(crate) fn tool_candidate(&self, relative: &Path) -> Result<PathBuf, RepositoryError> {
        checked_tool_path(
            &self.permissions,
            self.root(),
            self.tool_directory
                .as_ref()
                .and_then(|cwd| cwd.lexical_alias.as_deref()),
            relative,
        )
    }

    fn resolve(&self, relative: impl AsRef<Path>) -> Result<RepositoryPath, RepositoryError> {
        let relative = normalize_relative_path(relative.as_ref())?;
        self.tool_candidate(&relative)?;
        let path = resolve_under(self.root(), &relative)?;
        if !self.permissions.can_read(path.canonical_path()) {
            return Err(RepositoryError::AccessDenied);
        }
        Ok(path)
    }

    pub fn read_text(
        &self,
        relative_path: impl AsRef<Path>,
        maximum_bytes: u64,
    ) -> Result<RepositoryFile, RepositoryError> {
        let path = self.resolve(relative_path)?;
        let metadata = fs::metadata(path.canonical_path()).map_err(map_target_error)?;
        if !metadata.is_file() {
            return Err(RepositoryError::NotAFile);
        }
        if metadata.len() > maximum_bytes {
            return Err(RepositoryError::FileTooLarge);
        }

        let bytes = fs::read(path.canonical_path()).map_err(map_target_error)?;
        if bytes.len() as u64 > maximum_bytes {
            return Err(RepositoryError::FileTooLarge);
        }
        if bytes.contains(&0) {
            return Err(RepositoryError::BinaryFile);
        }
        let text = String::from_utf8(bytes).map_err(|_| RepositoryError::BinaryFile)?;
        Ok(RepositoryFile {
            relative_path: path.relative_path,
            text,
        })
    }

    pub fn list_directory(
        &self,
        relative_path: impl AsRef<Path>,
    ) -> Result<RepositoryListing, RepositoryError> {
        self.list_directory_with_budget(relative_path.as_ref(), usize::MAX, usize::MAX, None)
            .map(|(listing, _, _)| listing)
    }

    /// Composer discovery uses a bounded, cancellable listing without changing
    /// the complete-list contract used by repository tools. The visited count
    /// includes denied entries so filtering cannot evade the scan budget.
    pub(crate) fn list_directory_bounded(
        &self,
        relative_path: &Path,
        maximum_entries: usize,
        maximum_path_bytes: usize,
        cancellation: &crate::TurnCancellation,
    ) -> Result<(RepositoryListing, bool, usize), RepositoryError> {
        self.list_directory_with_budget(
            relative_path,
            maximum_entries,
            maximum_path_bytes,
            Some(cancellation),
        )
    }

    fn list_directory_with_budget(
        &self,
        relative_path: &Path,
        maximum_entries: usize,
        maximum_path_bytes: usize,
        cancellation: Option<&crate::TurnCancellation>,
    ) -> Result<(RepositoryListing, bool, usize), RepositoryError> {
        let path = self.resolve(relative_path)?;
        let metadata = fs::metadata(path.canonical_path()).map_err(map_target_error)?;
        if !metadata.is_dir() {
            return Err(RepositoryError::RootNotDirectory);
        }

        let mut entries = Vec::new();
        let mut skipped_entries = 0;
        let mut visited_entries = 0;
        let mut path_bytes = 0usize;
        let mut truncated = false;
        let directory = fs::read_dir(path.canonical_path()).map_err(map_target_error)?;
        for entry in directory {
            if cancellation.is_some_and(crate::TurnCancellation::is_cancelled)
                || visited_entries == maximum_entries
            {
                truncated = true;
                break;
            }
            visited_entries += 1;
            let entry = match entry {
                Ok(entry) => entry,
                Err(_) => {
                    skipped_entries += 1;
                    continue;
                }
            };
            let relative = path.relative_path.join(entry.file_name());
            let bytes = relative.as_os_str().len();
            if bytes > maximum_path_bytes.saturating_sub(path_bytes) {
                truncated = true;
                break;
            }
            path_bytes += bytes;
            // Check the logical name before resolving the target, then check aliases.
            // No denied names leave this view, including through directory listings.
            if self.tool_candidate(&relative).is_err() {
                skipped_entries += 1;
                continue;
            }
            match fs::canonicalize(entry.path()) {
                Ok(target) if !self.permissions.can_read(&target) => {
                    skipped_entries += 1;
                    continue;
                }
                Ok(_) => {}
                // A dangling link may still be listed; recursive tools skip links.
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(_) => {
                    skipped_entries += 1;
                    continue;
                }
            }
            let file_type = match entry.file_type() {
                Ok(kind) => kind,
                Err(_) => {
                    skipped_entries += 1;
                    continue;
                }
            };
            let kind = if file_type.is_symlink() {
                RepositoryEntryKind::Symlink
            } else if file_type.is_dir() {
                RepositoryEntryKind::Directory
            } else if file_type.is_file() {
                RepositoryEntryKind::File
            } else {
                RepositoryEntryKind::Other
            };
            entries.push(RepositoryEntry {
                relative_path: path.relative_path.join(entry.file_name()),
                kind,
            });
        }
        entries.sort_by(|left, right| left.relative_path.cmp(&right.relative_path));
        Ok((
            RepositoryListing {
                entries,
                skipped_entries,
            },
            truncated,
            visited_entries,
        ))
    }
}

pub(crate) fn resolve_tool_directory(
    permissions: &crate::permissions::EffectivePermissions,
    cwd: &Path,
) -> Result<PathBuf, RepositoryError> {
    if !permissions.can_read(cwd) {
        return Err(RepositoryError::AccessDenied);
    }
    let root = fs::canonicalize(cwd).map_err(map_target_error)?;
    if !permissions.can_read_with_repository_tool(&root) {
        return Err(RepositoryError::AccessDenied);
    }
    if !fs::metadata(&root).map_err(map_target_error)?.is_dir() {
        return Err(RepositoryError::RootNotDirectory);
    }
    Ok(root)
}

pub(crate) fn checked_tool_path(
    permissions: &crate::permissions::EffectivePermissions,
    root: &Path,
    logical_root: Option<&Path>,
    relative: &Path,
) -> Result<PathBuf, RepositoryError> {
    let relative = normalize_relative_path(relative)?;
    let path = root.join(&relative);
    if !permissions.can_read(&path)
        || logical_root.is_some_and(|root| !permissions.can_read(&root.join(relative)))
    {
        return Err(RepositoryError::AccessDenied);
    }
    Ok(path)
}

fn normalize_relative_path(path: &Path) -> Result<PathBuf, RepositoryError> {
    if path.is_absolute() {
        return Err(RepositoryError::AbsolutePathNotAllowed);
    }

    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(component) => normalized.push(component),
            Component::CurDir => {}
            Component::ParentDir => return Err(RepositoryError::ParentTraversalNotAllowed),
            Component::RootDir | Component::Prefix(_) => {
                return Err(RepositoryError::AbsolutePathNotAllowed);
            }
        }
    }
    Ok(normalized)
}

fn map_root_error(error: std::io::Error) -> RepositoryError {
    match error.kind() {
        ErrorKind::NotFound => RepositoryError::RootNotFound,
        kind => RepositoryError::Io(kind),
    }
}

fn map_target_error(error: std::io::Error) -> RepositoryError {
    match error.kind() {
        ErrorKind::NotFound => RepositoryError::NotFound,
        kind => RepositoryError::Io(kind),
    }
}
