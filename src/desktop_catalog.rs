//! Read-side discovery for the packaged desktop. Never creates partitions,
//! resumes a thread, or requests a credential. Execution remains with the CLI.
use super::{ConversationCatalogError as Error, archive, valid_thread_id, workspace_key};
use crate::{JsonlThreadStore, RepositoryBinding, local_data_root::LocalDataRoot};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{self, BufRead, BufReader, Read},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use unicode_normalization::UnicodeNormalization;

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

// Bound the number of directory entries examined, including unrelated entries.
// This observation never enumerates the contents of a project partition.
const REVISION_PARTITION_LIMIT: usize = 1024;

#[derive(Debug)]
pub enum RevisionError {
    Catalog(Error),
    Limit,
}

impl From<Error> for RevisionError {
    fn from(error: Error) -> Self {
        Self::Catalog(error)
    }
}

#[derive(Serialize)]
pub struct Revision {
    pub catalog: String,
    pub project: Option<String>,
}

fn hash_time(hash: &mut ring::digest::Context, time: SystemTime) {
    let (sign, duration) = match time.duration_since(UNIX_EPOCH) {
        Ok(duration) => (1, duration),
        Err(before_epoch) => (0, before_epoch.duration()),
    };
    hash.update(&[sign]);
    hash.update(&duration.as_secs().to_le_bytes());
    hash.update(&duration.subsec_nanos().to_le_bytes());
}

fn hash_directory(
    hash: &mut ring::digest::Context,
    name: &str,
    meta: &fs::Metadata,
) -> Result<(), Error> {
    hash.update(&(name.len() as u64).to_le_bytes());
    hash.update(name.as_bytes());
    hash_time(hash, meta.modified().map_err(ioe)?);
    // Directory identity and change time cover normal atomic replacement
    // without looking at file bodies. Other platforms still have mtime and
    // may expose creation time as an additional discriminator.
    if let Ok(created) = meta.created() {
        hash.update(&[1]);
        hash_time(hash, created);
    } else {
        hash.update(&[0]);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        hash.update(&meta.dev().to_le_bytes());
        hash.update(&meta.ino().to_le_bytes());
        hash.update(&meta.ctime().to_le_bytes());
        hash.update(&meta.ctime_nsec().to_le_bytes());
    }
    Ok(())
}

fn finish(hash: ring::digest::Context) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut token = String::with_capacity(64);
    for &byte in hash.finish().as_ref() {
        token.push(char::from(HEX[usize::from(byte >> 4)]));
        token.push(char::from(HEX[usize::from(byte & 15)]));
    }
    token
}

/// O(number of managed partitions), plus one selected directory stat.
/// Creating the first record in an already-existing empty partition changes
/// that directory's times, not the shared threads root. No JSONL is opened.
pub fn revision(
    root: &LocalDataRoot,
    repo: Option<&RepositoryBinding>,
) -> Result<Revision, RevisionError> {
    let app_is_present = match fs::symlink_metadata(root.path()) {
        Ok(m) if m.is_dir() && !m.file_type().is_symlink() => true,
        Ok(_) => return Err(Error::InvalidConversationPath.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => false,
        Err(e) => return Err(ioe(e).into()),
    };
    let mut h = ring::digest::Context::new(&ring::digest::SHA256);
    h.update(b"clew-desktop-catalog-revision-v1");
    let Some(threads) = (if app_is_present {
        threads_root(root)?
    } else {
        None
    }) else {
        return Ok(Revision {
            catalog: finish(h),
            project: None,
        });
    };
    if repo.is_some_and(|repo| threads.starts_with(repo.root())) {
        return Err(Error::StateInsideRepository.into());
    }
    let mut rows = BTreeMap::new();
    for (index, entry) in fs::read_dir(&threads).map_err(ioe)?.enumerate() {
        if index >= REVISION_PARTITION_LIMIT {
            return Err(RevisionError::Limit);
        }
        let entry = entry.map_err(ioe)?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if name.len() != 16
            || !name
                .bytes()
                .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
        {
            continue;
        }
        // DirEntry::metadata does not follow symlinks. Ignore candidates
        // which disappeared during an observed concurrent directory change.
        let meta = match entry.metadata() {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ioe(e).into()),
        };
        if meta.is_dir() && !meta.file_type().is_symlink() {
            rows.insert(name, meta);
        }
    }
    for (name, meta) in rows {
        hash_directory(&mut h, &name, &meta)?;
    }
    let project = if let Some(repo) = repo {
        let key = workspace_key(repo.root());
        if let Some(path) = direct(&threads.join(&key), &threads, true)? {
            let meta = fs::symlink_metadata(&path).map_err(ioe)?;
            if !meta.is_dir() || meta.file_type().is_symlink() {
                return Err(Error::InvalidConversationPath.into());
            }
            let mut one = ring::digest::Context::new(&ring::digest::SHA256);
            one.update(b"clew-desktop-project-revision-v1");
            hash_directory(&mut one, &key, &meta)?;
            Some(finish(one))
        } else {
            None
        }
    } else {
        None
    };
    Ok(Revision {
        catalog: finish(h),
        project,
    })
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

fn custom_title(path: &Path, part: &Path) -> Option<String> {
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
                .filter(|title| !title.trim().is_empty())
        {
            return Some(title.to_owned());
        }
    }
    None
}

