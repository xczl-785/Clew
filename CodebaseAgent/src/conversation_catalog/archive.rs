//! Archive is a separate, versioned presentation/lifecycle marker; title
//! writers and log reconstruction never rewrite or infer this state.
use super::{ConversationCatalogError as Error, write_metadata};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

const VERSION: u32 = 1;
const MAX_BYTES: u64 = 4096;
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marker {
    version: u32,
    thread_id: String,
    archived: bool,
}

pub(super) fn path(record: &Path) -> PathBuf {
    record.with_extension("archive.json")
}

pub(super) fn read(record: &Path) -> Result<bool, Error> {
    let path = path(record);
    let m = match fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(Error::Io(err.kind())),
    };
    // Do not follow links/special files or mistake an unknown version for
    // unarchived. A missing marker is the sole legacy default.
    if !m.is_file() || m.len() > MAX_BYTES {
        return Err(Error::InvalidArchiveState);
    }
    let file = File::open(&path).map_err(|e| Error::Io(e.kind()))?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| Error::Io(e.kind()))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Error::InvalidArchiveState);
    }
    let marker: Marker = serde_json::from_slice(&bytes).map_err(|_| Error::InvalidArchiveState)?;
    if marker.version != VERSION
        || record.file_stem().and_then(|id| id.to_str()) != Some(marker.thread_id.as_str())
    {
        return Err(Error::InvalidArchiveState);
    }
    Ok(marker.archived)
}

pub(super) fn set(record: &Path, thread_id: &str, archived: bool) -> Result<(), Error> {
    if read(record)? == archived {
        return Ok(());
    }
    let marker = Marker {
        version: VERSION,
        thread_id: thread_id.to_owned(),
        archived,
    };
    let bytes = serde_json::to_vec(&marker).expect("archive marker is serializable");
    if bytes.len() as u64 > MAX_BYTES {
        return Err(Error::InvalidArchiveState);
    }
    write_metadata(&path(record), &bytes)
}
