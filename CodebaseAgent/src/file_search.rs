//! Permission-bound path discovery for composer completion, independent of model tools.
//!
//! Only root-local and nested `.gitignore` files are parsed; the match library
//! never walks or reads files. Git metadata and discovered links are omitted.
//! The host owns scheduling and cancellation; this module performs one bounded
//! scan and exposes pure in-memory matching for subsequent queries.
use crate::TurnCancellation;
use crate::permissions::EffectivePermissions;
use crate::repository::{
    RepositoryAccess, RepositoryBinding, RepositoryEntryKind, RepositoryError,
};
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const MAXIMUM_INDEX_ENTRIES: usize = 20_000;
pub const MAXIMUM_INDEX_PATH_BYTES: usize = 4 * 1024 * 1024;
pub const MAXIMUM_VISITED_ENTRIES: usize = 100_000;
pub const MAXIMUM_DIRECTORY_DEPTH: usize = 64;
pub const MAXIMUM_IGNORE_FILE_BYTES: usize = 64 * 1024;
pub const MAXIMUM_IGNORE_TOTAL_BYTES: usize = 256 * 1024;
pub const MAXIMUM_SEARCH_RESULTS: usize = 20;
pub const MAXIMUM_QUERY_CHARACTERS: usize = 256;

#[derive(Clone)]
pub struct FileSearchSource {
    repository: RepositoryAccess,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileMatch {
    pub path: String,
    pub is_directory: bool,
    /// UTF-8 byte offsets of matched character starts in `path`.
    pub indices: Vec<usize>,
}

#[derive(Clone, Debug, Default)]
pub struct FileIndex {
    entries: Vec<FileMatch>,
    pub truncated: bool,
    pub skipped_entries: usize,
    pub ignore_rules_incomplete: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSearchError {
    Cancelled,
    Repository(RepositoryError),
}

impl std::fmt::Display for FileSearchError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => formatter.write_str("file search cancelled"),
            Self::Repository(error) => write!(formatter, "file search unavailable: {error:?}"),
        }
    }
}

impl std::error::Error for FileSearchError {}

impl FileSearchSource {
    pub fn new(
        binding: RepositoryBinding,
        permissions: EffectivePermissions,
    ) -> Result<Self, RepositoryError> {
        Ok(Self {
            repository: RepositoryAccess::new(binding, permissions)?,
        })
    }

    pub fn scan(&self, cancellation: &TurnCancellation) -> Result<FileIndex, FileSearchError> {
        self.scan_with_ignored(cancellation, false)
    }

