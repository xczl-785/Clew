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
        let candidate = self.root.join(&relative_path);
        let canonical_path = fs::canonicalize(candidate).map_err(map_target_error)?;

        if !canonical_path.starts_with(&self.root) {
            return Err(RepositoryError::PathEscapesRepository);
        }

        Ok(RepositoryPath {
            relative_path,
            canonical_path,
        })
    }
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
