// Copyright 2025 OpenAI. Licensed under Apache-2.0.
// Modified for CodebaseAgent: synchronous injected I/O and std paths; see UPSTREAM.md.
mod file_update;
mod parser;
mod seek_sequence;
mod streaming_parser;
mod text_file;
mod turn_diff_tracker;
use anyhow::Context;
use file_update::{AppliedPatch, derive_new_contents_from_chunks};
pub use file_update::{
    ApplyPatchFileUpdate, unified_diff_from_chunks, unified_diff_from_chunks_with_context,
};
use parser::ParseError::*;
pub use parser::{Hunk, ParseError, UpdateFileChunk, parse_patch};
use std::io;
use std::path::{Path, PathBuf};
pub use streaming_parser::StreamingPatchParser;
use thiserror::Error;
pub use turn_diff_tracker::TurnDiffTracker;

/// All I/O is supplied by the host. Implementations must check authorization at
/// each operation and enforce their own path/handle, size, cancellation and write contracts.
pub trait PatchFileSystem: Send + Sync {
    fn read_file_text(&self, path: &Path, follow_symlinks: bool) -> io::Result<String>;
    fn write_file(&self, path: &Path, contents: Vec<u8>, follow_symlinks: bool) -> io::Result<()>;
    fn create_directory(
        &self,
        path: &Path,
        recursive: bool,
        follow_symlinks: bool,
    ) -> io::Result<()>;
    fn get_metadata(&self, path: &Path, follow_symlinks: bool) -> io::Result<FileMetadata>;
    fn remove(&self, path: &Path, follow_symlinks: bool) -> io::Result<()>;
}
#[derive(Clone, Copy, Debug)]
pub struct FileMetadata {
    pub is_file: bool,
    pub is_directory: bool,
    pub is_symlink: bool,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct ApplyPatchOptions {
    pub follow_symlinks: bool,
}
/// Parse and apply through the host filesystem. Multi-file application is sequential.
pub fn apply_patch(
    patch: &str,
    cwd: &Path,
    fs: &dyn PatchFileSystem,
) -> Result<AppliedPatchDelta, ApplyPatchFailure> {
    let args = parse_patch(patch).map_err(|e| ApplyPatchFailure::without_delta(e.into()))?;
    apply_hunks(&args.hunks, cwd, fs)
}
pub fn apply_hunks(
    hunks: &[Hunk],
    cwd: &Path,
    fs: &dyn PatchFileSystem,
) -> Result<AppliedPatchDelta, ApplyPatchFailure> {
    apply_hunks_to_writer(hunks, cwd, &mut io::sink(), &mut io::sink(), fs)
}
#[derive(Debug, Error, PartialEq)]
pub enum ApplyPatchError {
    #[error(transparent)]
    ParseError(#[from] ParseError),
    #[error(transparent)]
    IoError(#[from] IoError),
    /// Error that occurs while computing replacements when applying patch chunks
    #[error("{0}")]
    ComputeReplacements(String),
    /// A raw patch body was provided without an explicit `apply_patch` invocation.
    #[error(
        "patch detected without explicit call to apply_patch. Rerun as [\"apply_patch\", \"<patch>\"]"
    )]
    ImplicitInvocation,
}

impl From<std::io::Error> for ApplyPatchError {
    fn from(err: std::io::Error) -> Self {
        ApplyPatchError::IoError(IoError {
            context: "I/O error".to_string(),
            source: err,
        })
    }
}

impl From<&std::io::Error> for ApplyPatchError {
    fn from(err: &std::io::Error) -> Self {
        ApplyPatchError::IoError(IoError {
            context: "I/O error".to_string(),
            source: match err.raw_os_error() {
                Some(code) => std::io::Error::from_raw_os_error(code),
                None => std::io::Error::new(err.kind(), err.to_string()),
            },
        })
    }
}

#[derive(Debug, Error)]
#[error("{context}: {source}")]
pub struct IoError {
    context: String,
    #[source]
    source: std::io::Error,
}

impl IoError {
    pub fn io_error(&self) -> &io::Error {
        &self.source
    }
}

impl ApplyPatchError {
    pub fn io_error(&self) -> Option<&io::Error> {
        match self {
            Self::IoError(error) => Some(error.io_error()),
            _ => None,
        }
    }
}

impl PartialEq for IoError {
    fn eq(&self, other: &Self) -> bool {
        self.context == other.context && self.source.to_string() == other.source.to_string()
    }
}

/// Both the raw PATCH argument to `apply_patch` as well as the PATCH argument
/// parsed into hunks.
#[derive(Debug, PartialEq)]
pub struct ApplyPatchArgs {
    pub patch: String,
    pub hunks: Vec<Hunk>,
    pub workdir: Option<String>,
    pub environment_id: Option<String>,
}

/// Textual file changes that were actually committed while applying a patch.
#[derive(Clone, Debug, PartialEq)]
pub struct AppliedPatchDelta {
    changes: Vec<AppliedPatchChange>,
    exact: bool,
}

impl AppliedPatchDelta {
    fn new(changes: Vec<AppliedPatchChange>, exact: bool) -> Self {
        Self { changes, exact }
    }

