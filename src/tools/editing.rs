//! Host admission and result projection for the vendored patch engine.
use super::*;
use crate::repository::{RepositoryAccess, RepositoryEditAccess};
use coding_patch::{
    AppliedPatchDelta, AppliedPatchFileChange, FileMetadata, Hunk, PatchFileSystem, TurnDiffTracker,
};
use std::io;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

const MAXIMUM_PATCH_BYTES: usize = 1024 * 1024;
const MAXIMUM_CALL_READ_BYTES: usize = 8 * 1024 * 1024;
// A Turn has no call-count limit. Stop retaining exact diff contents once its
// observed deltas exceed this budget; editing itself remains available.
const MAXIMUM_TRACKED_BYTES: usize = 16 * 1024 * 1024;
const ENVIRONMENT: &str = "workspace";

#[cfg(test)]
#[path = "editing_tests.rs"]
mod tests;

#[derive(Clone, PartialEq, Eq, Serialize)]
struct Scope {
    thread_id: String,
    session_id: String,
    turn_id: u64,
}
impl Scope {
    fn from_context(context: Option<&ToolCallContext<'_>>) -> Self {
        context.map_or_else(
            || Self {
                thread_id: "direct-library-call".into(),
                session_id: "direct-library-call".into(),
                turn_id: 0,
            },
            |context| Self {
                thread_id: context.identity.thread_id().as_str().to_owned(),
                session_id: context.identity.session_id().as_str().to_owned(),
                turn_id: context.turn_id.value(),
            },
        )
    }
}
struct Changes {
    tracker: TurnDiffTracker,
    bytes: usize,
}
impl Changes {
    fn new(root: &Path) -> Self {
        Self {
            tracker: TurnDiffTracker::with_environment_display_roots([(
                ENVIRONMENT.into(),
                root.to_path_buf(),
            )]),
            bytes: 0,
        }
    }
    fn accept(&mut self, delta: &AppliedPatchDelta, root: &Path) {
        self.bytes = self.bytes.saturating_add(
            delta
                .changes()
                .iter()
                .map(|change| {
                    256 + change.path.as_os_str().len() * 2
                        + match &change.change {
                            AppliedPatchFileChange::Add {
                                content,
                                overwritten_content,
                            } => {
                                content.len() + overwritten_content.as_ref().map_or(0, String::len)
                            }
                            AppliedPatchFileChange::Delete { content } => content.len(),
                            AppliedPatchFileChange::Update {
                                old_content,
                                new_content,
                                overwritten_move_content,
                                ..
                            } => {
                                old_content.len()
                                    + new_content.len()
                                    + overwritten_move_content.as_ref().map_or(0, String::len)
                            }
                        }
                })
                .sum::<usize>(),
        );
        if self.bytes > MAXIMUM_TRACKED_BYTES {
            *self = Self::new(root);
            self.tracker.invalidate();
        } else {
            self.tracker.track_delta(ENVIRONMENT, delta);
        }
    }
}
struct CurrentTurn {
    scope: Scope,
    changes: Arc<Mutex<Changes>>,
}

#[derive(Clone)]
pub(super) struct EditingTools {
    repository: RepositoryAccess,
    approved_cwd: Option<PathBuf>,
    current: Arc<Mutex<Option<CurrentTurn>>>,
}
impl EditingTools {
    pub(super) fn with_repository(
        &self,
        repository: RepositoryAccess,
        approved_cwd: Option<PathBuf>,
    ) -> Self {
        Self {
            repository,
            approved_cwd,
            current: self.current.clone(),
        }
    }

