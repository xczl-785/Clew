//! Explicit, local Git isolation. Git owns trees/merges; Clew owns only marked
//! directories and branches. The user's index, HEAD and stash are never written.
use crate::local_data_root::LocalDataRoot;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

type Result<T> = std::result::Result<T, String>;
const MARKER: &str = "clew-managed-worktree-v1";

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedWorktree {
    marker: String,
    pub id: String,
    pub source: PathBuf,
    pub git_root: PathBuf,
    pub checkout_path: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub base: String,
    pub owner: String,
    pub state: String,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeView {
    #[serde(flatten)]
    pub worktree: ManagedWorktree,
    pub files: Vec<String>,
    pub ignored_files: Vec<String>,
    pub summary: String,
    pub diff: String,
}
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MergeResult {
    pub merged: bool,
    pub conflicts: Vec<String>,
    pub cleaned: bool,
    pub cleanup_error: Option<String>,
}

/// Shared execution lease blocks destructive lifecycle operations but permits
/// a following turn to collect a retained background command's result.
pub struct WorktreeExecutionLease {
    lock: Option<fs::File>,
    quiescent: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
}
impl Drop for WorktreeExecutionLease {
    fn drop(&mut self) {
        let Some(check) = self.quiescent.take() else {
            return;
        };
        if check() {
            return;
        }
        let lock = self.lock.take();
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                let _lock = lock;
                while !check() {
                    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
                }
            });
        }
    }
}

fn git_command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .arg("-c")
        .arg("core.quotepath=false")
        .arg("-C")
        .arg(dunce::simplified(root))
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}
fn run(mut command: Command, input: Option<&[u8]>) -> Result<Output> {
    command
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Git unavailable: {e}"))?;
    if let Some(bytes) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(bytes)
            .map_err(|e| e.to_string())?;
    }
    child.wait_with_output().map_err(|e| e.to_string())
}
fn checked(output: Output) -> Result<Vec<u8>> {
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}
fn git(root: &Path, args: &[&str]) -> Result<String> {
    let mut command = git_command(root);
    command.args(args);
    checked(run(command, None)?).map(|b| String::from_utf8_lossy(&b).trim().to_owned())
}
fn repository(root: &Path) -> Result<PathBuf> {
    let path = git(root, &["rev-parse", "--show-toplevel"])
        .map_err(|_| "Worktree isolation requires a Git repository".to_owned())?;
    dunce::canonicalize(path).map_err(|e| e.to_string())
}
/// A temporary index also captures untracked, nonignored files and staged
/// deletions as their actual working-tree contents, without touching real staging.
fn snapshot(root: &Path, scratch: &Path) -> Result<String> {
    let index = tempfile::Builder::new()
        .prefix("index-")
        .tempfile_in(scratch)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    fs::remove_file(&index).map_err(|e| e.to_string())?;
    for args in [&["read-tree", "HEAD"][..], &["add", "-A", "--", "."][..]] {
        let mut command = git_command(root);
        command
            .env("GIT_INDEX_FILE", dunce::simplified(&index))
            .args(args);
        checked(run(command, None)?)?;
    }
    let mut command = git_command(root);
    command
        .env("GIT_INDEX_FILE", dunce::simplified(&index))
        .arg("write-tree");
    checked(run(command, None)?).map(|b| String::from_utf8_lossy(&b).trim().to_owned())
}
fn commit_tree(root: &Path, tree: &str, parent: &str) -> Result<String> {
    let mut command = git_command(root);
    command
        .args([
            "-c",
            "user.name=Clew",
            "-c",
            "user.email=clew@localhost",
            "commit-tree",
            tree,
            "-p",
            parent,
        ])
        .env("GIT_AUTHOR_NAME", "Clew")
        .env("GIT_AUTHOR_EMAIL", "clew@localhost")
        .env("GIT_COMMITTER_NAME", "Clew")
        .env("GIT_COMMITTER_EMAIL", "clew@localhost");
    checked(run(
        command,
        Some("dot：受管工作树快照（非用户历史）\n".as_bytes()),
    )?)
    .map(|b| String::from_utf8_lossy(&b).trim().to_owned())
}

fn managed_root(data: &LocalDataRoot) -> PathBuf {
    data.path().with_file_name(format!(
        "{}-worktrees",
        data.path()
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
    ))
}