fn title(path: &Path, part: &Path, id: &str) -> String {
    if let Some(name) = custom_title(path, part).and_then(|s| short_title(&s)) {
        return name;
    }
    if JsonlThreadStore::has_edit_history_hint(path) {
        return JsonlThreadStore::effective_initial_input_for_catalog(path)
            .ok()
            .flatten()
            .as_deref()
            .and_then(short_title)
            .unwrap_or_else(|| id.to_owned());
    }
    if let Ok(f) = File::open(path) {
        let mut lines = BufReader::new(f.take(PREVIEW_BYTES));
        let mut buf = Vec::new();
        while let Ok(n) = lines.read_until(b'\n', &mut buf) {
            if n == 0 || !buf.ends_with(b"\n") {
                break;
            }
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&buf) {
                if id.starts_with("thread-peer-")
                    && v["event"] == "peer_thread_message"
                    && v["historical"] != true
                    && let Ok(input) = serde_json::from_value::<
                        crate::collaboration_input::PeerThreadInput,
                    >(v["input"].clone())
                    && !input.is_result()
                {
                    // Desktop's local fallback, just like the first user input.
                    // peer_title() deliberately does not expose this text.
                    return short_title(input.body()).unwrap_or_else(|| id.to_owned());
                }
                if matches!(
                    v.get("event").and_then(|v| v.as_str()),
                    Some(
                        "user_message"
                            | "user_message_submitted"
                            | "skill_user_message_submitted"
                            | "image_user_message_submitted"
                    )
                ) {
                    // A pure-image first input has no text title. Do not silently
                    // use a later question as though it were the initial one.
                    return v
                        .get("content")
                        .and_then(|v| v.as_str())
                        .and_then(short_title)
                        .unwrap_or_else(|| id.to_owned());
                }
            }
            buf.clear();
        }
    }
    id.to_owned()
}

/// A peer-visible title is metadata, not the sidebar's first-message fallback.
/// Conversation excerpts, if requested, are a separate read projection.
pub fn peer_title(path: &Path) -> Option<String> {
    custom_title(path, path.parent()?).and_then(|title| short_title(&title))
}

/// Resolve one active, managed top-level identity without opening its transcript.
pub fn resolve_peer_thread(
    root: &LocalDataRoot,
    id: &str,
) -> Result<(PathBuf, RepositoryBinding), Error> {
    if !valid_thread_id(id) || id.len() > 160 {
        return Err(Error::InvalidConversationId);
    }
    let threads = threads_root(root)?.ok_or(Error::ThreadNotFound)?;
    let mut found = None;
    for (index, part) in fs::read_dir(&threads).map_err(ioe)?.enumerate() {
        if index >= REVISION_PARTITION_LIMIT {
            return Err(Error::Io(io::ErrorKind::InvalidData));
        }
        let part = part.map_err(ioe)?;
        if !part.file_type().map_err(ioe)?.is_dir() {
            continue;
        }
        let Some(part) = direct(&part.path(), &threads, true)? else {
            continue;
        };
        let Some(path) = direct(&part.join(format!("{id}.jsonl")), &part, false)? else {
            continue;
        };
        let Some((_, repo)) = root_header(&path, &part) else {
            return Err(Error::InvalidConversationPath);
        };
        if archive::read(&path) != Ok(false) {
            return Err(Error::InvalidConversationPath);
        }
        let repository =
            RepositoryBinding::new(&repo).map_err(|_| Error::InvalidConversationPath)?;
        if repository.root() != repo || found.replace((path, repository)).is_some() {
            return Err(Error::InvalidConversationPath);
        }
    }
    found.ok_or(Error::ThreadNotFound)
}