    /// Including ignored paths changes discovery only; repository permissions,
    /// link handling, Git administrative exclusions, and scan limits still apply.
    pub fn scan_with_ignored(
        &self,
        cancellation: &TurnCancellation,
        include_ignored: bool,
    ) -> Result<FileIndex, FileSearchError> {
        let mut index = FileIndex::default();
        let mut visited = 0usize;
        let mut path_bytes = 0usize;
        let mut ignore_bytes = 0usize;
        let mut pending = vec![(PathBuf::new(), Vec::<Arc<Gitignore>>::new(), 0usize)];
        while let Some((directory, mut rules, depth)) = pending.pop() {
            if cancellation.is_cancelled() {
                return Err(FileSearchError::Cancelled);
            }
            if visited == MAXIMUM_VISITED_ENTRIES {
                index.truncated = true;
                break;
            }
            let (listing, truncated, count) = match self.repository.list_directory_bounded(
                &directory,
                MAXIMUM_VISITED_ENTRIES - visited,
                MAXIMUM_INDEX_PATH_BYTES,
                cancellation,
            ) {
                Ok(listing) => listing,
                Err(error) if directory.as_os_str().is_empty() => {
                    return Err(FileSearchError::Repository(error));
                }
                Err(_) => {
                    index.skipped_entries += 1;
                    continue;
                }
            };
            if cancellation.is_cancelled() {
                return Err(FileSearchError::Cancelled);
            }
            visited += count;
            index.truncated |= truncated;
            index.skipped_entries += listing.skipped_entries;
            if !include_ignored {
                // Denied entries are intentionally unnamed. They may include ignore
                // files, so a filtered listing cannot prove every rule was available.
                index.ignore_rules_incomplete |= listing.skipped_entries > 0;
                index.ignore_rules_incomplete |= listing.entries.iter().any(|entry| {
                    entry.kind() != RepositoryEntryKind::File
                        && entry
                            .relative_path()
                            .file_name()
                            .is_some_and(|name| name == ".gitignore")
                });
                if listing.entries.iter().any(|entry| {
                    entry.kind() == RepositoryEntryKind::File
                        && entry
                            .relative_path()
                            .file_name()
                            .is_some_and(|name| name == ".gitignore")
                }) {
                    let ignore_path = directory.join(".gitignore");
                    let remaining = MAXIMUM_IGNORE_TOTAL_BYTES.saturating_sub(ignore_bytes);
                    if remaining == 0 {
                        index.ignore_rules_incomplete = true;
                    } else {
                        match self.repository.read_text(
                            &ignore_path,
                            remaining.min(MAXIMUM_IGNORE_FILE_BYTES) as u64,
                        ) {
                            Ok(file) => {
                                ignore_bytes += file.text().len();
                                let mut builder =
                                    GitignoreBuilder::new(self.repository.root().join(&directory));
                                for line in file.text().lines() {
                                    if cancellation.is_cancelled() {
                                        return Err(FileSearchError::Cancelled);
                                    }
                                    if builder
                                        .add_line(
                                            Some(self.repository.root().join(&ignore_path)),
                                            line,
                                        )
                                        .is_err()
                                    {
                                        index.ignore_rules_incomplete = true;
                                    }
                                }
                                match builder.build() {
                                    Ok(rule) => rules.push(Arc::new(rule)),
                                    Err(_) => index.ignore_rules_incomplete = true,
                                }
                            }
                            Err(_) => index.ignore_rules_incomplete = true,
                        }
                    }
                }
            }
            for entry in listing.entries.into_iter().rev() {
                if cancellation.is_cancelled() {
                    return Err(FileSearchError::Cancelled);
                }
                let is_directory = match entry.kind() {
                    RepositoryEntryKind::File => false,
                    RepositoryEntryKind::Directory => true,
                    RepositoryEntryKind::Symlink | RepositoryEntryKind::Other => {
                        index.skipped_entries += 1;
                        continue;
                    }
                };
                let relative = entry.relative_path();
                // Git administrative data is not a useful file-reference candidate.
                if relative.file_name().is_some_and(|name| name == ".git") {
                    continue;
                }
                let absolute = self.repository.root().join(relative);
                let matched = rules.iter().rev().find_map(|rule| {
                    let matched = rule.matched(&absolute, is_directory);
                    (!matched.is_none()).then_some(matched.is_ignore())
                });
                if matched == Some(true) {
                    continue;
                }
                let Some(path) = slash_path(relative) else {
                    index.skipped_entries += 1;
                    continue;
                };
                if path.chars().any(char::is_control) {
                    index.skipped_entries += 1;
                    continue;
                }
                if index.entries.len() == MAXIMUM_INDEX_ENTRIES
                    || path.len() > MAXIMUM_INDEX_PATH_BYTES.saturating_sub(path_bytes)
                {
                    index.truncated = true;
                    pending.clear();
                    break;
                }
                path_bytes += path.len();
                index.entries.push(FileMatch {
                    path,
                    is_directory,
                    indices: Vec::new(),
                });
                if is_directory {
                    if depth < MAXIMUM_DIRECTORY_DEPTH {
                        pending.push((relative.to_path_buf(), rules.clone(), depth + 1));
                    } else {
                        index.truncated = true;
                    }
                }
            }
        }
        index
            .entries
            .sort_by(|left, right| left.path.cmp(&right.path));
        Ok(index)
    }
}

