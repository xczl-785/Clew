//! Read-side discovery for the packaged desktop. Never creates partitions,
//! resumes a thread, or requests a credential. Execution remains with the CLI.
use super::{ConversationCatalogError as Error, archive, valid_thread_id, workspace_key};
use crate::{JsonlThreadStore, RepositoryBinding, local_data_root::LocalDataRoot};
use serde::Serialize;
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

const TITLE_BYTES: usize = 16 * 1024;
const PREVIEW_BYTES: u64 = 24 * 1024;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub id: String,
    pub title: String,
    pub updated_at: u64,
}

fn ioe(e: io::Error) -> Error {
    Error::Io(e.kind())
}

/// Enforce physical, direct parentage; a directory or a link swapped in
/// between enumeration and selection must not be silently accepted.
fn direct(path: &Path, parent: &Path, directory: bool) -> Result<Option<PathBuf>, Error> {
    let m = match fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(ioe(e)),
    };
    if m.file_type().is_symlink() || (directory && !m.is_dir()) || (!directory && !m.is_file()) {
        return Err(Error::InvalidConversationPath);
    }
    let canonical = path.canonicalize().map_err(ioe)?;
    if canonical.parent() != Some(parent) {
        return Err(Error::InvalidConversationPath);
    }
    Ok(Some(canonical))
}

fn threads_root(root: &LocalDataRoot) -> Result<Option<PathBuf>, Error> {
    let parent = match root.path().canonicalize() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(ioe)?,
    };
    direct(&parent.join("threads"), &parent, true)
}

fn partition(root: &LocalDataRoot, repo: &RepositoryBinding) -> Result<Option<PathBuf>, Error> {
    let Some(threads) = threads_root(root)? else {
        return Ok(None);
    };
    if threads.starts_with(repo.root()) {
        return Err(Error::StateInsideRepository);
    }
    direct(&threads.join(workspace_key(repo.root())), &threads, true)
}

fn root_header(path: &Path, partition: &Path) -> Option<(String, PathBuf)> {
    let id = path.file_stem()?.to_str()?;
    if path.extension()?.to_str()? != "jsonl" || !valid_thread_id(id) {
        return None;
    }
    let path = direct(path, partition, false).ok()??;
    // A corrupt first record must not turn a sidebar refresh into an
    // unbounded allocation. Count bytes without materializing its contents.
    let mut header = BufReader::new(File::open(&path).ok()?.take(64 * 1024));
    let mut line = Vec::new();
    header.read_until(b'\n', &mut line).ok()?;
    if !line.ends_with(b"\n") {
        return None;
    }
    let h = JsonlThreadStore::inspect_header(&path).ok()?;
    if h.subagent_origin.is_some()
        || h.thread_id != id
        || partition.file_name()?.to_str()? != workspace_key(h.repository.root())
    {
        return None;
    }
    Some((h.thread_id, h.repository.root().to_path_buf()))
}

pub fn projects(root: &LocalDataRoot) -> Result<BTreeSet<PathBuf>, Error> {
    let mut repos = BTreeSet::new();
    let Some(threads) = threads_root(root)? else {
        return Ok(repos);
    };
    for item in fs::read_dir(&threads).map_err(ioe)? {
        let item = item.map_err(ioe)?;
        if !item.file_type().map_err(ioe)?.is_dir() {
            continue;
        }
        let Some(part) = direct(&item.path(), &threads, true)? else {
            continue;
        };
        // Only one identity header is needed for a whole partition.
        for file in fs::read_dir(&part).map_err(ioe)? {
            if let Some((_, repo)) = root_header(&file.map_err(ioe)?.path(), &part) {
                repos.insert(repo);
                break;
            }
        }
    }
    Ok(repos)
}

pub fn selected_path(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    id: &str,
) -> Result<PathBuf, Error> {
    if !valid_thread_id(id) || id.len() > 240 {
        return Err(Error::InvalidConversationId);
    }
    let part = partition(root, repo)?.ok_or(Error::ThreadNotFound)?;
    let path =
        direct(&part.join(format!("{id}.jsonl")), &part, false)?.ok_or(Error::ThreadNotFound)?;
    if !root_header(&path, &part).is_some_and(|(_, r)| r == repo.root()) {
        return Err(Error::InvalidConversationPath);
    }
    Ok(path)
}

/// Read-side observation of a previously resolved managed path; opening a
/// writer still requires the shared lock and guard.
pub fn observed_archive_state(path: &Path) -> &'static str {
    match archive::read(path) {
        Ok(false) => "active",
        Ok(true) => "archived",
        Err(_) => "unavailable",
    }
}

fn short_title(value: &str) -> Option<String> {
    let normalized = value.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = normalized.chars().take(112).collect();
    (!short.is_empty()).then_some(short)
}

fn title(path: &Path, part: &Path, id: &str) -> String {
    // Never follow a title sidecar link, and bound both sidecar and fallback.
    if let Ok(Some(path)) = direct(&path.with_extension("title.json"), part, false)
        && let Ok(f) = File::open(path)
    {
        let mut buf = Vec::new();
        if f.take((TITLE_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .is_ok()
            && buf.len() <= TITLE_BYTES
            && let Ok(v) = serde_json::from_slice::<serde_json::Value>(&buf)
            && let Some(title) = v
                .as_str()
                .or_else(|| v.get("title")?.as_str())
                .and_then(short_title)
        {
            return title;
        }
    }
    if let Ok(f) = File::open(path) {
        let mut lines = BufReader::new(f.take(PREVIEW_BYTES));
        let mut buf = Vec::new();
        while let Ok(n) = lines.read_until(b'\n', &mut buf) {
            if n == 0 || !buf.ends_with(b"\n") {
                break;
            }
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&buf)
                && matches!(
                    v.get("event").and_then(|v| v.as_str()),
                    Some(
                        "user_message" | "user_message_submitted" | "skill_user_message_submitted"
                    )
                )
                && let Some(title) = v
                    .get("content")
                    .and_then(|v| v.as_str())
                    .and_then(short_title)
            {
                return title;
            }
            buf.clear();
        }
    }
    id.to_owned()
}

pub fn selected_title(path: &Path, id: &str) -> String {
    path.parent()
        .map_or_else(|| id.to_owned(), |p| title(path, p, id))
}

pub fn list(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    archived: bool,
    offset: usize,
    limit: usize,
) -> Result<(Vec<Summary>, Option<usize>), Error> {
    let Some(part) = partition(root, repo)? else {
        return Ok((vec![], None));
    };
    let mut rows = Vec::new();
    for item in fs::read_dir(&part).map_err(ioe)? {
        let item = item.map_err(ioe)?;
        if !item.file_type().map_err(ioe)?.is_file() {
            continue;
        }
        let path = item.path();
        let Some((id, bound)) = root_header(&path, &part) else {
            continue;
        };
        // Verified headers keep listing independent of replay, and the shared
        // marker decoder is the same one as CLI/TUI. Unknown state belongs in
        // neither view; it must not be silently presented as resumable.
        if bound != repo.root() || archive::read(&path) != Ok(archived) {
            continue;
        }
        let mtime = item
            .metadata()
            .map_err(ioe)?
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        rows.push((std::cmp::Reverse(mtime), id, path));
    }
    rows.sort_unstable();
    let end = offset.saturating_add(limit);
    let next = (end < rows.len()).then_some(end);
    Ok((
        rows.into_iter()
            .skip(offset)
            .take(limit)
            .map(|(mtime, id, p)| Summary {
                title: title(&p, &part, &id),
                id,
                updated_at: mtime.0,
            })
            .collect(),
        next,
    ))
}