#[derive(Serialize)]
pub struct PeerThreadCatalogEntry {
    pub thread_id: String,
    pub title: Option<String>,
    pub repo: PathBuf,
    pub status: &'static str,
}

/// The authorized roots may include subdirectories stored in their own
/// partitions. Enumerate only managed top-level identities, with no transcript
/// or preview read. IDs are a stable page order and never act as path input.
pub fn list_peer_threads(
    root: &LocalDataRoot,
    registered: &[PathBuf],
    after: Option<&str>,
    limit: usize,
) -> Result<(Vec<PeerThreadCatalogEntry>, bool), Error> {
    let Some(threads) = threads_root(root)? else {
        return Ok((Vec::new(), false));
    };
    let mut rows = BTreeMap::new();
    let mut count = 0;
    for part in fs::read_dir(&threads).map_err(ioe)? {
        let part = part.map_err(ioe)?;
        count += 1;
        if count > 16_384 {
            return Err(Error::Io(io::ErrorKind::InvalidData));
        }
        if !part.file_type().map_err(ioe)?.is_dir() {
            continue;
        }
        let Some(part) = direct(&part.path(), &threads, true).ok().flatten() else {
            continue;
        };
        for file in fs::read_dir(&part).map_err(ioe)? {
            let file = file.map_err(ioe)?;
            count += 1;
            if count > 16_384 {
                return Err(Error::Io(io::ErrorKind::InvalidData));
            }
            let path = file.path();
            let Some((id, repo)) = root_header(&path, &part) else {
                continue;
            };
            if repo.starts_with(&threads)
                || threads.starts_with(&repo)
                || threads.parent().is_some_and(|data| repo.starts_with(data))
                || !registered.iter().any(|root| repo.starts_with(root))
                || after.is_some_and(|cursor| id.as_str() <= cursor)
                || archive::read(&path) != Ok(false)
            {
                continue;
            }
            if rows
                .insert(
                    id.clone(),
                    PeerThreadCatalogEntry {
                        thread_id: id,
                        title: peer_title(&path),
                        repo,
                        status: if crate::is_thread_occupied(&path) {
                            "writer_attached"
                        } else {
                            "not_loaded"
                        },
                    },
                )
                .is_some()
            {
                return Err(Error::AmbiguousThreadId);
            }
            if rows.len() > limit + 1 {
                rows.pop_last();
            }
        }
    }
    let has_more = rows.len() > limit;
    Ok((rows.into_values().take(limit).collect(), has_more))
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArchivedTitleCursor {
    pub updated_at: u64,
    pub id: String,
    pub include_equal: bool,
}

impl ArchivedTitleCursor {
    pub fn valid(&self) -> bool {
        // Same full ID as selected_path. The timestamp crosses a JS number.
        self.id.len() <= 240
            && valid_thread_id(&self.id)
            && self.updated_at <= 9_007_199_254_740_991
    }

    fn contains(&self, time: Reverse<u64>, id: &str) -> bool {
        let mark = (Reverse(self.updated_at), self.id.as_str());
        let key = (time, id);
        key > mark || (self.include_equal && key == mark)
    }
}

fn archive_title_key(value: &str) -> String {
    // Match the Settings filter: NFKC, ECMAScript trim, then lowercase.
    value
        .nfkc()
        .collect::<String>()
        .trim_matches(|ch: char| ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace()))
        .to_lowercase()
}