    fn empty() -> Self {
        Self::new(Vec::new(), /*exact*/ true)
    }

    pub fn changes(&self) -> &[AppliedPatchChange] {
        &self.changes
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }

    pub fn is_exact(&self) -> bool {
        self.exact
    }

    /// Appends a later committed prefix while preserving the aggregate exactness.
    pub fn append(&mut self, other: Self) {
        self.changes.extend(other.changes);
        self.exact &= other.exact;
    }
}

impl Default for AppliedPatchDelta {
    fn default() -> Self {
        Self::empty()
    }
}

/// A committed file change, preserved in the order it was applied.
#[derive(Clone, Debug, PartialEq)]
pub struct AppliedPatchChange {
    pub path: PathBuf,
    pub change: AppliedPatchFileChange,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AppliedPatchFileChange {
    Add {
        content: String,
        overwritten_content: Option<String>,
    },
    Delete {
        content: String,
    },
    Update {
        move_path: Option<PathBuf>,
        old_content: String,
        overwritten_move_content: Option<String>,
        new_content: String,
    },
}

/// A failed patch application together with the textual mutations that were
/// definitely committed before the failure was observed.
#[derive(Debug, Error)]
#[error("{error}")]
pub struct ApplyPatchFailure {
    #[source]
    error: ApplyPatchError,
    delta: AppliedPatchDelta,
}

impl ApplyPatchFailure {
    fn new(error: ApplyPatchError, delta: AppliedPatchDelta) -> Self {
        Self { error, delta }
    }

    fn without_delta(error: ApplyPatchError) -> Self {
        Self::new(error, AppliedPatchDelta::empty())
    }

    pub fn delta(&self) -> &AppliedPatchDelta {
        &self.delta
    }

