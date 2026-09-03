use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};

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

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn resolve(
        &self,
        relative_path: impl AsRef<Path>,
    ) -> Result<RepositoryPath, RepositoryError> {
        let relative_path = normalize_relative_path(relative_path.as_ref())?;
        if is_sensitive(&relative_path) {
            return Err(RepositoryError::AccessDenied);
        }
        let candidate = self.root.join(&relative_path);
        let canonical_path = fs::canonicalize(candidate).map_err(map_target_error)?;

        if !canonical_path.starts_with(&self.root) {
            return Err(RepositoryError::PathEscapesRepository);
        }
        let canonical_relative_path = canonical_path
            .strip_prefix(&self.root)
            .expect("a path inside the repository must have the repository root as its prefix");
        if is_sensitive(canonical_relative_path) {
            return Err(RepositoryError::AccessDenied);
        }

        Ok(RepositoryPath {
            relative_path,
            canonical_path,
        })
    }

    pub fn is_excluded(&self, relative_path: impl AsRef<Path>) -> bool {
        is_sensitive(relative_path.as_ref())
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
    ) -> Result<Vec<RepositoryEntry>, RepositoryError> {
        let path = self.resolve(relative_path)?;
        let metadata = fs::metadata(path.canonical_path()).map_err(map_target_error)?;
        if !metadata.is_dir() {
            return Err(RepositoryError::RootNotDirectory);
        }

        let mut entries = Vec::new();
        let directory = fs::read_dir(path.canonical_path()).map_err(map_target_error)?;
        for entry in directory {
            let entry = entry.map_err(map_target_error)?;
            let file_type = entry.file_type().map_err(map_target_error)?;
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
        Ok(entries)
    }
}

fn is_sensitive(path: &Path) -> bool {
    path.components().any(|component| {
        let Component::Normal(value) = component else {
            return false;
        };
        let name = value.to_string_lossy().to_ascii_lowercase();
        matches!(name.as_str(), ".git" | ".svn" | ".hg")
            || name == ".env"
            || name.starts_with(".env.")
            || name.ends_with(".pem")
            || name.ends_with(".key")
    })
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
