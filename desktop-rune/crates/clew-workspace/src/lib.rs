//! Local, read-only desktop workspace reads. The host binds `root` to the
//! selected, known project's actual directory. Do not expose this as an
//! Agent tool or send inspected contents to the model or conversation log.
mod git;

use std::{
    error, fmt,
    fs::{self, File, Metadata, OpenOptions},
    io,
    path::{Path, PathBuf},
};

pub use git::{ChangedFile, Patch, Review, ReviewKind, review_files, review_patch};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    Blocked,
    Missing,
    Unavailable,
    Git(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Blocked => f.write_str("workspace_files_blocked"),
            Self::Missing => f.write_str("workspace_files_missing"),
            Self::Unavailable => f.write_str("workspace_files_unavailable"),
            Self::Git(message) => f.write_str(message),
        }
    }
}

impl error::Error for Error {}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Self::Missing,
            _ => Self::Unavailable,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub path: String,
    pub kind: EntryKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileList {
    pub items: Vec<FileEntry>,
    pub limited: bool,
}

fn valid_segment(part: &str) -> bool {
    if part.is_empty()
        || matches!(part, "." | "..")
        || [".git", ".svn", ".hg"]
            .iter()
            .any(|x| part.eq_ignore_ascii_case(x))
        || part
            .chars()
            .any(|ch| matches!(ch, ':' | '\\') || ch.is_control())
    {
        return false;
    }
    if cfg!(windows) {
        let stem = part
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        let port = stem
            .strip_prefix("com")
            .or_else(|| stem.strip_prefix("lpt"));
        if part.ends_with(['.', ' '])
            || matches!(stem.as_str(), "con" | "prn" | "aux" | "nul")
            || port.is_some_and(|suffix| {
                matches!(
                    suffix,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        {
            return false;
        }
    }
    true
}

fn canonical_root(root: &Path) -> Result<PathBuf> {
    if !root.is_absolute() {
        return Err(Error::Blocked);
    }
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(Error::Blocked);
    }
    Ok(root)
}

#[cfg(windows)]
fn same_root_spelling(requested: &Path, canonical: &Path) -> bool {
    use std::path::{Component, Prefix};
    fn identity(path: &Path) -> Option<(String, Vec<std::ffi::OsString>)> {
        let mut components = path.components();
        let prefix = match components.next()? {
            Component::Prefix(prefix) => match prefix.kind() {
                Prefix::Disk(letter) | Prefix::VerbatimDisk(letter) => {
                    (letter.to_ascii_uppercase() as char).to_string()
                }
                Prefix::UNC(server, share) | Prefix::VerbatimUNC(server, share) => format!(
                    "{}/{}",
                    server.to_string_lossy().to_ascii_lowercase(),
                    share.to_string_lossy().to_ascii_lowercase()
                ),
                _ => return None,
            },
            _ => return None,
        };
        let segments = components
            .filter_map(|component| {
                if let Component::Normal(segment) = component {
                    Some(segment.to_os_string())
                } else {
                    None
                }
            })
            .collect();
        Some((prefix, segments))
    }
    identity(requested).is_some_and(|key| Some(key) == identity(canonical))
}

#[cfg(not(windows))]
fn same_root_spelling(requested: &Path, canonical: &Path) -> bool {
    requested == canonical
}

fn is_link(meta: &Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // Includes junctions, mounted file systems, and offline reparse points.
        meta.file_attributes() & 0x0400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

fn checked_child(root: &Path, relative: &str, allow_root: bool) -> Result<PathBuf> {
    if allow_root && relative.is_empty() {
        return Ok(root.into());
    }
    let mut path = root.to_path_buf();
    if relative.encode_utf16().count() > 4096 {
        return Err(Error::Blocked);
    }
    let mut last = relative.split('/').peekable();
    for depth in 0.. {
        let Some(part) = last.next() else { break };
        if depth >= 48 || !valid_segment(part) {
            return Err(Error::Blocked);
        }
        path.push(part);
        let meta = fs::symlink_metadata(&path)?;
        if is_link(&meta) || (last.peek().is_some() && !meta.is_dir()) {
            return Err(Error::Blocked);
        }
    }
    if path.canonicalize()? != path {
        return Err(Error::Blocked);
    }
    Ok(path)
}

/// Directory-only enumeration with the Electron listing cap.
pub fn list_files(root: &Path, relative: &str) -> Result<FileList> {
    const CAP: usize = 400;
    let real_root = canonical_root(root)?;
    if !same_root_spelling(root, &real_root) {
        return Err(Error::Blocked);
    }
    let root = real_root;
    let mut entries = fs::read_dir(checked_child(&root, relative, true)?)?;
    checked_child(&root, relative, true)?;
    let mut items = Vec::new();
    for entry in entries.by_ref().take(CAP) {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_segment(&name) {
            continue;
        }
        let path = if relative.is_empty() {
            name
        } else {
            format!("{relative}/{name}")
        };
        if path.encode_utf16().count() > 4096 {
            continue;
        }
        let meta = entry.metadata()?;
        if is_link(&meta) {
            continue;
        }
        let kind = if meta.is_dir() {
            EntryKind::Directory
        } else if meta.is_file() {
            EntryKind::File
        } else {
            continue;
        };
        items.push(FileEntry { path, kind });
    }
    let limited = entries.next().is_some();
    items.sort_by(|a, b| {
        (a.kind == EntryKind::File)
            .cmp(&(b.kind == EntryKind::File))
            .then_with(|| natural_cmp(&a.path, &b.path))
    });
    Ok(FileList { items, limited })
}

/// Search the selected workspace, including folders the renderer has not opened.
pub fn find_files(root: &Path, query: &str) -> Result<FileList> {
    let query = query.trim().replace('\\', "/").to_lowercase();
    let empty = || FileList {
        items: Vec::new(),
        limited: false,
    };
    if query.is_empty() || query.encode_utf16().count() > 256 || query.chars().any(char::is_control)
    {
        return Ok(empty());
    }
    let real_root = canonical_root(root)?;
    if !same_root_spelling(root, &real_root) {
        return Err(Error::Blocked);
    }
    let root = real_root;
    let mut dirs = std::collections::VecDeque::from([String::new()]);
    let mut found = Vec::new();
    let (mut scanned, mut queued, mut limited) = (0, 1, false);
    'walk: while let Some(relative) = dirs.pop_front() {
        let entries = checked_child(&root, &relative, true).and_then(|dir| Ok(fs::read_dir(dir)?));
        let entries = match entries {
            Ok(entries) => entries,
            Err(e) if relative.is_empty() => return Err(e),
            Err(_) => {
                limited = true;
                continue;
            }
        };
        for entry in entries {
            if scanned == 6400 {
                limited = true;
                break 'walk;
            }
            scanned += 1;
            let Ok(entry) = entry else {
                limited = true;
                continue;
            };
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !valid_segment(&name) {
                continue;
            }
            let path = if relative.is_empty() {
                name.clone()
            } else {
                format!("{relative}/{name}")
            };
            if path.encode_utf16().count() > 4096 {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(entry.path()) else {
                limited = true;
                continue;
            };
            if is_link(&meta) {
                continue;
            }
            let name = name.to_lowercase();
            if meta.is_dir() {
                if queued >= 240
                    || path.split('/').count() >= 48
                    || matches!(name.as_str(), "node_modules" | ".venv" | "__pycache__")
                {
                    limited = true;
                } else {
                    dirs.push_back(path);
                    queued += 1;
                }
            } else if meta.is_file() {
                let full = path.to_lowercase();
                let rank = if full == query {
                    0
                } else if name == query {
                    1
                } else if name.starts_with(&query) {
                    2
                } else if name.contains(&query) {
                    3
                } else if full.contains(&query) {
                    4
                } else {
                    continue;
                };
                found.push((rank, path));
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| natural_cmp(&a.1, &b.1)));
    limited |= found.len() > 24;
    let items = found
        .into_iter()
        .take(24)
        .map(|(_, path)| FileEntry {
            path,
            kind: EntryKind::File,
        })
        .collect();
    Ok(FileList { items, limited })
}

fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let af = a.to_lowercase();
    let bf = b.to_lowercase();
    let mut x = af.as_str();
    let mut y = bf.as_str();
    loop {
        let (Some(cx), Some(cy)) = (x.chars().next(), y.chars().next()) else {
            return x.len().cmp(&y.len()).then_with(|| a.cmp(b));
        };
        if cx.is_ascii_digit() && cy.is_ascii_digit() {
            let nx = x.bytes().take_while(|c| c.is_ascii_digit()).count();
            let ny = y.bytes().take_while(|c| c.is_ascii_digit()).count();
            let dx = x[..nx].trim_start_matches('0');
            let dy = y[..ny].trim_start_matches('0');
            let order = dx.len().cmp(&dy.len()).then_with(|| dx.cmp(dy));
            if !order.is_eq() {
                return order;
            }
            x = &x[nx..];
            y = &y[ny..];
        } else {
            let order = cx.cmp(&cy);
            if !order.is_eq() {
                return order;
            }
            x = &x[cx.len_utf8()..];
            y = &y[cy.len_utf8()..];
        }
    }
}

fn open_regular(path: &Path, before: &Metadata) -> Result<File> {
    if !before.is_file() || is_link(before) {
        return Err(Error::Blocked);
    }
    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        opts.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
    }
    let handle = opts.open(path)?;
    let actual = handle.metadata()?;
    if !actual.is_file() || is_link(&actual) || !same_file(before, &actual) {
        return Err(Error::Blocked);
    }
    let current = fs::symlink_metadata(path)?;
    if is_link(&current) || !same_file(&current, &actual) {
        return Err(Error::Blocked);
    }
    Ok(handle)
}

fn same_file(a: &Metadata, b: &Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        a.ino() == b.ino() && a.dev() == b.dev()
    }
    #[cfg(not(unix))]
    {
        a.len() == b.len()
            && a.created().ok() == b.created().ok()
            && a.modified().ok() == b.modified().ok()
    }
}
