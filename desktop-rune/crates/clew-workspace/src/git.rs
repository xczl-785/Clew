use super::{Error, Result, canonical_root, is_link, open_regular};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const DIFF_LIMIT: usize = 192 * 1024;
const STATUS_LIMIT: usize = 512 * 1024;
const MAX_FILES: usize = 1200;
const STATUS: &[&str] = &[
    "status",
    "--porcelain=v1",
    "-z",
    "--no-renames",
    "--untracked-files=all",
    "--ignore-submodules=all",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    pub path: String,
    pub status: String,
    pub staged: bool,
    pub unstaged: bool,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewKind {
    Git,
    NotRepo,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub kind: ReviewKind,
    pub files: Vec<ChangedFile>,
    pub truncated: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Patch {
    pub path: String,
    pub patch: String,
    pub truncated: bool,
    pub binary: bool,
}

struct Output {
    code: Option<i32>,
    bytes: Vec<u8>,
    error: String,
    truncated: bool,
}
impl Output {
    fn checked(self) -> Result<Self> {
        if self.code == Some(0) || self.truncated {
            return Ok(self);
        }
        Err(git_error(if self.error.is_empty() {
            "Git command failed.".into()
        } else {
            self.error
        }))
    }
}

fn git_error(message: impl Into<String>) -> Error {
    Error::Git(message.into())
}

fn read_bounded(
    mut reader: impl Read,
    cap: usize,
    flag: Option<&AtomicBool>,
) -> io::Result<Vec<u8>> {
    let mut output = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        let remaining = cap.saturating_sub(output.len());
        output.extend_from_slice(&buffer[..read.min(remaining)]);
        if read > remaining
            && let Some(flag) = flag
        {
            flag.store(true, Ordering::Relaxed);
            break;
        }
        // Continue draining stderr when its retained size is capped.
    }
    Ok(output)
}

fn invoke(root: &Path, args: &[&str], cap: usize, allow_truncate: bool) -> Result<Output> {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_lowercase()
            .starts_with("git_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.envs([
        ("GIT_TERMINAL_PROMPT", "0"),
        ("GIT_LITERAL_PATHSPECS", "1"),
        ("GIT_OPTIONAL_LOCKS", "0"),
        ("GIT_ALLOW_PROTOCOL", ""),
        ("LC_ALL", "C"),
    ])
    .current_dir(root)
    .args([
        "--no-pager",
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.untrackedCache=false",
        "-c",
        "submodule.recurse=false",
        "-c",
        "gc.auto=0",
        "-c",
        "maintenance.auto=false",
    ])
    .args(args)
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = cmd
        .spawn()
        .map_err(|e| git_error(format!("Git unavailable: {e}")))?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");
    let capped = Arc::new(AtomicBool::new(false));
    let reader_flag = capped.clone();
    let a = thread::spawn(move || read_bounded(stdout, cap, Some(&reader_flag)));
    let b = thread::spawn(move || read_bounded(stderr, 4096, None));
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        if Instant::now() >= deadline || capped.load(Ordering::Relaxed) {
            let _ = child.kill();
            break child.wait()?;
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        thread::sleep(Duration::from_millis(2));
    };
    let bytes = a.join().map_err(|_| git_error("Git stdout failed."))??;
    let error = b.join().map_err(|_| git_error("Git stderr failed."))??;
    let truncated = capped.load(Ordering::Relaxed);
    if Instant::now() >= deadline {
        return Err(git_error("Git timed out."));
    }
    if truncated && !allow_truncate {
        return Err(git_error("Git result exceeded work limit."));
    }
    Ok(Output {
        code: status.code(),
        bytes,
        error: String::from_utf8_lossy(&error).trim().into(),
        truncated,
    })
}

fn allowed_file(file: &str) -> bool {
    !file.is_empty()
        && file.len() <= 8192
        && !file.contains(['\0', '\r', '\n', ':', '\\'])
        && !Path::new(file).is_absolute()
        && file
            .split('/')
            .all(|s| !matches!(s, "" | "." | "..") && !s.eq_ignore_ascii_case(".git"))
}