/// Page the displayed archive titles of one authorized repository. Metadata
/// orders candidates first; transcript reads are limited to the verified
/// header and the existing bounded display-title projection.
pub fn archived_titles(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    query: &str,
    after: Option<&ArchivedTitleCursor>,
    limit: usize,
) -> Result<(Vec<Summary>, bool), Error> {
    let Some(part) = partition(root, repo)? else {
        return Ok((vec![], false));
    };
    let entries = match fs::read_dir(&part) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok((vec![], false)),
        Err(e) => return Err(ioe(e)),
    };
    let mut candidates = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ioe(e)),
        };
        let path = entry.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if path.extension().and_then(|s| s.to_str()) != Some("jsonl")
            || id.len() > 240
            || !valid_thread_id(id)
        {
            continue;
        }
        // Check only for a possible marker before doing any thread reads.
        // The shared decoder below determines the actual archive lifecycle.
        if !fs::symlink_metadata(archive::path(&path)).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let metadata = match entry.metadata() {
            Ok(m) if m.is_file() => m,
            Ok(_) => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ioe(e)),
        };
        // Exactly the same millisecond key as the ordinary catalog list.
        let time = Reverse(
            metadata
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as u64)
                .unwrap_or(0),
        );
        if after.is_none_or(|cursor| cursor.contains(time, id)) {
            candidates.push((time, id.to_owned(), path));
        }
    }
    candidates.sort_unstable();
    let needle = archive_title_key(query);
    let mut rows = Vec::new();
    for (time, id, path) in candidates {
        if !root_header(&path, &part).is_some_and(|(_, bound)| bound == repo.root())
            || archive::read(&path) != Ok(true)
        {
            continue;
        }
        // For an unfiltered page, proving an extra candidate is enough; do
        // not parse its title unless its row will be returned.
        if rows.len() == limit && needle.is_empty() {
            return Ok((rows, true));
        }
        let name = title(&path, &part, &id);
        if !needle.is_empty() && !archive_title_key(&name).contains(&needle) {
            continue;
        }
        if rows.len() == limit {
            return Ok((rows, true));
        }
        rows.push(Summary {
            id,
            title: name,
            updated_at: time.0,
        });
    }
    Ok((rows, false))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchRow {
    #[serde(flatten)]
    pub summary: Summary,
    pub archived: bool,
    pub first_prompt: Option<String>,
}

/// Search the effective first prompt, not a superseded input. Ordinary logs
/// retain the bounded prefix path; edited logs use the journal's projection.
/// A bounded/incomplete preamble remains visible as incomplete coverage.
fn first_prompt(path: &Path) -> (Option<String>, bool) {
    if JsonlThreadStore::has_edit_history_hint(path) {
        return match JsonlThreadStore::effective_initial_input_for_catalog(path) {
            Ok(prompt) => (prompt, true),
            Err(_) => (None, false),
        };
    }
    const SEARCH_PREFIX: u64 = 1024 * 1024;
    let Ok(file) = File::open(path) else {
        return (None, false);
    };
    let oversized = file
        .metadata()
        .map(|m| m.len() >= SEARCH_PREFIX)
        .unwrap_or(true);
    let mut lines = BufReader::new(file.take(SEARCH_PREFIX));
    let mut buf = Vec::new();
    loop {
        buf.clear();
        match lines.read_until(b'\n', &mut buf) {
            Ok(0) => return (None, !oversized),
            Ok(_) if buf.ends_with(b"\n") => {}
            _ => return (None, false),
        }
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&buf) else {
            return (None, false);
        };
        if matches!(
            v.get("event").and_then(|v| v.as_str()),
            Some(
                "user_message"
                    | "user_message_submitted"
                    | "skill_user_message_submitted"
                    | "image_user_message_submitted"
            )
        ) {
            return match v.get("content").and_then(|v| v.as_str()) {
                Some(content) => (Some(content.to_owned()), true),
                None => (None, false),
            };
        }
    }
}

/// Page by *examined* records so zero matches does not mean end of search.
/// Caller supplies one already-authorized project; no global arbitrary paths.
pub fn search(
    root: &LocalDataRoot,
    repo: &RepositoryBinding,
    needle: &str,
    offset: usize,
    limit: usize,
) -> Result<(Vec<SearchRow>, Option<usize>, bool), Error> {
    let Some(part) = partition(root, repo)? else {
        return Ok((vec![], None, true));
    };
    let mut candidates = Vec::new();
    let mut complete = true;
    for item in fs::read_dir(&part).map_err(ioe)? {
        let item = item.map_err(ioe)?;
        if item.path().extension().and_then(|e| e.to_str()) != Some("jsonl") {
            continue;
        }
        let Some((id, bound)) = root_header(&item.path(), &part) else {
            complete = false;
            continue;
        };
        if bound != repo.root() {
            continue;
        }
        let Ok(archived) = archive::read(&item.path()) else {
            complete = false;
            continue;
        };
        let time = item
            .metadata()
            .map_err(ioe)?
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0);
        candidates.push((std::cmp::Reverse(time), id, item.path(), archived));
    }
    candidates.sort_unstable();
    let next =
        (offset.saturating_add(limit) < candidates.len()).then_some(offset.saturating_add(limit));
    let needle = needle.to_lowercase();
    let mut rows = Vec::new();
    for (time, id, path, archived) in candidates.into_iter().skip(offset).take(limit) {
        let name = title(&path, &part, &id);
        let (prompt, whole) = if needle.is_empty() {
            (None, true)
        } else {
            first_prompt(&path)
        };
        complete &= whole;
        if custom_title(&path, &part)
            .unwrap_or_else(|| name.clone())
            .to_lowercase()
            .contains(&needle)
            || prompt
                .as_ref()
                .is_some_and(|p| p.to_lowercase().contains(&needle))
        {
            rows.push(SearchRow {
                summary: Summary {
                    id,
                    title: name,
                    updated_at: time.0,
                },
                archived,
                first_prompt: prompt.map(|p| {
                    p.split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(240)
                        .collect()
                }),
            });
        }
    }
    Ok((rows, next, complete))
}