    pub fn new(repository: RepositoryAccess) -> Self {
        Self {
            repository,
            approved_cwd: None,
            current: Arc::new(Mutex::new(None)),
        }
    }
    pub fn prepare(
        &self,
        name: &str,
        arguments: &str,
        context: Option<&ToolCallContext<'_>>,
    ) -> Option<ToolJob> {
        if !matches!(name, "apply_patch" | "get_turn_diff") {
            return None;
        }
        let scope = Scope::from_context(context);
        let changes = {
            let mut current = self
                .current
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if current.as_ref().is_none_or(|value| value.scope != scope) {
                *current = Some(CurrentTurn {
                    scope: scope.clone(),
                    changes: Arc::new(Mutex::new(Changes::new(self.repository.root()))),
                });
            }
            current.as_ref().unwrap().changes.clone()
        };
        let repository = self.repository.clone();
        let approved_cwd = self.approved_cwd.clone();
        let arguments = arguments.to_owned();
        let apply = name == "apply_patch";
        Some(Box::new(move |cancellation| {
            if cancellation.is_cancelled() {
                return cancelled();
            }
            if apply {
                apply_patch(
                    repository,
                    approved_cwd,
                    changes,
                    scope,
                    &arguments,
                    cancellation,
                )
            } else {
                let value: Value = match parse_arguments(&arguments) {
                    Ok(value) => value,
                    Err(error) => return error,
                };
                if value.as_object().is_none_or(|object| !object.is_empty()) {
                    return failure("InvalidArguments", "get_turn_diff accepts an empty object");
                }
                let changes = changes
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                bounded_result(
                    json!({ "operation":"get_turn_diff", "scope":scope,
                    "diff":changes.tracker.get_unified_diff().or_else(|| changes.tracker.is_valid().then(String::new)),
                    "exact":changes.tracker.is_valid(), "truncated":false }),
                    false,
                )
            }
        }))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PatchArguments {
    pub(super) patch: String,
    #[serde(default, deserialize_with = "deserialize_tool_cwd")]
    pub(super) cwd: Option<PathBuf>,
}

pub(super) fn specifications() -> Vec<ToolSpec> {
    vec![
        ToolSpec::new(
            "apply_patch",
            "Apply a standard *** Begin Patch / *** End Patch patch to repository UTF-8 text files. Supports Add File, Update File, Delete File and Update with Move to, including multiple files per call. Every Add File content line, including blank lines, must start with +. Same-file aliases and case-only moves update the original file without deleting it or changing its name. All file contents and operations are preflighted before any write. A move can overwrite an existing target and can partially fail after writing the target. Context matching follows the patch format; reread on conflict. Paths must be relative to this call's cwd, which defaults to the session workspace. Files and patch input are limited to 1 MiB. Results report actual changes and partial failures; failure or cancellation does not undo edits. Turn diff excludes shell and external changes.",
            json!({"type":"object","properties":{"cwd":tool_cwd_schema(),"patch":{"type":"string","description":"Complete apply_patch text, including Begin Patch and End Patch markers."}},"required":["patch"],"additionalProperties":false}),
        ),
        ToolSpec::new(
            "get_turn_diff",
            "Read the current Turn's cumulative net diff from confirmed apply_patch changes. It excludes shell, formatters and external edits, and is not the repository's Git diff. exact=false means no reliable complete diff is available; truncated=true means the displayed result is partial.",
            json!({"type":"object","properties":{},"additionalProperties":false}),
        ),
    ]
}

/// Pure input validation shared by approval preflight and the editing worker.
pub(super) fn validate_patch_arguments(
    arguments: &str,
) -> Result<(PatchArguments, Vec<Hunk>), ToolResult> {
    let args: PatchArguments = match parse_arguments(arguments) {
        Ok(args) => args,
        Err(error) => return Err(error),
    };
    if args.patch.len() > MAXIMUM_PATCH_BYTES {
        return Err(failure("PatchTooLarge", "patch input exceeds 1 MiB"));
    }
    let parsed = match coding_patch::parse_patch(&args.patch) {
        Ok(parsed) => parsed,
        Err(error) => {
            return Err(failure(
                "InvalidPatch",
                &truncate_utf8(&error.to_string(), 1024),
            ));
        }
    };
    if parsed.hunks.is_empty() || parsed.workdir.is_some() || parsed.environment_id.is_some() {
        return Err(failure(
            "InvalidPatch",
            "patch must contain local repository file operations without environment or cwd overrides",
        ));
    }
    Ok((args, parsed.hunks))
}

fn apply_patch(
    repository: RepositoryAccess,
    approved_cwd: Option<PathBuf>,
    changes: Arc<Mutex<Changes>>,
    scope: Scope,
    arguments: &str,
    cancellation: TurnCancellation,
) -> ToolResult {
    let (args, hunks) = match validate_patch_arguments(arguments) {
        Ok(parsed) => parsed,
        Err(error) => return error,
    };
    let repository = match repository.for_tool_cwd(args.cwd.as_deref()) {
        Ok(repository) => repository,
        Err(error) => return repository_failure(error),
    };
    if approved_cwd
        .as_deref()
        .is_some_and(|cwd| cwd != repository.root())
    {
        return failure(
            "TargetChanged",
            "the explicit patch directory changed before execution",
        );
    }
    let session_root = repository.permissions().workspace();
    let access = match RepositoryEditAccess::new(repository.clone()) {
        Ok(access) => access,
        Err(error) => return repository_failure(error),
    };
    for hunk in &hunks {
        if let Err(error) = access.validate_write(hunk.path()) {
            return repository_failure(error);
        }
        if let Hunk::UpdateFile {
            move_path: Some(destination),
            ..
        } = hunk
        {
            if let Err(error) = access.validate_write(destination) {
                return repository_failure(error);
            }
        }
    }
    if cancellation.is_cancelled() {
        return cancelled();
    }
    let fs = ControlledFileSystem {
        access,
        rewind_scope: scope.clone(),
        root: repository.root().to_owned(),
        cancellation,
        last_error: Mutex::new(None),
        write_attempted: AtomicBool::new(false),
        read_bytes: AtomicUsize::new(0),
    };
    // If the worker panics or is unwound after starting application, a usable
    // exact cumulative diff must not survive without an accepted result.
    let mut attempt = Attempt {
        changes: changes.clone(),
        resolved: false,
    };
    let (delta, error) = match coding_patch::apply_hunks(&hunks, repository.root(), &fs) {
        Ok(applied) => (applied, None),
        Err(failed) => {
            let (cause, applied) = failed.into_parts();
            let captured = fs
                .last_error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .take();
            let (code, message) = captured
                .unwrap_or_else(|| ("PatchConflict", truncate_utf8(&cause.to_string(), 1024)));
            (applied, Some(json!({"code":code,"message":message})))
        }
    };
    let mut single = TurnDiffTracker::with_environment_display_roots([(
        ENVIRONMENT.into(),
        session_root.to_owned(),
    )]);
    single.track_delta(ENVIRONMENT, &delta);
    let paths: Vec<_> = delta
        .changes()
        .iter()
        .flat_map(|change| {
            let destination = match &change.change {
                AppliedPatchFileChange::Update { move_path, .. } => move_path.as_deref(),
                _ => None,
            };
            std::iter::once(change.path.as_path()).chain(destination)
        })
        .map(|path| slash_path(path.strip_prefix(session_root).unwrap_or(path)))
        .collect();
    let mut state = changes
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    state.accept(&delta, session_root);
    let mut result = json!({"operation":"apply_patch", "scope":scope,
        "status":if error.is_some() { "failed" } else { "applied" },
        "paths":paths, "changed_count":delta.changes().len(),
        "write_attempted":fs.write_attempted.load(Ordering::Relaxed),
        "exact":delta.is_exact(), "diff":single.get_unified_diff().unwrap_or_default(),
        "turn_diff":state.tracker.get_unified_diff().or_else(|| state.tracker.is_valid().then(String::new)),
        "turn_diff_exact":state.tracker.is_valid(), "truncated":false, "error":error});
    if args.cwd.is_some() {
        result["cwd"] = json!(repository.root().display().to_string());
    }
    drop(state);
    attempt.resolved = true;
    bounded_result(result, error.is_some())
}

struct Attempt {
    changes: Arc<Mutex<Changes>>,
    resolved: bool,
}
impl Drop for Attempt {
    fn drop(&mut self) {
        if !self.resolved {
            self.changes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .tracker
                .invalidate();
        }
    }
}

struct ControlledFileSystem {
    rewind_scope: Scope,
    access: RepositoryEditAccess,
    root: PathBuf,
    cancellation: TurnCancellation,
    last_error: Mutex<Option<(&'static str, String)>>,
    write_attempted: AtomicBool,
    read_bytes: AtomicUsize,
}
impl ControlledFileSystem {
    fn relative<'a>(&self, path: &'a Path) -> io::Result<&'a Path> {
        if self.cancellation.is_cancelled() {
            *self
                .last_error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some((
                "ToolExecutionCancelled",
                "patch stopped after cancellation; prior changes are preserved".into(),
            ));
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "patch cancelled",
            ));
        }
        // Add may tolerate an unavailable old-content read. Once the host read
        // budget is exhausted, do not let that fallback perform a new write.
        if self.read_bytes.load(Ordering::Relaxed) > MAXIMUM_CALL_READ_BYTES {
            return Err(io::Error::other("patch source-read budget exceeded"));
        }
        path.strip_prefix(&self.root)
            .map_err(|_| io::Error::new(io::ErrorKind::PermissionDenied, "path escapes repository"))
    }
    fn capture<T>(&self, result: Result<T, RepositoryError>) -> io::Result<T> {
        match result {
            Ok(value) => Ok(value),
            Err(error) => {
                let (code, kind) = match error {
                    RepositoryError::AccessDenied => {
                        ("AccessDenied", io::ErrorKind::PermissionDenied)
                    }
                    RepositoryError::AbsolutePathNotAllowed
                    | RepositoryError::ParentTraversalNotAllowed
                    | RepositoryError::PathEscapesRepository => {
                        ("PathEscapesRepository", io::ErrorKind::PermissionDenied)
                    }
                    RepositoryError::NotFound | RepositoryError::RootNotFound => {
                        ("NotFound", io::ErrorKind::NotFound)
                    }
                    RepositoryError::NotAFile | RepositoryError::RootNotDirectory => {
                        ("NotAFile", io::ErrorKind::InvalidInput)
                    }
                    RepositoryError::FileTooLarge => ("FileTooLarge", io::ErrorKind::InvalidData),
                    RepositoryError::BinaryFile => ("BinaryFile", io::ErrorKind::InvalidData),
                    RepositoryError::Io(io::ErrorKind::Unsupported) => {
                        ("UnsupportedWriteObject", io::ErrorKind::Unsupported)
                    }
                    RepositoryError::Io(kind) => ("Io", kind),
                };
                *self
                    .last_error
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some((code, "controlled repository operation failed".into()));
                Err(io::Error::new(kind, code))
            }
        }
    }
}
impl PatchFileSystem for ControlledFileSystem {
    fn preflight_write(
        &self,
        path: &Path,
        contents: &[u8],
        _follow_symlinks: bool,
    ) -> io::Result<()> {
        let path = self.relative(path)?;
        if contents.len() > MAXIMUM_FILE_BYTES as usize {
            return self.capture(Err(RepositoryError::FileTooLarge));
        }
        if contents.contains(&0) || std::str::from_utf8(contents).is_err() {
            return self.capture(Err(RepositoryError::BinaryFile));
        }
        let resolved = self.capture(self.access.validate_write(path))?;
        match std::fs::metadata(&resolved) {
            Ok(metadata) if !metadata.is_file() => self.capture(Err(RepositoryError::NotAFile)),
            Ok(_) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }
    fn preflight_remove(&self, path: &Path, _follow_symlinks: bool) -> io::Result<()> {
        let path = self.relative(path)?;
        self.capture(self.access.preflight_remove(path))
    }
    fn paths_same_file(
        &self,
        source: &Path,
        destination: &Path,
        _follow_symlinks: bool,
    ) -> io::Result<bool> {
        let source = self.relative(source)?;
        let destination = self.relative(destination)?;
        self.capture(self.access.paths_same_file(source, destination))
    }
    fn validate_move(
        &self,
        source: &Path,
        destination: &Path,
        _follow_symlinks: bool,
    ) -> io::Result<()> {
        let source = self.relative(source)?;
        let destination = self.relative(destination)?;
        self.capture(self.access.validate_write(source))?;
        self.capture(self.access.validate_write(destination))?;
        Ok(())
    }

    fn read_file_text(&self, path: &Path, _follow_symlinks: bool) -> io::Result<String> {
        let path = self.relative(path)?;
        let file = self.capture(self.access.read_text(path, MAXIMUM_FILE_BYTES))?;
        let bytes = self
            .read_bytes
            .fetch_add(file.text().len(), Ordering::Relaxed);
        if bytes.saturating_add(file.text().len()) > MAXIMUM_CALL_READ_BYTES {
            *self.last_error.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Some(("PatchReadBudgetExceeded", "patch preflight stopped at its 8 MiB cumulative source-read budget; no files were written".into()));
            return Err(io::Error::other("patch source-read budget exceeded"));
        }
        Ok(file.text().to_owned())
    }
    fn write_file(&self, path: &Path, contents: Vec<u8>, _follow_symlinks: bool) -> io::Result<()> {
        let path = self.relative(path)?;
        crate::rewind::before_edit(
            &self.rewind_scope.thread_id,
            &self.rewind_scope.session_id,
            self.rewind_scope.turn_id,
            &self.root.join(path),
        )?;
        self.write_attempted.store(true, Ordering::Relaxed);
        let result = self.capture(self.access.write(path, &contents));
        if result.is_ok() {
            *self
                .last_error
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = None;
        }
        result
    }
    fn create_directory(
        &self,
        path: &Path,
        _recursive: bool,
        _follow_symlinks: bool,
    ) -> io::Result<()> {
        let path = self.relative(path)?;
        self.capture(self.access.create_directory(path))
    }
    fn get_metadata(&self, path: &Path, _follow_symlinks: bool) -> io::Result<FileMetadata> {
        let path = self.relative(path)?;
        let metadata = match self.access.metadata(path) {
            Err(RepositoryError::NotFound) => return Err(io::Error::from(io::ErrorKind::NotFound)),
            value => self.capture(value)?,
        };
        Ok(FileMetadata {
            is_file: metadata.is_file(),
            is_directory: metadata.is_dir(),
            is_symlink: metadata.is_symlink(),
        })
    }
    fn remove(&self, path: &Path, _follow_symlinks: bool) -> io::Result<()> {
        let path = self.relative(path)?;
        crate::rewind::before_edit(
            &self.rewind_scope.thread_id,
            &self.rewind_scope.session_id,
            self.rewind_scope.turn_id,
            &self.root.join(path),
        )?;
        self.write_attempted.store(true, Ordering::Relaxed);
        self.capture(self.access.remove_file(path))
    }
}

/// Project one paired apply_patch Output into model text without changing the
/// original review receipt. An old compacted slice may not be valid JSON and
/// must not reintroduce unlabelled fragments of its former diff.
pub(crate) fn patch_model_receipt(output: &crate::FunctionCallOutput) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    let raw = output.content();
    if output.is_historical_excerpt() {
        return Cow::Owned(
            json!({
                "operation": "apply_patch",
                "status": if output.is_error() { "failed" } else { "result_unavailable" },
                "receipt": "historical excerpt cannot establish exact paths or edit status",
                "exact": false,
            })
            .to_string(),
        );
    }
    let Ok(Value::Object(mut receipt)) = serde_json::from_str(raw) else {
        // Preserve other failures, including the durable unknown-result message.
        return Cow::Borrowed(raw);
    };
    if receipt.get("operation").and_then(Value::as_str) != Some("apply_patch") {
        // Approval, argument and admission failures already carry their own
        // codes and were not produced by the patch engine.
        return Cow::Borrowed(raw);
    }
    let diff = receipt.remove("diff");
    if diff.is_none() {
        return Cow::Borrowed(raw);
    }
    receipt.remove("turn_diff");
    let changed = receipt.get("changed_count").and_then(Value::as_u64);
    let exact = receipt.get("exact").and_then(Value::as_bool) == Some(true);
    let truncated = receipt.get("truncated").and_then(Value::as_bool) == Some(true);
    let net_change = match (exact, diff.as_ref().and_then(Value::as_str)) {
        (true, Some(text)) if !text.is_empty() => "changed",
        (true, Some(_)) if !truncated || changed == Some(0) => "none",
        _ => "unknown",
    };
    receipt.insert("net_change".into(), json!(net_change));
    if output.is_error() && changed.is_some_and(|count| count > 0) {
        receipt.insert("partial".into(), json!(true));
    }
    Cow::Owned(bounded_result(Value::Object(receipt), output.is_error()).content)
}

fn bounded_result(mut value: Value, is_error: bool) -> ToolResult {
    loop {
        let content = value.to_string();
        if content.len() <= MAXIMUM_OUTPUT_BYTES {
            return if is_error {
                ToolResult::failure(content)
            } else {
                ToolResult::success(content)
            };
        }
        value["truncated"] = json!(true);
        let mut changed = false;
        for field in ["diff", "turn_diff"] {
            if let Some(text) = value[field].as_str()
                && !text.is_empty()
            {
                value[field] = json!(truncate_utf8(text, text.len() / 2));
                changed = true;
            }
        }
        if !changed {
            if let Some(paths) = value["paths"].as_array_mut()
                && !paths.is_empty()
            {
                paths.pop();
            } else if value
                .as_object_mut()
                .and_then(|value| value.remove("cwd"))
                .is_none()
            {
                return failure(
                    "OutputTooLarge",
                    "patch result metadata exceeds output limit; execution may have changed files",
                );
            }
        }
    }
}