fn path_from_git(bytes: &[u8]) -> Result<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        let bytes = bytes.strip_suffix(b"\n").unwrap_or(bytes);
        Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes.to_vec())))
    }
    #[cfg(not(unix))]
    {
        let path = std::str::from_utf8(bytes)
            .map_err(|_| git_error("Unsupported Git directory encoding."))?;
        Ok(PathBuf::from(path.trim_end_matches(['\r', '\n'])))
    }
}

struct Repo {
    root: PathBuf,
    override_config: Vec<String>,
}
impl Repo {
    fn run(&self, args: &[&str], cap: usize, allow_truncate: bool) -> Result<Output> {
        let mut command: Vec<&str> = self.override_config.iter().map(String::as_str).collect();
        command.extend_from_slice(args);
        invoke(&self.root, &command, cap, allow_truncate)
    }
}

fn repo(root: &Path) -> Result<Option<Repo>> {
    let root = canonical_root(root)?;
    let top = invoke(&root, &["rev-parse", "--show-toplevel"], 32768, false)?;
    if top.code != Some(0)
        && (top.error.contains("not a git repository")
            || top.error.contains("must be run in a work tree"))
    {
        return Ok(None);
    }
    if path_from_git(&top.checked()?.bytes)?.canonicalize()? != root {
        return Ok(None);
    }
    let filters = invoke(
        &root,
        &[
            "config",
            "--null",
            "--name-only",
            "--get-regexp",
            r"^filter\..*\.(process|clean|smudge|required)$",
        ],
        32768,
        false,
    )?;
    let filters = if filters.code == Some(1) {
        filters
    } else {
        filters.checked()?
    };
    let mut names = std::collections::BTreeSet::new();
    for entry in filters.bytes.split(|&b| b == 0).filter(|e| !e.is_empty()) {
        let name = std::str::from_utf8(entry)
            .ok()
            .and_then(|e| e.strip_prefix("filter."))
            .and_then(|e| e.rsplit_once('.'))
            .map(|(name, _)| name)
            .ok_or_else(|| git_error("Unsupported external Git filter name."))?;
        if name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.'))
        {
            return Err(git_error("Unsupported external Git filter name."));
        }
        names.insert(name);
    }
    let override_config = names
        .into_iter()
        .flat_map(|name| {
            ["process", "clean", "smudge", "required"]
                .into_iter()
                .flat_map(move |key| {
                    [
                        "-c".into(),
                        format!(
                            "filter.{name}.{key}={}",
                            if key == "required" { "false" } else { "" }
                        ),
                    ]
                })
        })
        .collect();
    Ok(Some(Repo {
        root,
        override_config,
    }))
}

fn records(bytes: &[u8]) -> impl Iterator<Item = (&str, &str)> + Clone {
    bytes
        .split_inclusive(|&b| b == 0)
        .filter_map(|row| row.strip_suffix(&[0]))
        .filter_map(|row| std::str::from_utf8(row).ok())
        .filter_map(|row| {
            let status = row.get(..2)?;
            let path = row.get(3..)?;
            Some((status, path))
        })
}

pub fn review_files(root: &Path) -> Result<Review> {
    let Some(repo) = repo(root)? else {
        return Ok(Review {
            kind: ReviewKind::NotRepo,
            files: vec![],
            truncated: false,
        });
    };
    let result = repo.run(STATUS, STATUS_LIMIT, true)?.checked()?;
    let rows = records(&result.bytes);
    let truncated = result.truncated || rows.clone().take(MAX_FILES + 1).count() > MAX_FILES;
    let files = rows
        .filter(|(_, path)| allowed_file(path))
        .take(MAX_FILES)
        .map(|(status, path)| ChangedFile {
            path: path.into(),
            status: status.into(),
            staged: !matches!(status.as_bytes()[0], b' ' | b'?'),
            unstaged: status.as_bytes()[1] != b' ',
        })
        .collect();
    Ok(Review {
        kind: ReviewKind::Git,
        files,
        truncated,
    })
}

