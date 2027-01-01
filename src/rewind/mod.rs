//! Persistent, local-only Turn checkpoints. Git uses a private index and object
//! database; plain folders journal only files touched by the editing tool.
pub mod service;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    fs,
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};

const MAX_FILE_BYTES: u64 = 20 * 1024 * 1024;
const MAX_DIFF_BYTES: usize = 1024 * 1024;
const MAX_DIFF_INPUT: usize = 512 * 1024;
const GIT_TIMEOUT: Duration = Duration::from_secs(5);
const SKIPPED_BLOB: &str = "skipped:oversize";

#[cfg(windows)]
fn git_job(
    child: &mut std::process::Child,
) -> io::Result<Option<std::os::windows::io::OwnedHandle>> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    let result = (|| {
        // Same kill-on-close lifecycle used by the existing Hook runner.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                std::mem::size_of_val(&limits) as u32,
            )
        } == 0
            || unsafe { AssignProcessToJobObject(job.as_raw_handle(), child.as_raw_handle()) } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(job)
    })();
    match result {
        Ok(job) => Ok(Some(job)),
        Err(_) if child.try_wait()?.is_some() => Ok(None),
        Err(error) => Err(error),
    }
}

// File-backed stdio avoids pipe deadlocks, including a child that never reads stdin.
// These Git plumbing commands do not invoke user hooks or external filters.
fn command_output(
    cmd: &mut Command,
    input: Option<&[u8]>,
    timeout: Duration,
) -> io::Result<Output> {
    command_output_bounded(cmd, input, timeout, None)
}
fn command_output_bounded(
    cmd: &mut Command,
    input: Option<&[u8]>,
    timeout: Duration,
    maximum: Option<u64>,
) -> io::Result<Output> {
    let mut stdin = tempfile::tempfile()?;
    if let Some(input) = input {
        stdin.write_all(input)?;
    }
    stdin.rewind()?;
    let mut stdout = tempfile::tempfile()?;
    let mut stderr = tempfile::tempfile()?;
    cmd.stdin(Stdio::from(stdin))
        .stdout(Stdio::from(stdout.try_clone()?))
        .stderr(Stdio::from(stderr.try_clone()?));
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let mut child = cmd.spawn()?;
    #[cfg(windows)]
    let job = match git_job(&mut child) {
        Ok(job) => job,
        Err(_) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error("rewind_git_lifecycle_unavailable"));
        }
    };
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(10))
            }
            result => {
                #[cfg(windows)]
                drop(job);
                #[cfg(unix)]
                unsafe {
                    libc::kill(-(child.id() as i32), libc::SIGKILL);
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(match result {
                    Err(e) => e,
                    _ => io::Error::new(io::ErrorKind::TimedOut, "rewind_git_timeout"),
                });
            }
        }
    };
    #[cfg(windows)]
    drop(job);
    // Plumbing normally has no children; do not leave a helper behind on early exit.
    #[cfg(unix)]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    if maximum.is_some_and(|limit| stdout.metadata().is_ok_and(|m| m.len() > limit)) {
        return Err(error("rewind_file_too_large"));
    }
    stdout.rewind()?;
    stderr.rewind()?;
    let mut out = Vec::new();
    stdout.read_to_end(&mut out)?;
    let mut err = Vec::new();
    stderr.take(4096).read_to_end(&mut err)?;
    Ok(Output {
        status,
        stdout: out,
        stderr: err,
    })
}