#[cfg(test)]
mod edit_consumer_tests {
    use super::*;
    use crate::{
        ConversationCatalog, EditInputAnchor, EditRequest, TaskKind, thread_store::ThreadEvent,
    };
    use std::io::Write;

    fn fixture() -> (tempfile::TempDir, ConversationCatalog, JsonlThreadStore) {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let catalog = ConversationCatalog::at(
            root.path().join("state"),
            RepositoryBinding::new(repo).unwrap(),
        )
        .unwrap();
        let mut store = catalog.create("original").unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::UserMessageSubmitted {
                    input_id: "initial".into(),
                    content: "obsolete first prompt".into(),
                },
            )
            .unwrap();
        store
            .append(
                "s",
                1,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        (root, catalog, store)
    }

    #[test]
    fn edited_first_prompt_drives_default_title_and_search_not_old_physical_text() {
        let (_root, catalog, mut store) = fixture();
        let path = store.path().to_path_buf();
        assert_eq!(selected_title(&path, "original"), "obsolete first prompt");
        let edit = store
            .prepare_edit(EditRequest {
                operation_id: "edit-first".into(),
                input_id: "replacement-first".into(),
                anchor: EditInputAnchor {
                    sequence: 3,
                    input_id: "initial".into(),
                    session_id: "s".into(),
                    turn_id: 1,
                },
                text: "current first prompt".into(),
                retained_indexes: vec![],
                images: vec![],
                skills: None,
            })
            .unwrap();
        store.commit_edit(&edit, "s", 2, None).unwrap();
        store
            .append(
                "s",
                2,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        assert_eq!(selected_title(&path, "original"), "current first prompt");
        assert_eq!(
            first_prompt(&path),
            (Some("current first prompt".into()), true)
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("obsolete first prompt")
        );
        // User-owned title remains authoritative, while prompt search is effective.
        fs::write(path.with_extension("title.json"), r#"{"title":"my title"}"#).unwrap();
        assert_eq!(
            title(&path, catalog.workspace_dir(), "original"),
            "my title"
        );
        assert_eq!(
            first_prompt(&path),
            (Some("current first prompt".into()), true)
        );
    }

    #[test]
    fn pure_image_first_prompt_does_not_borrow_a_later_inputs_title() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("pictures.jsonl");
        // Catalog probes are lightweight metadata reads, not execution replay.
        fs::write(
            &path,
            concat!(
                "{\"event\":\"image_user_message_submitted\",\"content\":\"\"}\n",
                "{\"event\":\"user_message_submitted\",\"content\":\"later prompt\"}\n"
            ),
        )
        .unwrap();
        assert_eq!(selected_title(&path, "pictures"), "pictures");
        assert_eq!(first_prompt(&path), (Some(String::new()), true));
    }

    #[test]
    fn ordinary_catalog_prompt_read_does_not_parse_large_unrelated_suffix() {
        let (_root, _catalog, store) = fixture();
        let path = store.path().to_path_buf();
        drop(store);
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&vec![b'x'; 2 * 1024 * 1024])
            .unwrap();
        assert!(!JsonlThreadStore::has_edit_history_hint(&path));
        assert_eq!(selected_title(&path, "original"), "obsolete first prompt");
        assert_eq!(
            first_prompt(&path),
            (Some("obsolete first prompt".into()), true)
        );
    }
}