impl FileIndex {
    pub fn search(&self, query: &str, limit: usize) -> Vec<FileMatch> {
        self.search_ranked(query, limit, false)
    }

    /// The Desktop picker keeps exact directory names in the capped result set,
    /// including nested basenames and an explicitly written trailing separator.
    pub fn search_desktop_mentions(&self, query: &str, limit: usize) -> Vec<FileMatch> {
        self.search_ranked(query, limit, true)
    }

    fn search_ranked(&self, query: &str, limit: usize, prefer_folders: bool) -> Vec<FileMatch> {
        let query = query.replace('\\', "/");
        if query.is_empty() || query.chars().count() > MAXIMUM_QUERY_CHARACTERS || limit == 0 {
            return Vec::new();
        }
        let folder_query = query.trim_end_matches('/');
        let lower_folder_query: String =
            folder_query.chars().flat_map(char::to_lowercase).collect();
        let matches_folder_query = |value: &str| {
            value
                .chars()
                .flat_map(char::to_lowercase)
                .eq(lower_folder_query.chars())
        };
        let mut matches: Vec<_> = self
            .entries
            .iter()
            .filter_map(|entry| {
                let folder_rank = if prefer_folders && entry.is_directory {
                    if matches_folder_query(&entry.path) {
                        2
                    } else if !folder_query.contains('/')
                        && matches_folder_query(
                            entry.path.rsplit('/').next().unwrap_or(&entry.path),
                        )
                    {
                        1
                    } else {
                        0
                    }
                } else {
                    0
                };
                let matched_query = if folder_rank > 0 {
                    folder_query
                } else {
                    &query
                };
                let (score, indices) = fuzzy_match(&entry.path, matched_query)?;
                Some((
                    folder_rank,
                    score,
                    FileMatch {
                        path: entry.path.clone(),
                        is_directory: entry.is_directory,
                        indices,
                    },
                ))
            })
            .collect();
        matches.sort_by(
            |(left_rank, left_score, left), (right_rank, right_score, right)| {
                right_rank
                    .cmp(left_rank)
                    .then_with(|| right_score.cmp(left_score))
                    .then_with(|| left.path.cmp(&right.path))
            },
        );
        matches.truncate(limit.min(MAXIMUM_SEARCH_RESULTS));
        matches.into_iter().map(|(_, _, entry)| entry).collect()
    }
}