type Images = BTreeMap<PathBuf, Image>;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Image {
    blob: String,
    mode: u32,
    #[serde(default)]
    directory_link: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Checkpoint {
    id: String,
    session: String,
    turn: u64,
    before: Images,
    after: Images,
    #[serde(default)]
    touched: BTreeSet<PathBuf>,
    #[serde(default)]
    protection: bool,
    #[serde(default)]
    incomplete: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Manifest {
    root: PathBuf,
    git: bool,
    retain: usize,
    points: Vec<Checkpoint>,
    #[serde(default)]
    last_restore: Option<String>,
    #[serde(default)]
    checkpoints_since_gc: u32,
}
#[derive(Clone, Debug)]
pub struct RewindStore {
    dir: PathBuf,
    root: PathBuf,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindPoint {
    pub id: String,
    pub session: String,
    pub turn: u64,
    pub files: usize,
    pub protection: bool,
    pub incomplete: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindFile {
    pub path: String,
    pub kind: String,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RewindPreview {
    pub id: String,
    pub files: Vec<RewindFile>,
    pub diff: String,
    pub conflicts: Vec<String>,
    pub token: String,
    pub coverage: String,
}
#[derive(Clone)]
struct Active {
    store: RewindStore,
    point: Checkpoint,
}
type ActiveMap = HashMap<(String, String, u64), Arc<Mutex<Active>>>;
fn active() -> &'static Mutex<ActiveMap> {
    static ACTIVE: OnceLock<Mutex<ActiveMap>> = OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}
fn hash(bytes: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, bytes)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn error(s: impl Into<String>) -> io::Error {
    io::Error::other(s.into())
}
fn atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let mut file = tempfile::NamedTempFile::new_in(
        path.parent()
            .ok_or_else(|| error("missing state directory"))?,
    )?;
    file.write_all(data)?;
    file.as_file().sync_all()?;
    let temp = file.into_temp_path();
    #[cfg(windows)]
    if fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink() && m.is_dir()) {
        // MoveFileEx cannot replace a directory reparse point with an ordinary file.
        // Move only the link itself aside, never its target; restore it if install fails.
        let backup_dir = tempfile::tempdir_in(
            path.parent()
                .ok_or_else(|| error("rewind_missing_parent"))?,
        )?;
        let backup = backup_dir.path().join("previous");
        fs::rename(path, &backup)?;
        if let Err(e) = crate::state_files::replace(&temp, path) {
            if fs::rename(&backup, path).is_err() {
                let retained = backup_dir.keep();
                tracing::warn!(target: "clew::rewind", path = %retained.display(), "directory link backup retained after rollback failure");
                return Err(error("rewind_restore_backup_retained"));
            }
            return Err(e);
        }
        return Ok(());
    }
    crate::state_files::replace(&temp, path)
}
impl RewindStore {
    pub fn new(thread_path: &Path, root: &Path) -> Self {
        Self {
            dir: thread_path.with_extension("rewind"),
            root: root.to_owned(),
        }
    }
    fn manifest_path(&self) -> PathBuf {
        self.dir.join("manifest.json")
    }
    fn load(&self) -> io::Result<Manifest> {
        match fs::read(self.manifest_path()) {
            Ok(bytes) => {
                let m: Manifest = serde_json::from_slice(&bytes)?;
                if dunce::simplified(&m.root) != dunce::simplified(&self.root) {
                    return Err(error("rewind_repository_mismatch"));
                }
                Ok(m)
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Manifest {
                root: self.root.clone(),
                git: self.is_git()?,
                retain: 100,
                points: vec![],
                last_restore: None,
                checkpoints_since_gc: 0,
            }),
            Err(e) => Err(e),
        }
    }
    fn save(&self, m: &Manifest) -> io::Result<()> {
        fs::create_dir_all(&self.dir)?;
        atomic(&self.manifest_path(), &serde_json::to_vec(m)?)
    }
    fn is_git(&self) -> io::Result<bool> {
        match command_output(
            Command::new("git")
                .arg("-C")
                .arg(dunce::simplified(&self.root))
                .args(["rev-parse", "--show-toplevel"]),
            None,
            GIT_TIMEOUT,
        ) {
            Ok(o) => Ok(o.status.success()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }
    fn git(
        &self,
        args: &[&str],
        input: Option<&[u8]>,
        index: Option<&Path>,
    ) -> io::Result<Vec<u8>> {
        fs::create_dir_all(self.dir.join("objects"))?;
        let mut cmd = Command::new("git");
        cmd.arg("-C")
            .arg(dunce::simplified(&self.root))
            .args(["-c", "core.autocrlf=false", "-c", "core.safecrlf=false"])
            .args(args)
            .env(
                "GIT_OBJECT_DIRECTORY",
                dunce::simplified(&self.dir.join("objects")),
            )
            .env("GIT_OPTIONAL_LOCKS", "0");
        if let Some(index) = index {
            cmd.env("GIT_INDEX_FILE", dunce::simplified(index));
        }
        let maximum = (args.first() == Some(&"cat-file") && args.get(1) == Some(&"blob"))
            .then_some(MAX_FILE_BYTES);
        let out = command_output_bounded(&mut cmd, input, GIT_TIMEOUT, maximum)?;
        if !out.status.success() {
            return Err(error(format!(
                "rewind_git: {}",
                String::from_utf8_lossy(&out.stderr)
            )));
        }
        Ok(out.stdout)
    }
    fn capture_git(&self) -> io::Result<Images> {
        fs::create_dir_all(&self.dir)?;
        let tmp = tempfile::tempdir_in(&self.dir)?;
        let index = tmp.path().join("index");
        self.git(&["read-tree", "--empty"], None, Some(&index))?;
        // Enumerate with Git's ignore rules, then hash the raw worktree bytes.
        // `git add` alone would run clean/EOL filters and lose an exact CRLF
        // preimage. update-index only touches the private index.
        let listing = command_output(
            Command::new("git")
                .arg("-C")
                .arg(dunce::simplified(&self.root))
                .args([
                    "ls-files",
                    "--cached",
                    "--others",
                    "--exclude-standard",
                    "-z",
                ]),
            None,
            GIT_TIMEOUT,
        )?;
        if !listing.status.success() {
            return Err(error("rewind_git_tracked_files"));
        }
        let format = command_output(
            Command::new("git")
                .arg("-C")
                .arg(dunce::simplified(&self.root))
                .args(["rev-parse", "--show-object-format"]),
            None,
            GIT_TIMEOUT,
        )?;
        let sha256 = format.stdout.starts_with(b"sha256");
        let prefix_output = command_output(
            Command::new("git")
                .arg("-C")
                .arg(dunce::simplified(&self.root))
                .args(["rev-parse", "--show-prefix"]),
            None,
            GIT_TIMEOUT,
        )?;
        if !prefix_output.status.success() {
            return Err(error("rewind_git_prefix"));
        }
        let prefix = prefix_output
            .stdout
            .strip_suffix(b"\n")
            .unwrap_or(&prefix_output.stdout);
        let prefix = prefix.strip_suffix(b"\r").unwrap_or(prefix);
        let mut entries = Vec::new();
        let mut skipped = Images::new();
        let mut directory_links = BTreeSet::new();
        let paths: BTreeSet<_> = listing
            .stdout
            .split(|b| *b == 0)
            .filter(|p| !p.is_empty())
            .map(path_from_bytes)
            .collect();
        for path in paths {
            let full = self.root.join(&path);
            let metadata = match fs::symlink_metadata(&full) {
                Ok(m) => m,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
                Err(e) => return Err(e),
            };
            // Submodules are independent repositories, not ordinary files.
            if metadata.is_dir() && !metadata.file_type().is_symlink() {
                continue;
            }
            if metadata.is_file() && metadata.len() > MAX_FILE_BYTES {
                tracing::warn!(target: "clew::rewind", "oversized file excluded from workspace checkpoint");
                skipped.insert(
                    path,
                    Image {
                        blob: SKIPPED_BLOB.into(),
                        mode: 0,
                        directory_link: false,
                    },
                );
                continue;
            }
            if metadata.file_type().is_symlink() && full.is_dir() {
                directory_links.insert(path.clone());
            }
            let (bytes, mode) = if metadata.file_type().is_symlink() {
                (
                    fs::read_link(&full)?
                        .as_os_str()
                        .as_encoded_bytes()
                        .to_vec(),
                    0o120000,
                )
            } else {
                #[cfg(unix)]
                let executable = {
                    use std::os::unix::fs::PermissionsExt;
                    metadata.permissions().mode() & 0o111 != 0
                };
                #[cfg(not(unix))]
                let executable = false;
                (
                    read_file(&full)?,
                    if executable { 0o100755 } else { 0o100644 },
                )
            };
            let mut object = format!("blob {}\0", bytes.len()).into_bytes();
            object.extend_from_slice(&bytes);
            let algorithm = if sha256 {
                &ring::digest::SHA256
            } else {
                &ring::digest::SHA1_FOR_LEGACY_USE_ONLY
            };
            let oid: String = ring::digest::digest(algorithm, &object)
                .as_ref()
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            let object_path = self.dir.join("objects").join(&oid[..2]).join(&oid[2..]);
            if !object_path.exists() {
                fs::create_dir_all(object_path.parent().unwrap())?;
                let mut compressed =
                    flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
                compressed.write_all(&object)?;
                atomic(&object_path, &compressed.finish()?)?;
            }
            entries.extend_from_slice(format!("{mode:o} {oid}\t").as_bytes());
            entries.extend_from_slice(prefix);
            entries.extend_from_slice(path.as_os_str().as_encoded_bytes());
            entries.push(0);
        }
        self.git(
            &["update-index", "-z", "--index-info"],
            Some(&entries),
            Some(&index),
        )?;
        let tree = self.git(&["write-tree"], None, Some(&index))?;
        let tree = String::from_utf8_lossy(&tree);
        let listing = self.git(
            &["ls-tree", "-rz", "--full-tree", tree.trim()],
            None,
            Some(&index),
        )?;
        let mut result = Images::new();
        for entry in listing.split(|b| *b == 0).filter(|e| !e.is_empty()) {
            let tab = entry
                .iter()
                .position(|b| *b == b'\t')
                .ok_or_else(|| error("rewind_bad_tree"))?;
            let head = String::from_utf8_lossy(&entry[..tab]);
            let parts: Vec<_> = head.split_whitespace().collect();
            if parts.len() != 3 {
                return Err(error("rewind_bad_tree"));
            } // gitlinks are identities, never recursively restored
            result.insert(
                path_from_bytes(&entry[tab + 1..])
                    .strip_prefix(path_from_bytes(prefix))
                    .map_err(|_| error("rewind_git_tree_outside_binding"))?
                    .to_owned(),
                Image {
                    mode: u32::from_str_radix(parts[0], 8).map_err(|_| error("rewind_bad_mode"))?,
                    blob: format!("git:{}", parts[2]),
                    directory_link: directory_links.contains(
                        &path_from_bytes(&entry[tab + 1..])
                            .strip_prefix(path_from_bytes(prefix))
                            .unwrap_or(Path::new(""))
                            .to_owned(),
                    ),
                },
            );
        }
        result.extend(skipped);
        Ok(result)
    }
    fn image(&self, path: &Path) -> io::Result<Option<Image>> {
        let full = if path.is_absolute() {
            path.to_owned()
        } else {
            self.root.join(path)
        };
        let metadata = match fs::symlink_metadata(&full) {
            Ok(m) => m,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        if metadata.is_file() && metadata.len() > MAX_FILE_BYTES {
            return Ok(Some(Image {
                blob: SKIPPED_BLOB.into(),
                mode: 0,
                directory_link: false,
            }));
        }
        let directory_link = metadata.file_type().is_symlink() && full.is_dir();
        let (bytes, mode) = if metadata.file_type().is_symlink() {
            (
                fs::read_link(full)?.as_os_str().as_encoded_bytes().to_vec(),
                0o120000,
            )
        } else if metadata.is_file() {
            #[cfg(unix)]
            let executable = {
                use std::os::unix::fs::PermissionsExt;
                metadata.permissions().mode() & 0o111 != 0
            };
            #[cfg(not(unix))]
            let executable = false;
            (
                read_file(&full)?,
                if executable { 0o100755 } else { 0o100644 },
            )
        } else {
            return Err(error(format!("rewind_non_file: {}", path.display())));
        };
        let key = hash(&bytes);
        fs::create_dir_all(self.dir.join("blobs"))?;
        let blob = self.dir.join("blobs").join(&key);
        if !blob.exists() {
            atomic(&blob, &bytes)?;
        }
        Ok(Some(Image {
            blob: format!("raw:{key}"),
            mode,
            directory_link,
        }))
    }
    fn bytes(&self, image: &Image) -> io::Result<Vec<u8>> {
        if image.blob == SKIPPED_BLOB {
            return Err(error("rewind_file_too_large"));
        }
        if let Some(oid) = image.blob.strip_prefix("git:") {
            self.git(&["cat-file", "blob", oid], None, None)
        } else {
            read_file(
                &self.dir.join("blobs").join(
                    image
                        .blob
                        .strip_prefix("raw:")
                        .ok_or_else(|| error("rewind_bad_blob"))?,
                ),
            )
        }
    }
    fn same(&self, a: Option<&Image>, b: Option<&Image>) -> io::Result<bool> {
        match (a, b) {
            (None, None) => Ok(true),
            (Some(a), Some(b)) if a.mode == b.mode => {
                if a.blob == b.blob {
                    Ok(true)
                } else {
                    Ok(self.bytes(a)? == self.bytes(b)?)
                }
            }
            _ => Ok(false),
        }
    }
    fn capture_paths(&self, paths: impl Iterator<Item = PathBuf>) -> io::Result<Images> {
        let mut result = Images::new();
        for path in paths {
            if let Some(image) = self.image(&path)? {
                result.insert(path, image);
            }
        }
        Ok(result)
    }
    fn gc(&self, m: &Manifest) -> io::Result<()> {
        let mut keep = BTreeSet::new();
        for p in &m.points {
            for i in p.before.values().chain(p.after.values()) {
                keep.insert(i.blob.clone());
            }
        }
        if let Ok(bytes) = fs::read(self.dir.join("pending.json")) {
            let p: Checkpoint = serde_json::from_slice(&bytes)?;
            for i in p.before.values().chain(p.after.values()) {
                keep.insert(i.blob.clone());
            }
        }
        if let Ok(entries) = fs::read_dir(self.dir.join("blobs")) {
            for e in entries {
                let e = e?;
                if e.file_type()?.is_file()
                    && !keep.contains(&format!("raw:{}", e.file_name().to_string_lossy()))
                {
                    fs::remove_file(e.path())?;
                }
            }
        }
        if let Ok(dirs) = fs::read_dir(self.dir.join("objects")) {
            for d in dirs {
                let d = d?;
                let prefix = d.file_name().to_string_lossy().into_owned();
                if prefix.len() != 2
                    || !prefix.bytes().all(|b| b.is_ascii_hexdigit())
                    || !d.file_type()?.is_dir()
                {
                    continue;
                }
                for e in fs::read_dir(d.path())? {
                    let e = e?;
                    if e.file_type()?.is_file()
                        && !keep
                            .contains(&format!("git:{prefix}{}", e.file_name().to_string_lossy()))
                    {
                        fs::remove_file(e.path())?;
                    }
                }
            }
        }
        Ok(())
    }
    fn recover_pending(&self) -> io::Result<()> {
        if active()
            .lock()
            .unwrap()
            .values()
            .any(|a| a.lock().unwrap().store.dir == self.dir)
        {
            return Ok(());
        }
        let bytes = match fs::read(self.dir.join("pending.json")) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e),
        };
        let mut point: Checkpoint = match serde_json::from_slice(&bytes) {
            Ok(point) => point,
            Err(_) => {
                let quarantine = tempfile::Builder::new()
                    .prefix("pending-corrupt-")
                    .suffix(".json")
                    .tempfile_in(&self.dir)?;
                let (_, destination) = quarantine.keep().map_err(|e| e.error)?;
                crate::state_files::replace(&self.dir.join("pending.json"), &destination)?;
                tracing::warn!(target: "clew::rewind", "invalid pending checkpoint quarantined; normal checkpoints remain available");
                return Ok(());
            }
        };
        let mut m = self.load()?;
        if !m.points.iter().any(|p| p.id == point.id) {
            point.after = if m.git {
                self.capture_git()?
            } else {
                self.capture_paths(point.touched.iter().cloned())?
            };
            point.incomplete = true;
            if !changed_paths(&point.before, &point.after).is_empty() {
                m.points.push(point);
                prune(&mut m);
                self.save(&m)?;
            }
        }
        fs::remove_file(self.dir.join("pending.json"))?;
        Ok(())
    }
    pub fn list(&self) -> io::Result<Vec<RewindPoint>> {
        self.recover_pending()?;
        Ok(self
            .load()?
            .points
            .iter()
            .rev()
            .map(|p| RewindPoint {
                id: p.id.clone(),
                session: p.session.clone(),
                turn: p.turn,
                files: changed_paths(&p.before, &p.after).len(),
                protection: p.protection,
                incomplete: p.incomplete,
            })
            .collect())
    }
    pub fn set_retention(&self, turns: usize) -> io::Result<()> {
        if turns == 0 {
            return Err(error("rewind_retention_must_be_positive"));
        }
        let mut m = self.load()?;
        m.retain = turns;
        prune(&mut m);
        self.save(&m)?;
        self.gc(&m)
    }
    fn plan(&self, id: &str) -> io::Result<(Checkpoint, Images, Images, Vec<String>)> {
        let m = self.load()?;
        let at = m
            .points
            .iter()
            .position(|p| p.id == id)
            .ok_or_else(|| error("rewind_checkpoint_unavailable"))?;
        let selected = &m.points[at];
        let mut target = Images::new();
        let mut expected = Images::new();
        let mut paths = BTreeSet::new();
        let mut gaps = BTreeSet::new();
        let excluded: BTreeSet<_> = m.points[at..]
            .iter()
            .flat_map(|p| p.before.iter().chain(p.after.iter()))
            .filter(|(_, image)| image.blob == SKIPPED_BLOB)
            .map(|(path, _)| path.clone())
            .collect();
        // Rewind a historical point includes later tool changes, but restores
        // only changed paths. Untouched user files are never swept by reset.
        for point in &m.points[at..] {
            for path in changed_paths(&point.before, &point.after) {
                if excluded.contains(&path) {
                    continue;
                }
                if point.incomplete {
                    gaps.insert(path.clone());
                }
                if paths.contains(&path)
                    && !self.same(expected.get(&path), point.before.get(&path))?
                {
                    gaps.insert(path.clone());
                }
                if paths.insert(path.clone()) {
                    let full_baseline = m.git && !selected.protection;
                    let baseline = if full_baseline {
                        selected.before.get(&path)
                    } else {
                        point.before.get(&path)
                    };
                    if full_baseline
                        && point.id != selected.id
                        && !self.same(selected.after.get(&path), point.before.get(&path))?
                    {
                        gaps.insert(path.clone());
                    }
                    if let Some(v) = baseline {
                        target.insert(path.clone(), v.clone());
                    }
                }
                if let Some(v) = point.after.get(&path) {
                    expected.insert(path.clone(), v.clone());
                } else {
                    expected.remove(&path);
                }
            }
        }
        let current = self.capture_paths(paths.iter().cloned())?;
        if current.values().any(|image| image.blob == SKIPPED_BLOB) {
            return Err(error(
                "rewind_file_too_large: current file cannot be safely protected",
            ));
        }
        let mut conflicts = vec![];
        for path in &paths {
            if gaps.contains(path) || !self.same(current.get(path), expected.get(path))? {
                conflicts.push(path.display().to_string());
            }
        }
        Ok((selected.clone(), target, current, conflicts))
    }
    fn preview_images(
        &self,
        id: &str,
        target: &Images,
        current: &Images,
        conflicts: Vec<String>,
        git: bool,
    ) -> io::Result<RewindPreview> {
        let mut preview = RewindPreview {
            id: id.into(),
            conflicts,
            coverage: if git {
                "Git tracked + non-ignored files up to 20 MiB; ignored caches, submodules and larger files excluded"
            } else {
                "Editing-tool files up to 20 MiB only; shell side effects and larger files are not covered"
            }
            .into(),
            ..Default::default()
        };
        for path in target.keys().chain(current.keys()).collect::<BTreeSet<_>>() {
            if target
                .get(path)
                .into_iter()
                .chain(current.get(path))
                .any(|image| image.blob == SKIPPED_BLOB)
            {
                preview.coverage =
                    "Files exceeding 20 MiB are excluded from checkpoints and restore".into();
                continue;
            }
            if self.same(target.get(path), current.get(path))? {
                continue;
            }
            preview.files.push(RewindFile {
                path: path.display().to_string(),
                kind: if !target.contains_key(path) {
                    "delete"
                } else if !current.contains_key(path) {
                    "restore"
                } else {
                    "modify"
                }
                .into(),
            });
            if preview.diff.len() >= MAX_DIFF_BYTES {
                continue;
            }
            let old = current
                .get(path)
                .map(|i| self.bytes(i))
                .transpose()?
                .unwrap_or_default();
            let new = target
                .get(path)
                .map(|i| self.bytes(i))
                .transpose()?
                .unwrap_or_default();
            let old_name = if current.contains_key(path) {
                format!("a/{}", path.display())
            } else {
                "/dev/null".into()
            };
            let new_name = if target.contains_key(path) {
                format!("b/{}", path.display())
            } else {
                "/dev/null".into()
            };
            append_diff(
                &mut preview.diff,
                &format!("diff --git a/{} b/{}\n", path.display(), path.display()),
            );
            let old_mode = current.get(path).map(|i| i.mode).unwrap_or(0);
            let new_mode = target.get(path).map(|i| i.mode).unwrap_or(0);
            if old_mode != new_mode {
                append_diff(
                    &mut preview.diff,
                    &format!("old mode {old_mode:06o}\nnew mode {new_mode:06o}\n"),
                );
            }
            match (std::str::from_utf8(&old), std::str::from_utf8(&new)) {
                (Ok(old), Ok(new))
                    if !old.contains('\0')
                        && !new.contains('\0')
                        && old.len() + new.len() <= MAX_DIFF_INPUT =>
                {
                    let diff = similar::TextDiff::configure()
                        .timeout(Duration::from_millis(100))
                        .diff_lines(old, new)
                        .unified_diff()
                        .context_radius(3)
                        .header(&old_name, &new_name)
                        .to_string();
                    append_diff(&mut preview.diff, &diff);
                }
                _ => append_diff(
                    &mut preview.diff,
                    "Binary or large text content differs; full bytes remain in checkpoint\n",
                ),
            }
        }
        if preview.diff.len() >= MAX_DIFF_BYTES {
            preview
                .diff
                .push_str("\n[Diff preview truncated; file list and restore data are complete]\n");
        }
        preview.token = plan_token(id, target, current)?;
        Ok(preview)
    }
    pub fn preview(&self, id: &str) -> io::Result<RewindPreview> {
        let (_, target, current, conflicts) = self.plan(id)?;
        self.preview_images(id, &target, &current, conflicts, self.load()?.git)
    }
    fn prepare_restore(&self, id: &str, token: &str, overwrite: bool) -> io::Result<RestorePlan> {
        let (selected, target, current, conflicts) = self.plan(id)?;
        if plan_token(id, &target, &current)? != token {
            return Err(error("rewind_preview_changed: preview again"));
        }
        if !conflicts.is_empty() && !overwrite {
            return Err(error(
                "rewind_external_conflicts: confirm overwrite or cancel",
            ));
        }
        Ok(RestorePlan {
            selected,
            target,
            current,
        })
    }
    pub fn restore(&self, id: &str, token: &str, overwrite: bool) -> io::Result<String> {
        self.restore_prepared(self.prepare_restore(id, token, overwrite)?)
    }
    fn restore_prepared(&self, plan: RestorePlan) -> io::Result<String> {
        let RestorePlan {
            selected,
            target,
            current,
        } = plan;
        let mut paths = BTreeSet::new();
        for path in target.keys().chain(current.keys()) {
            if !self.same(target.get(path), current.get(path))? {
                paths.insert(path.clone());
            }
        }
        if paths.is_empty() {
            return Ok(selected.id.clone());
        }
        let target: Images = target
            .into_iter()
            .filter(|(p, _)| paths.contains(p))
            .collect();
        let current: Images = current
            .into_iter()
            .filter(|(p, _)| paths.contains(p))
            .collect();
        for path in &paths {
            self.check_path(path)?;
            // Fork materialization can take time. Recheck current bytes immediately
            // before protection/write, without rebuilding history or unified diff.
            if !self.same(self.image(path)?.as_ref(), current.get(path))? {
                return Err(error("rewind_preview_changed: preview again"));
            }
        }
        let mut m = self.load()?;
        let protection_id = format!(
            "undo-{}",
            format!(
                "{}-{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            )
        );
        // Persist the recovery checkpoint before touching any file. On partial
        // I/O failure its actual after-state is updated and it remains selectable.
        let protection = Checkpoint {
            id: protection_id.clone(),
            session: selected.session.clone(),
            turn: selected.turn,
            before: current.clone(),
            after: target.clone(),
            touched: paths.clone(),
            protection: true,
            incomplete: false,
        };
        m.last_restore = Some(format!(
            "User explicitly restored workspace code to before Turn {} (session {}). Conversation history was retained; historical tool outputs may describe code that is no longer present. Re-read current files before continuing.",
            selected.turn, selected.session
        ));
        m.points.push(protection);
        self.save(&m)?;
        let result = (|| {
            for path in &paths {
                self.write_image(path, target.get(path))?;
            }
            Ok(())
        })();
        let actual = self.capture_paths(paths.iter().cloned())?;
        m.points.last_mut().unwrap().after = actual;
        // After restoring, old future records remain available as independent
        // undo choices, but must not masquerade as subsequent current changes.
        prune(&mut m);
        self.save(&m)?;
        result.map(|()| protection_id)
    }
    fn check_path(&self, path: &Path) -> io::Result<()> {
        let full = if path.is_absolute() {
            path.to_owned()
        } else {
            self.root.join(path)
        };
        if path
            .components()
            .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(error("rewind_invalid_path"));
        }
        let mut parent = full.parent();
        while let Some(p) = parent {
            if p == self.root {
                break;
            }
            if let Ok(m) = fs::symlink_metadata(p)
                && (m.file_type().is_symlink() || !m.is_dir())
            {
                return Err(error(format!("rewind_parent_changed: {}", p.display())));
            }
            parent = p.parent();
        }
        Ok(())
    }
    fn write_image(&self, path: &Path, image: Option<&Image>) -> io::Result<()> {
        self.check_path(path)?;
        let full = if path.is_absolute() {
            path.to_owned()
        } else {
            self.root.join(path)
        };
        if let Some(image) = image {
            if image.mode == 0o160000 {
                return Err(error("rewind_submodule_requires_manual_restore"));
            }
            let bytes = self.bytes(image)?;
            fs::create_dir_all(
                full.parent()
                    .ok_or_else(|| error("rewind_missing_parent"))?,
            )?;
            if fs::symlink_metadata(&full).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
            {
                return Err(error("rewind_directory_collision"));
            }
            if image.mode == 0o120000 {
                // Prepare the replacement before moving the original. Windows without
                // symlink privilege must never lose the old file on a failed restore.
                let staging = tempfile::tempdir_in(
                    full.parent()
                        .ok_or_else(|| error("rewind_missing_parent"))?,
                )?;
                let link = staging.path().join("link");
                let target = path_from_bytes(&bytes);
                #[cfg(unix)]
                std::os::unix::fs::symlink(&target, &link)?;
                #[cfg(windows)]
                {
                    let directory = image.directory_link
                        || full.parent().unwrap_or(&self.root).join(&target).is_dir();
                    let result = if directory {
                        std::os::windows::fs::symlink_dir(&target, &link)
                    } else {
                        std::os::windows::fs::symlink_file(&target, &link)
                    };
                    result.map_err(|e| if e.raw_os_error() == Some(1314) {
                        error("rewind_symlink_privilege_required: enable Windows Developer Mode or restore the link manually; original preserved")
                    } else { e })?;
                }
                let backup = staging.path().join("previous");
                let existed = fs::symlink_metadata(&full).is_ok();
                if existed {
                    fs::rename(&full, &backup)?;
                }
                if let Err(e) = fs::rename(&link, &full) {
                    if existed {
                        if fs::rename(&backup, &full).is_err() {
                            let retained = staging.keep();
                            tracing::warn!(target: "clew::rewind", path = %retained.display(), "link restore backup retained after rollback failure");
                            return Err(error("rewind_restore_backup_retained"));
                        }
                    }
                    return Err(e);
                }
            } else {
                atomic(&full, &bytes)?;
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&full, fs::Permissions::from_mode(image.mode & 0o777))?;
                }
            }
        } else {
            #[cfg(windows)]
            let removal = if fs::symlink_metadata(&full)
                .is_ok_and(|m| m.file_type().is_symlink() && m.is_dir())
            {
                fs::remove_dir(&full)
            } else {
                fs::remove_file(&full)
            };
            #[cfg(not(windows))]
            let removal = fs::remove_file(&full);
            match removal {
                Ok(()) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}
fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(error("rewind_file_too_large"));
    }
    Ok(bytes)
}
struct RestorePlan {
    selected: Checkpoint,
    target: Images,
    current: Images,
}
fn plan_token(id: &str, target: &Images, current: &Images) -> io::Result<String> {
    Ok(hash(&serde_json::to_vec(&(id, target, current))?))
}
fn append_diff(output: &mut String, text: &str) {
    let mut end = text.len().min(MAX_DIFF_BYTES.saturating_sub(output.len()));
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    output.push_str(&text[..end]);
}
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        std::ffi::OsString::from_vec(bytes.to_vec()).into()
    }
    #[cfg(not(unix))]
    {
        String::from_utf8_lossy(bytes).into_owned().into()
    }
}
fn changed_paths(a: &Images, b: &Images) -> BTreeSet<PathBuf> {
    a.keys()
        .chain(b.keys())
        .filter(|p| {
            a.get(*p)
                .into_iter()
                .chain(b.get(*p))
                .all(|i| i.blob != SKIPPED_BLOB)
        })
        .filter(|p| a.get(*p) != b.get(*p))
        .cloned()
        .collect()
}
fn prune(m: &mut Manifest) {
    if m.points.len() > m.retain {
        m.points.drain(..m.points.len() - m.retain);
    }
}
fn key(thread: &str, session: &str, turn: u64) -> (String, String, u64) {
    (thread.into(), session.into(), turn)
}
/// Held for the entire task; removal on drop prevents late edits joining a new Turn.
pub struct TurnCheckpoint {
    pub notice: Option<String>,
    key: (String, String, u64),
}
impl TurnCheckpoint {
    pub fn begin(
        path: &Path,
        root: &Path,
        thread: &str,
        session: &str,
        turn: u64,
    ) -> io::Result<Self> {
        let store = RewindStore::new(path, root);
        store.recover_pending()?;
        let m = store.load()?;
        let before = if m.git {
            store.capture_git()?
        } else {
            Images::new()
        };
        let point = Checkpoint {
            id: format!("{}-{turn}", hash(session.as_bytes())),
            session: session.into(),
            turn,
            before,
            after: Images::new(),
            touched: BTreeSet::new(),
            protection: false,
            incomplete: false,
        };
        fs::create_dir_all(&store.dir)?;
        atomic(
            &store.dir.join("pending.json"),
            &serde_json::to_vec(&point)?,
        )?;
        let k = key(thread, session, turn);
        active()
            .lock()
            .unwrap()
            .insert(k.clone(), Arc::new(Mutex::new(Active { store, point })));
        Ok(Self {
            key: k,
            notice: m.last_restore,
        })
    }
    /// A successful task has consumed the injected reminder. Failed or cancelled
    /// tasks leave it available for retry, and an intervening restore is not lost.
    pub(crate) fn acknowledge_notice(&self) -> io::Result<()> {
        let Some(notice) = &self.notice else {
            return Ok(());
        };
        let handle = active().lock().unwrap().get(&self.key).cloned();
        if let Some(handle) = handle {
            let a = handle.lock().unwrap();
            let mut m = a.store.load()?;
            if m.last_restore.as_ref() == Some(notice) {
                m.last_restore = None;
                a.store.save(&m)?;
            }
        }
        Ok(())
    }
    pub fn finish(&self) -> io::Result<()> {
        let handle = active().lock().unwrap().get(&self.key).cloned();
        if let Some(handle) = handle {
            let mut a = handle.lock().unwrap();
            let mut m = a.store.load()?;
            a.point.after = if m.git {
                a.store.capture_git()?
            } else {
                a.store.capture_paths(a.point.touched.iter().cloned())?
            };
            if !changed_paths(&a.point.before, &a.point.after).is_empty() {
                m.points.push(a.point.clone());
                prune(&mut m);
                m.checkpoints_since_gc = m.checkpoints_since_gc.saturating_add(1);
                a.store.save(&m)?;
            }
            let _ = fs::remove_file(a.store.dir.join("pending.json"));
            if m.checkpoints_since_gc >= 32 {
                a.store.gc(&m)?;
                m.checkpoints_since_gc = 0;
                a.store.save(&m)?;
            }
        }
        Ok(())
    }
}
impl Drop for TurnCheckpoint {
    fn drop(&mut self) {
        active().lock().unwrap().remove(&self.key);
    }
}
pub(crate) fn before_edit(thread: &str, session: &str, turn: u64, path: &Path) -> io::Result<()> {
    let handle = active()
        .lock()
        .unwrap()
        .get(&key(thread, session, turn))
        .cloned();
    if let Some(handle) = handle {
        let mut a = handle.lock().unwrap();
        if a.store.load()?.git {
            return Ok(());
        }
        let path = path.strip_prefix(&a.store.root).unwrap_or(path).to_owned();
        if a.point.touched.insert(path.clone()) {
            if let Some(image) = a.store.image(&path)? {
                a.point.before.insert(path, image);
            }
            atomic(
                &a.store.dir.join("pending.json"),
                &serde_json::to_vec(&a.point)?,
            )?;
        }
    }
    Ok(())
}
pub fn current_diff(thread: &str, session: &str, turn: u64) -> io::Result<RewindPreview> {
    let handle = active()
        .lock()
        .unwrap()
        .get(&key(thread, session, turn))
        .cloned();
    let Some(handle) = handle else {
        return Err(error("rewind_checkpoint_unavailable"));
    };
    let a = handle.lock().unwrap();
    let git = a.store.load()?.git;
    let current = if git {
        a.store.capture_git()?
    } else {
        a.store.capture_paths(a.point.touched.iter().cloned())?
    };
    let preview = a
        .store
        .preview_images(&a.point.id, &current, &a.point.before, vec![], git)?;
    Ok(preview)
}

#[cfg(test)]
mod tests;