    pub fn into_parts(self) -> (ApplyPatchError, AppliedPatchDelta) {
        (self.error, self.delta)
    }
}

/// Applies the patch and prints the result to stdout/stderr.
pub fn apply_patch_to_writer(
    patch: &str,
    cwd: &Path,
    stdout: &mut impl std::io::Write,
    stderr: &mut impl std::io::Write,
    fs: &dyn PatchFileSystem,
) -> Result<AppliedPatchDelta, ApplyPatchFailure> {
    apply_patch_with_options(patch, ApplyPatchOptions::default(), cwd, stdout, stderr, fs)
}

/// Applies the patch using the selected options and prints the result
/// to stdout/stderr.
pub fn apply_patch_with_options(
    patch: &str,
    options: ApplyPatchOptions,
    cwd: &Path,
    stdout: &mut impl std::io::Write,
    stderr: &mut impl std::io::Write,
    fs: &dyn PatchFileSystem,
) -> Result<AppliedPatchDelta, ApplyPatchFailure> {
    let hunks = match parse_patch(patch) {
        Ok(source) => source.hunks,
        Err(e) => {
            match &e {
                InvalidPatchError(message) => {
                    writeln!(stderr, "Invalid patch: {message}")
                        .map_err(ApplyPatchError::from)
                        .map_err(ApplyPatchFailure::without_delta)?;
                }
                InvalidHunkError {
                    message,
                    line_number,
                } => {
                    writeln!(
                        stderr,
                        "Invalid patch hunk on line {line_number}: {message}"
                    )
                    .map_err(ApplyPatchError::from)
                    .map_err(ApplyPatchFailure::without_delta)?;
                }
            }
            return Err(ApplyPatchFailure::without_delta(
                ApplyPatchError::ParseError(e),
            ));
        }
    };

    apply_hunks_with_options(&hunks, options, cwd, stdout, stderr, fs)
}

/// Applies hunks and continues to update stdout/stderr
pub fn apply_hunks_to_writer(
    hunks: &[Hunk],
    cwd: &Path,
    stdout: &mut impl std::io::Write,
    stderr: &mut impl std::io::Write,
    fs: &dyn PatchFileSystem,
) -> Result<AppliedPatchDelta, ApplyPatchFailure> {
    apply_hunks_with_options(hunks, ApplyPatchOptions::default(), cwd, stdout, stderr, fs)
}

/// Applies hunks using the selected file-update mode and continues to update
/// stdout/stderr.
fn apply_hunks_with_options(
    hunks: &[Hunk],
    options: ApplyPatchOptions,
    cwd: &Path,
    stdout: &mut impl std::io::Write,
    stderr: &mut impl std::io::Write,
    fs: &dyn PatchFileSystem,
) -> Result<AppliedPatchDelta, ApplyPatchFailure> {
    let mut delta = AppliedPatchDelta::empty();
    match apply_hunks_to_files(hunks, options, cwd, fs, &mut delta) {
        Ok(affected_paths) => {
            print_summary(&affected_paths, stdout).map_err(|error| {
                ApplyPatchFailure::new(ApplyPatchError::from(error), delta.clone())
            })?;
            Ok(delta)
        }
        Err(error) => {
            let msg = error.to_string();
            writeln!(stderr, "{msg}").map_err(|error| {
                ApplyPatchFailure::new(ApplyPatchError::from(error), delta.clone())
            })?;
            let error = if let Some(io) = error.downcast_ref::<std::io::Error>() {
                ApplyPatchError::from(io)
            } else if error.is::<ApplyPatchError>() {
                // Preserve typed matching failures for host result classification.
                error.downcast::<ApplyPatchError>().expect("type checked")
            } else {
                ApplyPatchError::IoError(IoError {
                    context: msg,
                    source: std::io::Error::other(error),
                })
            };
            Err(ApplyPatchFailure::new(error, delta))
        }
    }
}

/// Applies each parsed patch hunk to the filesystem.
/// Returns an error if any of the changes could not be applied.
/// Tracks file paths affected by applying a patch, preserving the path spelling
/// from the patch for user-facing summaries.
pub struct AffectedPaths {
    pub added: Vec<PathBuf>,
    pub modified: Vec<PathBuf>,
    pub deleted: Vec<PathBuf>,
}

/// Apply the hunks to the filesystem, returning which files were added, modified, or deleted.
/// Returns an error if the patch could not be applied.
fn apply_hunks_to_files(
    hunks: &[Hunk],
    options: ApplyPatchOptions,
    cwd: &Path,
    fs: &dyn PatchFileSystem,
    delta: &mut AppliedPatchDelta,
) -> anyhow::Result<AffectedPaths> {
    let ApplyPatchOptions { follow_symlinks } = options;
    if hunks.is_empty() {
        anyhow::bail!("No files were modified.");
    }

    let mut added: Vec<PathBuf> = Vec::new();
    let mut modified: Vec<PathBuf> = Vec::new();
    let mut deleted: Vec<PathBuf> = Vec::new();
    // A failed write can still have modified the target before surfacing an
    // error (for example by truncating before ENOSPC), so the accumulated
    // delta is no longer exact when a write fails.
    macro_rules! try_write {
        ($result:expr) => {
            match $result {
                Ok(value) => value,
                Err(error) => {
                    delta.exact = false;
                    return Err(anyhow::Error::from(error));
                }
            }
        };
    }

    for hunk in hunks {
        let affected_path = hunk.path().to_path_buf();
        let path_uri = hunk.resolve_path(cwd)?;
        match hunk {
            Hunk::AddFile { contents, .. } => {
                let overwritten_content = read_optional_file_text_for_delta(
                    &path_uri,
                    fs,
                    follow_symlinks,
                    &mut delta.exact,
                );
                try_write!(write_file_with_missing_parent_retry(
                    fs,
                    &path_uri,
                    contents.clone().into_bytes(),
                    follow_symlinks,
                ));
                delta.changes.push(AppliedPatchChange {
                    path: path_uri,
                    change: AppliedPatchFileChange::Add {
                        content: contents.clone(),
                        overwritten_content,
                    },
                });
                added.push(affected_path);
            }
            Hunk::DeleteFile { .. } => {
                note_existing_path_delta_support(&path_uri, fs, follow_symlinks, &mut delta.exact);
                let deleted_content = fs.read_file_text(&path_uri, follow_symlinks).ok();
                if deleted_content.is_none() {
                    delta.exact = false;
                }
                ensure_not_directory(&path_uri, fs, follow_symlinks)
                    .with_context(|| format!("Failed to delete file {}", path_uri.display()))?;
                if let Err(error) = fs
                    .remove(&path_uri, follow_symlinks)
                    .with_context(|| format!("Failed to delete file {}", path_uri.display()))
                {
                    delta.exact &= remove_failure_was_side_effect_free(
                        &path_uri,
                        deleted_content.as_deref(),
                        fs,
                        follow_symlinks,
                    );
                    return Err(error);
                }
                if let Some(content) = deleted_content {
                    delta.changes.push(AppliedPatchChange {
                        path: path_uri,
                        change: AppliedPatchFileChange::Delete { content },
                    });
                }
                deleted.push(affected_path);
            }
            Hunk::UpdateFile {
                move_path, chunks, ..
            } => {
                note_existing_path_delta_support(&path_uri, fs, follow_symlinks, &mut delta.exact);
                let AppliedPatch {
                    original_contents,
                    new_contents,
                } = derive_new_contents_from_chunks(&path_uri, chunks, fs, follow_symlinks)?;
                if let Some(dest) = move_path {
                    let dest_uri = cwd.join(dest);
                    let overwritten_move_content = read_optional_file_text_for_delta(
                        &dest_uri,
                        fs,
                        follow_symlinks,
                        &mut delta.exact,
                    );
                    try_write!(write_file_with_missing_parent_retry(
                        fs,
                        &dest_uri,
                        new_contents.clone().into_bytes(),
                        follow_symlinks,
                    ));
                    let dest_write_change_index = delta.changes.len();
                    delta.changes.push(AppliedPatchChange {
                        path: dest_uri.clone(),
                        change: AppliedPatchFileChange::Add {
                            content: new_contents.clone(),
                            overwritten_content: overwritten_move_content.clone(),
                        },
                    });
                    ensure_not_directory(&path_uri, fs, follow_symlinks).with_context(|| {
                        format!("Failed to remove original {}", path_uri.display())
                    })?;
                    if let Err(error) = fs.remove(&path_uri, follow_symlinks).with_context(|| {
                        format!("Failed to remove original {}", path_uri.display())
                    }) {
                        delta.exact &= remove_failure_was_side_effect_free(
                            &path_uri,
                            Some(&original_contents),
                            fs,
                            follow_symlinks,
                        );
                        return Err(error);
                    }
                    delta.changes[dest_write_change_index] = AppliedPatchChange {
                        path: path_uri,
                        change: AppliedPatchFileChange::Update {
                            move_path: Some(dest_uri),
                            old_content: original_contents,
                            overwritten_move_content,
                            new_content: new_contents,
                        },
                    };
                    modified.push(affected_path);
                } else {
                    try_write!(
                        fs.write_file(
                            &path_uri,
                            new_contents.clone().into_bytes(),
                            follow_symlinks,
                        )
                        .with_context(|| format!("Failed to write file {}", path_uri.display()))
                    );
                    delta.changes.push(AppliedPatchChange {
                        path: path_uri,
                        change: AppliedPatchFileChange::Update {
                            move_path: None,
                            old_content: original_contents,
                            overwritten_move_content: None,
                            new_content: new_contents,
                        },
                    });
                    modified.push(affected_path);
                }
            }
        }
    }
    Ok(AffectedPaths {
        added,
        modified,
        deleted,
    })
}

fn ensure_not_directory(
    path: &Path,
    fs: &dyn PatchFileSystem,
    follow_symlinks: bool,
) -> io::Result<()> {
    let metadata = fs.get_metadata(path, follow_symlinks)?;
    if metadata.is_directory {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "path is a directory",
        ));
    }
    Ok(())
}