fn slash_path(path: &Path) -> Option<String> {
    path.components()
        .map(|part| part.as_os_str().to_str())
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

fn fuzzy_match(path: &str, query: &str) -> Option<(i64, Vec<usize>)> {
    let mut characters = path.char_indices().peekable();
    let mut indices = Vec::new();
    let mut score = 0i64;
    let mut previous_end = None;
    for wanted in query.chars() {
        let (offset, matched) =
            characters.find(|(_, candidate)| candidate.to_lowercase().eq(wanted.to_lowercase()))?;
        if previous_end == Some(offset) {
            score += 12;
        }
        if offset == 0 || path[..offset].ends_with(['/', '_', '-', '.']) {
            score += 8;
        }
        if offset >= path.rfind('/').map_or(0, |slash| slash + 1) {
            score += 4;
        }
        score -= (offset - previous_end.unwrap_or(0)) as i64;
        indices.push(offset);
        previous_end = Some(offset + matched.len_utf8());
    }
    score -= path.len() as i64;
    Some((score, indices))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::PermissionSettings;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!(
                "cba-file-search-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&root).unwrap();
            Self(root)
        }
        fn write(&self, path: &str, text: &str) {
            let path = self.0.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        fn source(&self, denied: Vec<PathBuf>) -> FileSearchSource {
            let binding = RepositoryBinding::new(&self.0).unwrap();
            let permissions = PermissionSettings {
                denied,
                include_temp: false,
                ..Default::default()
            }
            .resolve(&self.0, &[])
            .unwrap();
            FileSearchSource::new(binding, permissions).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn discovers_files_directories_hidden_names_and_nested_ignore_rules() {
        let fixture = Fixture::new();
        fixture.write(".gitignore", "target/\n*.log\n!important.log\n");
        fixture.write("src/Main.rs", "body is never read");
        fixture.write("src/.gitignore", "!debug.log\n");
        fixture.write("src/debug.log", "");
        fixture.write("src/other.log", "");
        fixture.write("important.log", "");
        fixture.write("target/generated.rs", "");
        fixture.write(".hidden/config", "");
        fixture.write(".git/config", "");
        let index = fixture
            .source(vec![])
            .scan(&TurnCancellation::new())
            .unwrap();
        let paths: Vec<_> = index
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert!(paths.contains(&"src/Main.rs"));
        assert!(paths.contains(&"src"));
        assert!(paths.contains(&".hidden/config"));
        assert!(paths.contains(&"important.log"));
        assert!(paths.contains(&"src/debug.log"));
        assert!(!paths.contains(&"src/other.log"));
        assert!(!paths.iter().any(|path| path.starts_with("target")));
        assert!(!paths.iter().any(|path| path.starts_with(".git/")));
        assert!(!index.truncated);
        assert!(!index.ignore_rules_incomplete);
    }

    #[test]
    fn including_ignored_paths_keeps_permissions_and_git_exclusions_without_reading_rules() {
        let fixture = Fixture::new();
        fixture.write(".gitignore", "target/\n*.log\nsecret/\n");
        fixture.write("target/build.log", "not loaded");
        fixture.write("secret/private.log", "not loaded");
        fixture.write(".git/config", "not loaded");
        let source = fixture.source(vec![fixture.0.join("secret")]);
        assert!(
            source
                .scan(&TurnCancellation::new())
                .unwrap()
                .search("build", 20)
                .is_empty()
        );
        let included = source
            .scan_with_ignored(&TurnCancellation::new(), true)
            .unwrap();
        assert_eq!(included.search("build", 20)[0].path, "target/build.log");
        assert!(
            !included
                .entries
                .iter()
                .any(|entry| entry.path.starts_with("secret") || entry.path.starts_with(".git/"))
        );
        assert!(included.skipped_entries > 0);
        assert!(!included.ignore_rules_incomplete);

        fixture.write(".gitignore", &"#".repeat(MAXIMUM_IGNORE_FILE_BYTES + 1));
        let included = source
            .scan_with_ignored(&TurnCancellation::new(), true)
            .unwrap();
        assert!(!included.ignore_rules_incomplete);
        let deep = "d/".repeat(MAXIMUM_DIRECTORY_DEPTH + 1);
        fixture.write(&format!("{deep}leaf.rs"), "");
        assert!(
            source
                .scan_with_ignored(&TurnCancellation::new(), true)
                .unwrap()
                .truncated
        );
    }

    #[test]
    fn fuzzy_matches_case_and_unicode_with_byte_indices_and_stable_ranking() {
        let fixture = Fixture::new();
        fixture.write("src/中文Main.rs", "");
        fixture.write("docs/main.rs", "");
        let index = fixture
            .source(vec![])
            .scan(&TurnCancellation::new())
            .unwrap();
        let matches = index.search("中MRS", 20);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].path, "src/中文Main.rs");
        assert_eq!(matches[0].indices, vec![4, 10, 15, 16]);
        assert_eq!(index.search("main", 1).len(), 1);
        assert!(index.search("", 20).is_empty());
        assert_eq!(index.search("main", 20), index.search("MAIN", 20));
    }

    #[test]
    fn desktop_mentions_keep_real_exact_folders_ahead_of_the_result_cap() {
        let fixture = Fixture::new();
        fixture.write("product/module/src/entry.txt", "");
        for n in 0..12 {
            fixture.write(&format!("src{n}"), "");
        }
        let index = fixture
            .source(vec![])
            .scan(&TurnCancellation::new())
            .unwrap();
        assert_eq!(index.search("src", 1)[0].path, "src0");
        let candidates = index.search_desktop_mentions("sRC", 8);
        assert_eq!(candidates.len(), 8);
        assert!(candidates[0].is_directory);
        assert_eq!(candidates[0].path, "product/module/src");
        assert!(candidates.iter().any(|entry| entry.path == "src0"));
        for query in ["PRODUCT/MODULE/SRC", "product\\Module\\SRC\\", "SRC/"] {
            let matches = index.search_desktop_mentions(query, 8);
            assert!(matches[0].is_directory);
            assert_eq!(matches[0].path, "product/module/src");
        }
    }

    #[test]
    fn permissions_filter_names_and_denied_ignore_files_are_not_read() {
        let fixture = Fixture::new();
        fixture.write(".gitignore", "*.rs");
        fixture.write("allowed.rs", "");
        fixture.write("secret/hidden.rs", "");
        let index = fixture
            .source(vec![fixture.0.join("secret"), fixture.0.join(".gitignore")])
            .scan(&TurnCancellation::new())
            .unwrap();
        assert!(index.entries.iter().any(|entry| entry.path == "allowed.rs"));
        assert!(
            !index
                .entries
                .iter()
                .any(|entry| entry.path.starts_with("secret"))
        );
        assert!(index.skipped_entries > 0);
        assert!(index.ignore_rules_incomplete);
    }

    #[test]
    fn cancellation_and_root_failure_are_explicit() {
        let fixture = Fixture::new();
        let source = fixture.source(vec![]);
        let cancellation = TurnCancellation::new();
        cancellation.cancel();
        assert!(matches!(
            source.scan(&cancellation),
            Err(FileSearchError::Cancelled)
        ));
        std::fs::remove_dir(&fixture.0).unwrap();
        assert!(matches!(
            source.scan(&TurnCancellation::new()),
            Err(FileSearchError::Repository(_))
        ));
    }

    #[test]
    fn excessive_ignore_files_and_directory_depth_are_reported() {
        let fixture = Fixture::new();
        fixture.write(".gitignore", &"#".repeat(MAXIMUM_IGNORE_FILE_BYTES + 1));
        let deep = "d/".repeat(MAXIMUM_DIRECTORY_DEPTH + 1);
        fixture.write(&format!("{deep}leaf.rs"), "");
        let index = fixture
            .source(vec![])
            .scan(&TurnCancellation::new())
            .unwrap();
        assert!(index.ignore_rules_incomplete);
        assert!(index.truncated);
        assert!(
            !index
                .entries
                .iter()
                .any(|entry| entry.path.ends_with("leaf.rs"))
        );
    }

    #[test]
    fn directory_listing_caps_visited_entries_and_temporary_path_storage() {
        let fixture = Fixture::new();
        for name in ["one.rs", "two.rs", "three.rs"] {
            fixture.write(name, "");
        }
        let source = fixture.source(vec![]);
        let (listing, truncated, visited) = source
            .repository
            .list_directory_bounded(Path::new(""), 2, 1024, &TurnCancellation::new())
            .unwrap();
        assert!(truncated);
        assert_eq!(visited, 2);
        assert_eq!(listing.entries.len(), 2);
        let (listing, truncated, visited) = source
            .repository
            .list_directory_bounded(Path::new(""), 10, 1, &TurnCancellation::new())
            .unwrap();
        assert!(truncated);
        assert_eq!(visited, 1);
        assert!(listing.entries.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn skips_links_and_control_character_paths() {
        let fixture = Fixture::new();
        fixture.write("normal.rs", "");
        fixture.write("bad\nname.rs", "");
        std::os::unix::fs::symlink(fixture.0.join("normal.rs"), fixture.0.join("alias.rs"))
            .unwrap();
        let index = fixture
            .source(vec![])
            .scan(&TurnCancellation::new())
            .unwrap();
        assert!(index.entries.iter().any(|entry| entry.path == "normal.rs"));
        assert!(
            !index
                .entries
                .iter()
                .any(|entry| entry.path == "alias.rs" || entry.path.contains('\n'))
        );
        assert_eq!(index.skipped_entries, 2);
    }
}
