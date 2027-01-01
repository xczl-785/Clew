//! Bounded, atomically replaced working settings for one root Thread.
//! Only JsonlThreadStore's exclusive writer may publish a selection.
use super::{SavedModelIdentity, ThreadStoreError, ensure_state_outside_repository};
use crate::RepositoryBinding;
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const SCHEMA_VERSION: u32 = 1;
const MAX_BYTES: u64 = 16 * 1024;

#[derive(Deserialize, Serialize)]
struct WorkingModelData {
    schema_version: u32,
    thread_id: String,
    repository_root: PathBuf,
    selection: SavedModelIdentity,
}

pub(crate) fn path(thread_path: &Path) -> PathBuf {
    thread_path.with_extension("working-model.json")
}

/// A newly created Thread or fork cannot inherit an orphan's settings.
pub(super) fn ensure_absent(thread_path: &Path) -> Result<(), ThreadStoreError> {
    match fs::symlink_metadata(path(thread_path)) {
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Ok(_) => Err(ThreadStoreError::AlreadyExists),
        Err(error) => Err(io_error(error)),
    }
}

#[derive(Default)]
pub(super) struct Observed {
    pub selection: Option<SavedModelIdentity>,
    pub invalid: bool,
}

pub(super) fn observe(
    thread_path: &Path,
    repository: &RepositoryBinding,
    thread_id: &str,
    child: bool,
) -> Observed {
    match read(thread_path, repository, thread_id, child) {
        Ok(selection) => Observed {
            selection,
            invalid: false,
        },
        Err(_) => Observed {
            selection: None,
            invalid: true,
        },
    }
}

fn read(
    thread_path: &Path,
    repository: &RepositoryBinding,
    thread_id: &str,
    child: bool,
) -> Result<Option<SavedModelIdentity>, ThreadStoreError> {
    if child {
        return Ok(None);
    }
    let thread_path = fs::canonicalize(thread_path).map_err(io_error)?;
    let path = path(&thread_path);
    ensure_state_outside_repository(&path, repository, false)?;
    let meta = match fs::metadata(&path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(io_error(error)),
    };
    if !meta.is_file() || meta.len() > MAX_BYTES {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let mut content = Vec::new();
    super::file_io::retry_io(|| File::open(&path))
        .map_err(io_error)?
        .take(MAX_BYTES + 1)
        .read_to_end(&mut content)
        .map_err(io_error)?;
    if content.len() as u64 > MAX_BYTES {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let data = serde_json::from_slice::<WorkingModelData>(&content)
        .map_err(|_| ThreadStoreError::InvalidRecord)?;
    if !super::valid_working_model_selection(&data.selection) {
        return Err(ThreadStoreError::InvalidRecord);
    }
    if data.thread_id != thread_id {
        return Err(ThreadStoreError::ThreadMismatch);
    }
    if dunce::simplified(&data.repository_root) != dunce::simplified(repository.root()) {
        return Err(ThreadStoreError::RepositoryMismatch);
    }
    Ok(Some(data.selection))
}

pub(super) fn write(
    thread_path: &Path,
    repository: &RepositoryBinding,
    thread_id: &str,
    selection: &SavedModelIdentity,
) -> Result<(), ThreadStoreError> {
    // The caller holds the writer lease; do not let an unmanaged filename
    // symlink reach a different Thread's settings path under a different lease.
    if !fs::metadata(thread_path)
        .map_err(io_error)?
        .file_type()
        .is_file()
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let thread_path = fs::canonicalize(thread_path).map_err(io_error)?;
    let path = path(&thread_path);
    ensure_state_outside_repository(&path, repository, false)?;
    match fs::metadata(&path) {
        Ok(metadata) if metadata.file_type().is_file() => {}
        Ok(_) => return Err(ThreadStoreError::InvalidRecord),
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(io_error(error)),
    }
    let bytes = serde_json::to_vec(&WorkingModelData {
        schema_version: SCHEMA_VERSION,
        thread_id: thread_id.to_owned(),
        repository_root: repository.root().to_owned(),
        selection: selection.clone(),
    })
    .map_err(|_| ThreadStoreError::InvalidRecord)?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let target = if path.exists() {
        fs::canonicalize(&path).map_err(io_error)?
    } else {
        path
    };
    ensure_state_outside_repository(&target, repository, false)?;
    write_atomic(&target, &bytes, |a, b| {
        super::file_io::retry_io(|| crate::state_files::replace(a, b))
    })
    .map_err(io_error)
}

fn write_atomic(
    path: &Path,
    bytes: &[u8],
    replace: impl FnOnce(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    let temporary = path.with_extension(format!(
        "working-model-tmp-{}-{}",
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
    })?;
    let written = file.write_all(bytes).and_then(|_| file.sync_all());
    drop(file);
    let result = written.and_then(|_| replace(&temporary, path));
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result?;
    #[cfg(unix)]
    File::open(
        path.parent()
            .ok_or_else(|| io::Error::from(ErrorKind::InvalidInput))?,
    )?
    .sync_all()?;
    Ok(())
}

fn io_error(error: io::Error) -> ThreadStoreError {
    if error.kind() == ErrorKind::NotFound {
        ThreadStoreError::NotFound
    } else {
        ThreadStoreError::Io(error.kind())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn working_model_failed_atomic_replace_leaves_previously_accepted_bytes() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("thread.working-model.json");
        fs::write(&path, b"previous").unwrap();
        let fail = |source: &Path, _target: &Path| {
            assert_eq!(fs::read(source).unwrap(), b"new");
            Err(io::Error::other("injected atomic replace failure"))
        };
        assert!(write_atomic(&path, b"new", fail).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"previous");
        assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
    }
}