fn remove_failure_was_side_effect_free(
    path: &Path,
    expected_content: Option<&str>,
    fs: &dyn PatchFileSystem,
    follow_symlinks: bool,
) -> bool {
    match expected_content {
        Some(expected_content) => fs
            .read_file_text(path, follow_symlinks)
            .is_ok_and(|content| content == expected_content),
        None => false,
    }
}

fn read_optional_file_text_for_delta(
    path: &Path,
    fs: &dyn PatchFileSystem,
    follow_symlinks: bool,
    exact: &mut bool,
) -> Option<String> {
    note_existing_path_delta_support(path, fs, follow_symlinks, exact);
    match fs.read_file_text(path, follow_symlinks) {
        Ok(content) => Some(content),
        Err(source) if source.kind() == io::ErrorKind::NotFound => None,
        Err(_) => {
            *exact = false;
            None
        }
    }
}

fn note_existing_path_delta_support(
    path: &Path,
    fs: &dyn PatchFileSystem,
    follow_symlinks: bool,
    exact: &mut bool,
) {
    match fs.get_metadata(path, follow_symlinks) {
        Ok(metadata) if metadata.is_file && !metadata.is_symlink => {}
        Ok(_) => *exact = false,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {}
        Err(_) => *exact = false,
    }
}

fn write_file_with_missing_parent_retry(
    fs: &dyn PatchFileSystem,
    path: &Path,
    contents: Vec<u8>,
    follow_symlinks: bool,
) -> anyhow::Result<()> {
    match fs.write_file(path, contents.clone(), follow_symlinks) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = path.parent() {
                fs.create_directory(parent, true, follow_symlinks)
                    .with_context(|| {
                        format!("Failed to create parent directories for {}", path.display())
                    })?;
            }
            fs.write_file(path, contents, follow_symlinks)
                .with_context(|| format!("Failed to write file {}", path.display()))?;
            Ok(())
        }
        Err(err) => Err(err).with_context(|| format!("Failed to write file {}", path.display())),
    }
}

/// Print the summary of changes in git-style format.
/// Write a summary of changes to the given writer.
pub fn print_summary(
    affected: &AffectedPaths,
    out: &mut impl std::io::Write,
) -> std::io::Result<()> {
    writeln!(out, "Success. Updated the following files:")?;
    for path in &affected.added {
        writeln!(out, "A {}", path.display())?;
    }
    for path in &affected.modified {
        writeln!(out, "M {}", path.display())?;
    }
    for path in &affected.deleted {
        writeln!(out, "D {}", path.display())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