pub fn review_patch(root: &Path, file: &str) -> Result<Patch> {
    if !allowed_file(file) {
        return Err(git_error("Invalid working-tree path."));
    }
    let repo = repo(root)?.ok_or_else(|| git_error("Select a Git project root."))?;
    let one = repo
        .run(&[STATUS, &["--", file]].concat(), 32768, false)?
        .checked()?;
    let mut rows = records(&one.bytes);
    let Some((status, path)) = rows.next() else {
        return Err(git_error("This file no longer has a change."));
    };
    if path != file || rows.next().is_some() {
        return Err(git_error("Select an individual changed file."));
    }
    if status == "??" {
        return untracked(&repo.root, file);
    }
    let head = repo.run(&["rev-parse", "--verify", "--quiet", "HEAD"], 2048, false)?;
    let base = if head.code == Some(0) {
        "HEAD".to_owned()
    } else {
        let empty = repo
            .run(&["hash-object", "-t", "tree", "--stdin"], 256, false)?
            .checked()?;
        String::from_utf8_lossy(&empty.bytes).trim().into()
    };
    if base != "HEAD"
        && !(matches!(base.len(), 40 | 64) && base.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(git_error("Could not identify the repository's empty tree."));
    }
    let diff = repo
        .run(
            &[
                "diff",
                "--no-color",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                "--ignore-submodules=all",
                &base,
                "--",
                file,
            ],
            DIFF_LIMIT,
            true,
        )?
        .checked()?;
    let patch = String::from_utf8_lossy(&diff.bytes);
    let binary = patch
        .lines()
        .any(|line| line.starts_with("Binary files ") && line.ends_with(" differ"));
    Ok(Patch {
        path: file.into(),
        patch: if patch.is_empty() {
            "(no net working-tree content change)".into()
        } else {
            patch.into_owned()
        },
        truncated: diff.truncated,
        binary,
    })
}

fn untracked(root: &Path, file: &str) -> Result<Patch> {
    let native = root.join(file);
    let parent = native.parent().ok_or(Error::Blocked)?;
    // Compare the physical parent to its lexical identity to avoid traversing links.
    if parent.canonicalize()? != parent {
        return Err(git_error("File is outside project."));
    }
    let entry = fs::symlink_metadata(&native)?;
    let patch = |text: String, truncated, binary| Patch {
        path: file.into(),
        patch: text,
        truncated,
        binary,
    };
    if is_link(&entry) {
        return Ok(patch(
            "(untracked symbolic link; target not followed)".into(),
            false,
            false,
        ));
    }
    let handle = open_regular(&native, &entry)?;
    if parent.canonicalize()? != parent {
        return Err(Error::Blocked);
    }
    let mut bytes = Vec::new();
    handle
        .take((DIFF_LIMIT + 1) as u64)
        .read_to_end(&mut bytes)?;
    let truncated = bytes.len() > DIFF_LIMIT || entry.len() > bytes.len() as u64;
    bytes.truncate(DIFF_LIMIT);
    if bytes.contains(&0) {
        return Ok(patch("(binary file)".into(), truncated, true));
    }
    let text = match std::str::from_utf8(&bytes) {
        Ok(text) => text,
        Err(e) if truncated && e.error_len().is_none() => {
            std::str::from_utf8(&bytes[..e.valid_up_to()]).expect("valid prefix")
        }
        Err(_) => return Ok(patch("(binary file)".into(), truncated, true)),
    };
    let mut rendered = format!("--- /dev/null\n+++ b/{file}\n");
    if text.is_empty() {
        rendered.push_str("(empty file)\n");
    } else {
        use std::fmt::Write;
        let data = text.strip_suffix('\n').unwrap_or(text);
        writeln!(rendered, "@@ -0,0 +1,{} @@", data.split('\n').count()).expect("String write");
        for line in data.split('\n') {
            writeln!(rendered, "+{line}").expect("String write");
        }
    }
    Ok(patch(rendered, truncated, false))
}