impl ManagedWorktree {
    pub fn create(data: &LocalDataRoot, source: &Path, owner: &str) -> Result<Self> {
        let git_root = repository(source)?;
        let source = dunce::canonicalize(source).map_err(|e| e.to_string())?;
        let relative = source
            .strip_prefix(&git_root)
            .map_err(|_| "Workspace is outside Git root")?
            .to_owned();
        git(&git_root, &["rev-parse", "--verify", "HEAD"]).map_err(|_| {
            "Worktree isolation requires a repository with an initial commit".to_owned()
        })?;
        let root = managed_root(data);
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let root = dunce::canonicalize(root).map_err(|e| e.to_string())?;
        if root.starts_with(&git_root) {
            return Err("Managed worktrees must be outside the source repository".into());
        }
        let directory = tempfile::Builder::new()
            .prefix("wt-")
            .tempdir_in(&root)
            .map_err(|e| e.to_string())?
            .keep();
        let id = directory
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let tree = snapshot(&git_root, &directory)?;
        let head = git(&git_root, &["rev-parse", "HEAD"])?;
        let base = commit_tree(&git_root, &tree, &head)?;
        let record = Self {
            marker: MARKER.into(),
            branch: format!("clew/{id}"),
            path: directory.join("repo").join(relative),
            checkout_path: directory.join("repo"),
            git_root,
            source,
            id,
            base,
            owner: owner.into(),
            state: "active".into(),
        };
        // Save ownership before invoking git, so interrupted creation is discoverable.
        record.save()?;
        git(
            &record.git_root,
            &[
                "update-ref",
                &format!("refs/clew/worktrees/{}", record.id),
                &record.base,
            ],
        )?;
        record.checkout()?;
        Ok(record)
    }
    fn directory(&self) -> &Path {
        self.checkout_path.parent().expect("managed path")
    }
    fn record_path(&self) -> PathBuf {
        self.directory().join("managed.json")
    }
    fn save(&self) -> Result<()> {
        let mut file =
            tempfile::NamedTempFile::new_in(self.directory()).map_err(|e| e.to_string())?;
        serde_json::to_writer(&mut file, self).map_err(|e| e.to_string())?;
        file.flush().map_err(|e| e.to_string())?;
        file.as_file().sync_all().map_err(|e| e.to_string())?;
        let path = file.into_temp_path(); // Close handle before Windows replacement.
        crate::state_files::replace(&path, &self.record_path()).map_err(|e| format!("{e:?}"))
    }
    pub fn for_path(path: &Path) -> Result<Option<Self>> {
        // RepositoryBinding may retain a Windows verbatim prefix. Normalize only
        // its spelling: canonical ownership/symlink checks below still apply,
        // including for cleaned checkouts whose directory no longer exists.
        let path = dunce::simplified(path);
        for directory in path.ancestors().skip(1) {
            let record_path = directory.join("managed.json");
            if !record_path.is_file() {
                continue;
            }
            let Ok(mut record) =
                serde_json::from_slice::<Self>(&fs::read(&record_path).map_err(|e| e.to_string())?)
            else {
                continue;
            };
            if record.marker != MARKER {
                continue;
            }
            // Existing records can predate the Git-for-Windows path fix.
            for field in [
                &mut record.source,
                &mut record.git_root,
                &mut record.checkout_path,
                &mut record.path,
            ] {
                *field = dunce::simplified(field).to_path_buf();
            }
            if (record.path != path && record.checkout_path != path)
                || record.directory() != directory
                || dunce::canonicalize(directory).map_err(|e| e.to_string())? != directory
                || record.checkout_path != directory.join("repo")
                || record
                    .source
                    .strip_prefix(&record.git_root)
                    .ok()
                    .map(|scope| record.checkout_path.join(scope))
                    .as_ref()
                    != Some(&record.path)
                || directory.file_name().and_then(|s| s.to_str()) != Some(&record.id)
                || record.branch != format!("clew/{}", record.id)
            {
                return Err("Invalid managed worktree marker".into());
            }
            return Ok(Some(record));
        }
        Ok(None)
    }
    pub fn list(data: &LocalDataRoot, source: &Path) -> Result<Vec<Self>> {
        let source = dunce::canonicalize(source).map_err(|e| e.to_string())?;
        let root = managed_root(data);
        if !root.exists() {
            return Ok(Vec::new());
        }
        let root = dunce::canonicalize(root).map_err(|e| e.to_string())?;
        let mut result = Vec::new();
        for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
            let entry = entry.map_err(|e| e.to_string())?;
            if !entry.file_type().map_err(|e| e.to_string())?.is_dir() {
                continue;
            }
            if let Ok(Some(record)) = Self::for_path(&entry.path().join("repo")) {
                if record.source == source {
                    result.push(record);
                }
            }
        }
        Ok(result)
    }
    fn validate(&self) -> Result<()> {
        let current = Self::for_path(&self.path)?.ok_or("Managed worktree marker missing")?;
        if current.base != self.base
            || current.source != dunce::simplified(&self.source)
            || current.owner != self.owner
        {
            return Err("Managed worktree ownership changed".into());
        }
        if self.checkout_path.exists() {
            if dunce::canonicalize(&self.checkout_path).map_err(|e| e.to_string())?
                != dunce::simplified(&self.checkout_path)
            {
                return Err("Managed path was replaced".into());
            }
            let common = git(&self.checkout_path, &["rev-parse", "--git-common-dir"])?;
            let expected = git(&self.git_root, &["rev-parse", "--git-common-dir"])?;
            let canonical =
                |base: &Path, p: &str| dunce::canonicalize(base.join(p)).map_err(|e| e.to_string());
            if canonical(&self.checkout_path, &common)? != canonical(&self.git_root, &expected)? {
                return Err("Managed Git ownership changed".into());
            }
            if git(&self.checkout_path, &["symbolic-ref", "--short", "HEAD"])? != self.branch {
                return Err("Managed branch changed; preserving worktree".into());
            }
        }
        Ok(())
    }
    fn is_registered(&self) -> Result<bool> {
        let mut command = git_command(&self.git_root);
        command.args(["worktree", "list", "--porcelain", "-z"]);
        Ok(checked(run(command, None)?)?
            .split(|b| *b == 0)
            .filter_map(|line| line.strip_prefix(b"worktree "))
            .any(|path| {
                let path = PathBuf::from(String::from_utf8_lossy(path).as_ref());
                #[cfg(windows)]
                {
                    dunce::simplified(&path) == dunce::simplified(&self.checkout_path)
                }
                #[cfg(not(windows))]
                {
                    path == self.checkout_path
                }
            }))
    }
    fn checkout(&self) -> Result<()> {
        if !self.checkout_path.exists() && self.is_registered()? {
            git(
                &self.git_root,
                &[
                    "worktree",
                    "remove",
                    &dunce::simplified(&self.checkout_path).to_string_lossy(),
                ],
            )?;
        }
        git(
            &self.git_root,
            &[
                "worktree",
                "add",
                "-b",
                &self.branch,
                &dunce::simplified(&self.checkout_path).to_string_lossy(),
                &self.base,
            ],
        )?;
        fs::create_dir_all(&self.path).map_err(|e| e.to_string())?;
        Ok(())
    }
    /// A no-change child can receive a follow-up after its checkout was reclaimed.
    pub fn ensure_checkout(&mut self) -> Result<()> {
        self.validate()?;
        if self.checkout_path.exists() {
            return Ok(());
        }
        self.checkout()?;
        self.state = "active".into();
        self.save()
    }
    pub fn view(&self) -> Result<WorktreeView> {
        self.validate()?;
        if !self.checkout_path.exists() {
            return Ok(WorktreeView {
                worktree: self.clone(),
                files: vec![],
                ignored_files: vec![],
                summary: self.state.clone(),
                diff: String::new(),
            });
        }
        let tree = snapshot(&self.checkout_path, self.directory())?;
        let mut command = git_command(&self.git_root);
        command.args([
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            &self.base,
            &tree,
            "--",
        ]);
        let files = checked(run(command, None)?)?
            .split(|b| *b == 0)
            .filter(|b| !b.is_empty())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect();
        Ok(WorktreeView {
            worktree: self.clone(),
            ignored_files: self.ignored_files()?,
            files,
            summary: git(&self.git_root, &["diff", "--stat", &self.base, &tree, "--"])?,
            diff: git(
                &self.git_root,
                &[
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    &self.base,
                    &tree,
                    "--",
                ],
            )?,
        })
    }
    /// Refuses to destroy real work, including commits or ignored/untracked data.
    /// There is deliberately no force-delete API.
    pub fn execution_lease(
        &self,
        quiescent: Option<std::sync::Arc<dyn Fn() -> bool + Send + Sync>>,
    ) -> Result<WorktreeExecutionLease> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.directory().join("active.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock_shared()
            .map_err(|_| "Worktree lifecycle operation is in progress".to_owned())?;
        Ok(WorktreeExecutionLease {
            lock: Some(lock),
            quiescent,
        })
    }
    pub fn lease(&self) -> Result<fs::File> {
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.directory().join("active.lock"))
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|_| {
            "Worktree is busy; stop or wait for its active turn before merging or cleaning"
                .to_owned()
        })?;
        Ok(lock)
    }
    fn ignored_files(&self) -> Result<Vec<String>> {
        let mut command = git_command(&self.checkout_path);
        command.args([
            "ls-files",
            "--others",
            "--ignored",
            "--exclude-standard",
            "-z",
        ]);
        Ok(checked(run(command, None)?)?
            .split(|b| *b == 0)
            .filter(|b| !b.is_empty())
            .map(|b| String::from_utf8_lossy(b).into_owned())
            .collect())
    }
    pub fn cleanup(&mut self) -> Result<bool> {
        self.cleanup_with_ignored(false)
    }
    pub fn cleanup_with_ignored(&mut self, discard_ignored: bool) -> Result<bool> {
        let _lease = self.lease()?;
        self.cleanup_idle(discard_ignored)
    }
    fn cleanup_idle(&mut self, discard_ignored: bool) -> Result<bool> {
        self.validate()?;
        if self.checkout_path.exists() {
            if !self.view()?.files.is_empty() {
                return Err(
                    "Worktree has changes; merge it or preserve them before cleanup".into(),
                );
            }
            if git(&self.checkout_path, &["rev-parse", "HEAD"])? != self.base {
                return Err("Worktree has commits; preserve them before cleanup".into());
            }
            let ignored = self.ignored_files()?;
            if !discard_ignored
                && ignored.iter().any(|file| {
                    !file
                        .split('/')
                        .any(|part| matches!(part, "target" | "node_modules"))
                })
            {
                return Err("Worktree contains other ignored files; review the list and explicitly confirm cleanup including ignored files".into());
            }
            // Remove only ignored build artifacts (or the explicitly confirmed
            // ignored set), then let Git's non-force removal recheck real edits.
            if !ignored.is_empty() {
                let paths: std::collections::BTreeSet<String> = if discard_ignored {
                    [".".to_owned()].into_iter().collect()
                } else {
                    ignored
                        .iter()
                        .filter_map(|file| {
                            let components: Vec<_> = file.split('/').collect();
                            let end = components
                                .iter()
                                .position(|part| matches!(*part, "target" | "node_modules"))?;
                            Some(components[..=end].join("/"))
                        })
                        .collect()
                };
                for path in paths {
                    git(&self.checkout_path, &["clean", "-fdX", "--", &path])?;
                }
            }
            git(
                &self.git_root,
                &[
                    "worktree",
                    "remove",
                    &dunce::simplified(&self.checkout_path).to_string_lossy(),
                ],
            )?;
        }
        if !self.checkout_path.exists() && self.is_registered()? {
            git(
                &self.git_root,
                &[
                    "worktree",
                    "remove",
                    &dunce::simplified(&self.checkout_path).to_string_lossy(),
                ],
            )?;
        }
        // Never prune other worktrees or delete a branch whose tip changed.
        let reference = format!("refs/heads/{}", self.branch);
        if git(&self.git_root, &["rev-parse", "--verify", &reference]).is_ok() {
            git(
                &self.git_root,
                &["update-ref", "-d", &reference, &self.base],
            )?;
        }
        self.state = "cleaned".into();
        self.save()?;
        Ok(true)
    }
    pub fn finish(&mut self) -> Result<WorktreeView> {
        let mut view = self.view()?;
        if view.files.is_empty() {
            match self.cleanup() {
                Ok(_) => {
                    view.worktree = self.clone();
                    view.summary = "No changes; checkout and branch cleaned".into();
                }
                Err(error) => {
                    view.summary = format!("Preserved: {error}");
                }
            }
        }
        Ok(view)
    }
    /// merge-tree computes the three-way result without a checkout/index write.
    /// git apply checks *all* hunks before applying; no conflict markers escape.
    pub fn merge(&mut self, target: &Path) -> Result<MergeResult> {
        let _lease = self.lease()?;
        self.validate()?;
        let target = dunce::canonicalize(target).map_err(|e| e.to_string())?;
        if target != dunce::simplified(&self.source) {
            return Err("Merge target must be the originating workspace".into());
        }
        if self.view()?.files.iter().any(|file| {
            !dunce::simplified(&self.git_root)
                .join(file)
                .starts_with(dunce::simplified(&self.source))
        }) {
            return Err("Isolated changes extend outside the original workspace binding; preserved for manual review".into());
        }
        let target = self.git_root.clone();
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.directory().parent().unwrap().join("merge.lock"))
            .map_err(|e| e.to_string())?;
        lock.lock().map_err(|e| e.to_string())?;
        let ours_tree = snapshot(&target, self.directory())?;
        let theirs_tree = snapshot(&self.checkout_path, self.directory())?;
        let ours = commit_tree(&target, &ours_tree, &self.base)?;
        let theirs = commit_tree(&target, &theirs_tree, &self.base)?;
        let mut command = git_command(&target);
        command.args([
            "merge-tree",
            "--write-tree",
            "--name-only",
            "-z",
            &ours,
            &theirs,
        ]);
        let output = run(command, None)?;
        if !output.status.success() {
            if output.status.code() != Some(1) {
                return Err(String::from_utf8_lossy(&output.stderr).into_owned());
            }
            let conflicts = output
                .stdout
                .split(|b| *b == 0)
                .skip(1)
                .take_while(|b| !b.is_empty())
                .map(|b| String::from_utf8_lossy(b).into_owned())
                .collect();
            return Ok(MergeResult {
                merged: false,
                conflicts,
                cleaned: false,
                cleanup_error: None,
            });
        }
        let merged = String::from_utf8_lossy(
            output
                .stdout
                .split(|b| *b == 0)
                .next()
                .ok_or("Missing merge tree")?,
        )
        .into_owned();
        let mut diff = git_command(&target);
        diff.args([
            "diff",
            "--binary",
            "--full-index",
            "--no-ext-diff",
            "--no-textconv",
            &ours_tree,
            &merged,
            "--",
        ]);
        let patch = checked(run(diff, None)?)?;
        if !patch.is_empty() {
            let mut check = git_command(&target);
            check.args(["apply", "--check", "--binary", "--whitespace=nowarn", "-"]);
            checked(run(check, Some(&patch))?)?;
            let mut apply = git_command(&target);
            apply.args(["apply", "--binary", "--whitespace=nowarn", "-"]);
            checked(run(apply, Some(&patch))?)?;
        }
        // Preserve a recovery reference until checkout deletion actually succeeds.
        // Git's non-force remove protects ignored content and any last-second edit.
        // Resetting the managed index only is unnecessary: mark merged files clean
        // via an explicit commit on the managed branch, never the target branch.
        let cleanup = (|| -> Result<bool> {
            let source_head = git(&self.checkout_path, &["rev-parse", "HEAD"])?;
            let source_commit = commit_tree(&self.checkout_path, &theirs_tree, &source_head)?;
            git(
                &self.checkout_path,
                &[
                    "update-ref",
                    &format!("refs/heads/{}", self.branch),
                    &source_commit,
                    &source_head,
                ],
            )?;
            git(&self.checkout_path, &["read-tree", &theirs_tree])?;
            self.base = source_commit;
            git(
                &self.git_root,
                &[
                    "update-ref",
                    &format!("refs/clew/worktrees/{}", self.id),
                    &self.base,
                ],
            )?;
            self.save()?;
            let result = self.cleanup_idle(false);
            self.state = "merged".into();
            self.save()?;
            result
        })();
        Ok(MergeResult {
            merged: true,
            conflicts: vec![],
            cleaned: cleanup.is_ok(),
            cleanup_error: cleanup.err(),
        })
    }
}

#[cfg(test)]
mod tests;

/// The persisted child remains in the parent's catalog, but its tools and log
/// carry the isolated binding. Only an exact host marker establishes that link.
pub fn binding_belongs_to(
    child: &crate::RepositoryBinding,
    parent: &crate::RepositoryBinding,
    owner: &str,
) -> bool {
    ManagedWorktree::for_path(child.root())
        .ok()
        .flatten()
        .is_some_and(|record| {
            record.source == dunce::simplified(parent.root()) && record.owner == owner
        })
}
