use crate::permissions::EffectivePermissions;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::Read,
    path::{Component, Path, PathBuf},
    time::SystemTime,
};

const TEXT_BYTES: usize = 256 * 1024;
const IMAGE_SOURCE_BYTES: usize = 5 * 1024 * 1024;
const UNAVAILABLE: &str = "target_unavailable";
// XNU sys/stat.h: dataless File Provider objects may hydrate on open.
#[cfg(target_os = "macos")]
const MAC_DATALESS: u32 = 0x4000_0000;
const EXACT_PATH: &str = "external_exact_local_path_required";

pub(super) fn snapshot(
    input: &str,
    line: Option<u32>,
    permissions: &EffectivePermissions,
    is_current: impl Fn() -> bool,
) -> Result<Value, &'static str> {
    if !is_current() {
        return Err("display_cancelled");
    }
    let path = exact_path(input).ok_or(EXACT_PATH)?;
    if !permissions.can_read(path) {
        return Err(UNAVAILABLE);
    }
    if permissions.contains_workspace_path(path) {
        return Err("workspace_file_use_relative_path");
    }
    let extension = path
        .extension()
        .and_then(|v| v.to_str())
        .map(str::to_ascii_lowercase);
    let format = match extension.as_deref() {
        Some(
            "txt" | "log" | "md" | "markdown" | "rst" | "adoc" | "csv" | "tsv" | "json" | "jsonl"
            | "html" | "htm",
        ) => Format::Text,
        Some("png") => Format::Png,
        Some("jpg" | "jpeg") => Format::Jpeg,
        _ => return Err("external_preview_format_unsupported"),
    };
    if line.is_some() && format != Format::Text {
        return Err("line_unavailable");
    }
    let limit = if format == Format::Text {
        TEXT_BYTES
    } else {
        IMAGE_SOURCE_BYTES
    };
    let SnapshotBytes { canonical, bytes } = read_exact_local(
        path,
        permissions,
        limit,
        "external_preview_too_large",
        &is_current,
        |path| {
            if permissions.contains_workspace_path(path) {
                Err("workspace_file_use_relative_path")
            } else {
                Ok(())
            }
        },
    )?;
    let size = bytes.len();
    let preview = match format {
        Format::Text => {
            let text =
                String::from_utf8(bytes).map_err(|_| "external_preview_format_unsupported")?;
            if text.contains('\0') {
                return Err("external_preview_format_unsupported");
            }
            if line.is_some_and(|n| n == 0 || n as usize > source_line_count(&text)) {
                return Err("line_unavailable");
            }
            json!({"kind":"text","text":text,"size":size})
        }
        Format::Png | Format::Jpeg => {
            let expected = if format == Format::Png {
                b"\x89PNG\r\n\x1a\n".as_slice()
            } else {
                b"\xff\xd8\xff".as_slice()
            };
            if !bytes.starts_with(expected) {
                return Err("external_preview_format_unsupported");
            }
            // Reuse the existing bounded decoder, pixel limits and metadata-free
            // raster output. This path does not create an attachment or send to a model.
            let image = crate::user_image::PreparedUserImage::prepare(&bytes)
                .map_err(|error| error.code())?;
            json!({"kind":"image","data":image.data_url(),"size":size})
        }
    };
    let name = display_name(path).ok_or(EXACT_PATH)?;
    let key = snapshot_id(&canonical);
    Ok(
        json!({"kind":"external_file","snapshot_id":key,"snapshot":{"name":name,"preview":preview},"line":line}),
    )
}

pub(super) struct SnapshotBytes {
    pub(super) canonical: PathBuf,
    pub(super) bytes: Vec<u8>,
}

/// Freeze a single named physical object under the existing two-point read
/// check. A caller may narrow both the named and verified paths, never widen
/// permissions. The check follows no links and leaves no reusable handle.
pub(super) fn read_exact_local(
    path: &Path,
    permissions: &EffectivePermissions,
    limit: usize,
    too_large: &'static str,
    is_current: &impl Fn() -> bool,
    check_scope: impl Fn(&Path) -> Result<(), &'static str>,
) -> Result<SnapshotBytes, &'static str> {
    if !is_current() {
        return Err("display_cancelled");
    }
    let path = exact_path(path.to_str().ok_or(EXACT_PATH)?).ok_or(EXACT_PATH)?;
    if !permissions.can_read(path) {
        return Err(UNAVAILABLE);
    }
    check_scope(path)?;
    let (mut opened, _parents) = open_direct(path)?;
    let before = stamp(&opened)?;
    let canonical = canonical_path(&opened)?;
    if !permissions.can_read(&canonical) {
        return Err(UNAVAILABLE);
    }
    check_scope(&canonical)?;
    if before.size > limit as u64 {
        return Err(too_large);
    }
    if !is_current() {
        return Err("display_cancelled");
    }
    let mut bytes = Vec::new();
    (&mut opened)
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNAVAILABLE)?;
    if bytes.len() as u64 != before.size || stamp(&opened)? != before {
        return Err(UNAVAILABLE);
    }
    // Reopen the name without following links and check the exact object
    // again before passing along these frozen bytes.
    if stamp(&open_direct(path)?.0)? != before || canonical_path(&opened)? != canonical {
        return Err(UNAVAILABLE);
    }
    if !is_current() {
        return Err("display_cancelled");
    }
    Ok(SnapshotBytes { canonical, bytes })
}

pub(super) fn display_name(path: &Path) -> Option<String> {
    Some(
        path.file_name()?
            .to_str()?
            .chars()
            .map(|c| match c {
                '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}' => '�',
                _ => c,
            })
            .collect(),
    )
}

/// A stable reuse key for the same file within one owner, not an authority.
pub(super) fn snapshot_id(canonical: &Path) -> String {
    let hash = ring::digest::digest(
        &ring::digest::SHA256,
        canonical.as_os_str().as_encoded_bytes(),
    );
    hash.as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn source_line_count(text: &str) -> usize {
    // Match the Workbench's CRLF, CR and LF source viewer, including a
    // trailing empty line. The snapshot, not the mutable path, owns the line.
    let data = text.as_bytes();
    1 + data
        .iter()
        .enumerate()
        .filter(|(i, b)| **b == b'\n' || (**b == b'\r' && data.get(i + 1) != Some(&b'\n')))
        .count()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Png,
    Jpeg,
}

fn exact_path(input: &str) -> Option<&Path> {
    let path = Path::new(input);
    if input.len() > 4096 || !path.is_absolute() || input.chars().any(char::is_control) {
        return None;
    }
    #[cfg(windows)]
    {
        use std::path::Prefix;
        if !matches!(path.components().next(), Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_)))
        {
            return None;
        }
        // No UNC/device paths, alternate data streams, ambiguous Win32 names
        // or trailing-dot/space aliases. A normal Unicode drive letter path is fine.
        if input[2..].contains(':') {
            return None;
        }
    }
    #[cfg(not(windows))]
    if input.contains(['\\', ':']) || input.starts_with("//") {
        return None;
    }
    let names = if cfg!(windows) { &input[2..] } else { input };
    if names.split(std::path::is_separator).any(|v| {
        matches!(v, "." | "..") || (cfg!(windows) && (v.ends_with(['.', ' ']) || windows_device(v)))
    }) || path.file_name().is_none()
    {
        return None;
    }
    Some(path)
}

fn windows_device(segment: &str) -> bool {
    let stem = segment
        .split('.')
        .next()
        .unwrap_or(segment)
        .trim_end()
        .to_ascii_uppercase();
    matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|p| {
        stem.strip_prefix(p).is_some_and(|v| {
            matches!(
                v,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    })
}

#[derive(PartialEq, Eq)]
struct Stamp {
    volume: u64,
    object: u64,
    size: u64,
    modified: SystemTime,
    changed: Option<(i64, i64)>,
}

fn canonical_path(file: &File) -> Result<PathBuf, &'static str> {
    let path = handle_path(file).ok_or(EXACT_PATH)?;
    if exact_path(path.to_str().ok_or(EXACT_PATH)?).is_none() {
        return Err(EXACT_PATH);
    }
    Ok(path)
}

#[cfg(target_os = "macos")]
fn handle_path(file: &File) -> Option<PathBuf> {
    use std::{
        ffi::CStr,
        os::{fd::AsRawFd, unix::ffi::OsStrExt},
    };
    let mut path = [0_u8; libc::PATH_MAX as usize];
    // SAFETY: F_GETPATH writes a NUL-terminated path at most PATH_MAX bytes.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETPATH, path.as_mut_ptr()) } < 0 {
        return None;
    }
    let name = CStr::from_bytes_until_nul(&path).ok()?;
    Some(std::ffi::OsStr::from_bytes(name.to_bytes()).into())
}

#[cfg(target_os = "linux")]
fn handle_path(file: &File) -> Option<PathBuf> {
    use std::os::fd::AsRawFd;
    std::fs::read_link(format!("/proc/self/fd/{}", file.as_raw_fd())).ok()
}

#[cfg(windows)]
fn handle_path(file: &File) -> Option<PathBuf> {
    use std::os::windows::{ffi::OsStringExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut buffer = [0_u16; 4096];
    // SAFETY: GetFinalPathNameByHandleW writes at most the buffer length.
    let count = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            0,
        )
    } as usize;
    if count == 0 || count >= buffer.len() {
        return None;
    }
    let raw = PathBuf::from(std::ffi::OsString::from_wide(&buffer[..count]));
    Some(dunce::simplified(&raw).to_path_buf())
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn handle_path(_: &File) -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn open_direct(path: &Path) -> Result<(File, Vec<File>), &'static str> {
    use std::{
        ffi::CString,
        os::{
            fd::{AsRawFd, FromRawFd},
            unix::ffi::OsStrExt,
        },
    };
    let mut parent = File::open("/").map_err(|_| UNAVAILABLE)?;
    let mut components = path.components().peekable();
    if components.next() != Some(Component::RootDir) {
        return Err(EXACT_PATH);
    }
    while let Some(Component::Normal(name)) = components.next() {
        let name = CString::new(name.as_bytes()).map_err(|_| EXACT_PATH)?;
        let dir = components.peek().is_some();
        if !dir {
            let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
            // SAFETY: arguments are a live parent descriptor and a single C name;
            // fstatat fills the stat structure on success without following links.
            if unsafe {
                libc::fstatat(
                    parent.as_raw_fd(),
                    name.as_ptr(),
                    info.as_mut_ptr(),
                    libc::AT_SYMLINK_NOFOLLOW,
                )
            } != 0
            {
                return Err(UNAVAILABLE);
            }
            let info = unsafe { info.assume_init() };
            if info.st_mode & libc::S_IFMT != libc::S_IFREG {
                return Err(EXACT_PATH);
            }
            #[cfg(target_os = "macos")]
            if info.st_flags & MAC_DATALESS != 0 {
                return Err(EXACT_PATH);
            }
        }
        let flags = libc::O_RDONLY
            | libc::O_NOFOLLOW
            | libc::O_NONBLOCK
            | libc::O_CLOEXEC
            | if dir { libc::O_DIRECTORY } else { 0 };
        // SAFETY: owns an open parent; the component is a single NUL-terminated
        // name and no creating flags are used.
        let fd = unsafe { libc::openat(parent.as_raw_fd(), name.as_ptr(), flags) };
        if fd < 0 {
            let io = std::io::Error::last_os_error();
            return Err(match io.raw_os_error() {
                Some(libc::ELOOP | libc::ENOTDIR) => EXACT_PATH,
                _ => UNAVAILABLE,
            });
        }
        // SAFETY: openat returned a unique descriptor with close-on-exec.
        let file = unsafe { File::from_raw_fd(fd) };
        if !is_local(&file) {
            return Err(EXACT_PATH);
        }
        if !dir {
            return Ok((file, Vec::new()));
        }
        parent = file;
    }
    Err(EXACT_PATH)
}

#[cfg(unix)]
fn stamp(file: &File) -> Result<Stamp, &'static str> {
    use std::os::unix::fs::MetadataExt;
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    if !meta.is_file() || meta.nlink() != 1 {
        return Err(EXACT_PATH);
    }
    #[cfg(target_os = "macos")]
    {
        use std::os::fd::AsRawFd;

        let mut info = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: initialized by fstat on success; the borrowed descriptor is valid.
        if unsafe { libc::fstat(file.as_raw_fd(), info.as_mut_ptr()) } != 0
            || unsafe { info.assume_init() }.st_flags & MAC_DATALESS != 0
        {
            return Err(EXACT_PATH);
        }
    }
    Ok(Stamp {
        volume: meta.dev(),
        object: meta.ino(),
        size: meta.len(),
        modified: meta.modified().map_err(|_| UNAVAILABLE)?,
        changed: Some((meta.ctime(), meta.ctime_nsec())),
    })
}

#[cfg(unix)]
fn is_local(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    let mut info = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: initialized by fstatfs on success; the borrowed descriptor is valid.
    if unsafe { libc::fstatfs(file.as_raw_fd(), info.as_mut_ptr()) } != 0 {
        return false;
    }
    // SAFETY: successful fstatfs initialized the struct.
    let info = unsafe { info.assume_init() };
    #[cfg(target_os = "macos")]
    return info.f_flags & libc::MNT_LOCAL as u32 != 0;
    #[cfg(target_os = "linux")]
    {
        // Linux has no generic trustworthy MNT_LOCAL flag. Keep to known
        // native local filesystems, not FUSE, overlay, NFS, SMB or procfs.
        matches!(
            info.f_type as u64,
            0xef53 | 0x58465342 | 0x9123683e | 0x01021994 | 0xf2f52010 | 0x2fc12fc1
        )
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        let _ = info;
        false
    }
}

#[cfg(windows)]
fn open_direct(path: &Path) -> Result<(File, Vec<File>), &'static str> {
    use std::{
        fs::OpenOptions,
        os::windows::{
            ffi::OsStrExt,
            fs::{MetadataExt, OpenOptionsExt},
        },
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, GetDriveTypeW,
    };
    let mut components = path.components();
    let Some(Component::Prefix(drive)) = components.next() else {
        return Err(EXACT_PATH);
    };
    if components.next() != Some(Component::RootDir) {
        return Err(EXACT_PATH);
    }
    let mut target = PathBuf::from(drive.as_os_str());
    target.push("\\");
    let root: Vec<_> = target.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: root is one drive-letter root, encoded as a NUL-terminated wide string.
    const DRIVE_FIXED: u32 = 3;
    if unsafe { GetDriveTypeW(root.as_ptr()) } != DRIVE_FIXED {
        return Err(EXACT_PATH);
    }
    let mut parents = Vec::new();
    let mut components = components.peekable();
    while let Some(Component::Normal(name)) = components.next() {
        target.push(name);
        let directory = components.peek().is_some();
        let mut options = OpenOptions::new();
        options.read(true).share_mode(FILE_SHARE_READ).custom_flags(
            FILE_FLAG_OPEN_REPARSE_POINT
                | if directory {
                    FILE_FLAG_BACKUP_SEMANTICS
                } else {
                    0
                },
        );
        let file = options.open(&target).map_err(|_| UNAVAILABLE)?;
        let m = file.metadata().map_err(|_| UNAVAILABLE)?;
        if m.file_attributes()
            & (FILE_ATTRIBUTE_REPARSE_POINT
                | FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS)
            != 0
            || (directory && !m.is_dir())
        {
            return Err(EXACT_PATH);
        }
        if !directory {
            return Ok((file, parents));
        }
        // Parent handles deny sharing DELETE and WRITE through the snapshot.
        parents.push(file);
    }
    Err(EXACT_PATH)
}

#[cfg(windows)]
fn stamp(file: &File) -> Result<Stamp, &'static str> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_TYPE_DISK, GetFileInformationByHandle, GetFileType,
    };
    let meta = file.metadata().map_err(|_| UNAVAILABLE)?;
    let handle = file.as_raw_handle();
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: handle stays live, and info is writable for the complete result.
    if !meta.is_file()
        || unsafe { GetFileType(handle) } != FILE_TYPE_DISK
        || unsafe { GetFileInformationByHandle(handle, &mut info) } == 0
        || info.nNumberOfLinks != 1
    {
        return Err(EXACT_PATH);
    }
    Ok(Stamp {
        volume: u64::from(info.dwVolumeSerialNumber),
        object: u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow),
        size: meta.len(),
        modified: meta.modified().map_err(|_| UNAVAILABLE)?,
        changed: None,
    })
}

#[cfg(not(any(unix, windows)))]
fn open_direct(_path: &Path) -> Result<(File, Vec<File>), &'static str> {
    Err(EXACT_PATH)
}
#[cfg(not(any(unix, windows)))]
fn stamp(_file: &File) -> Result<Stamp, &'static str> {
    Err(EXACT_PATH)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(target_os = "macos", windows))]
    use std::fs;

    #[test]
    fn external_preview_line_and_file_name_grammar() {
        assert_eq!(source_line_count("a\r\nb\rc\n"), 4);
        assert!(exact_path("../other.log").is_none());
        assert!(exact_path("file:///private/report.log").is_none());
        assert!(exact_path("//remote/share/report.log").is_none());
        #[cfg(windows)]
        {
            assert!(exact_path(r"C:\Users\中文 报告.html").is_some());
            assert!(exact_path(r"C:\Users\ads.html:secret").is_none());
            assert!(exact_path(r"C:\Users\COM¹.log").is_none());
            assert!(exact_path(r"\\?\C:\Users\report.log").is_none());
        }
        #[cfg(unix)]
        {
            assert!(exact_path("/fixture/中文 报告.html").is_some());
            assert!(exact_path("/fixture/../else.log").is_none());
        }
    }

    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn external_preview_envelopes_bound_bytes_and_retire_unsafe_files() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let repository = root.join("repo");
        fs::create_dir(&repository).unwrap();
        let permissions = crate::permissions::PermissionSettings::default()
            .resolve(&repository, &[])
            .unwrap();
        let read = |path: &Path| snapshot(direct_string(path), None, &permissions, || true);
        let plain = root.join("a.log");
        fs::write(&plain, "fixture").unwrap();
        let alias = root.join("alias.log");
        fs::hard_link(&plain, &alias).unwrap();
        assert_eq!(read(&alias).unwrap_err(), EXACT_PATH);
        let oversized = root.join("big.log");
        fs::File::create(&oversized)
            .unwrap()
            .set_len((TEXT_BYTES + 1) as u64)
            .unwrap();
        assert_eq!(read(&oversized).unwrap_err(), "external_preview_too_large");
        let malformed = root.join("minted.png");
        fs::write(&malformed, b"\x89PNG\r\n\x1a\nnot a raster").unwrap();
        assert!(read(&malformed).is_err());
    }

    #[cfg(any(target_os = "macos", windows))]
    fn direct_string(path: &Path) -> &str {
        #[cfg(windows)]
        let path = dunce::simplified(path);
        path.to_str().unwrap()
    }

    // A real local volume is required. Linux containers can be intentionally
    // outside this policy (overlay and FUSE), so exercise the parser there
    // and the filesystem path on the Windows and Mac target platforms.
    #[cfg(any(target_os = "macos", windows))]
    #[test]
    fn desktop_external_snapshot_of_exact_unicode_path_is_inert_and_path_scoped() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let repo = root.join("workspace");
        fs::create_dir(&repo).unwrap();
        let report = root.join("验收 报告.html");
        let other = root.join("同样内容.html");
        let denied = root.join("不允许.html");
        let text = "<script>neverRun()</script>\r\nline two\rline three\n";
        for path in [&report, &other, &denied] {
            fs::write(path, text).unwrap();
        }
        let permission = crate::permissions::PermissionSettings {
            denied: vec![denied.clone()],
            ..Default::default()
        }
        .resolve(&repo, &[])
        .unwrap();
        let result = snapshot(direct_string(&report), Some(2), &permission, || true).unwrap();
        assert_eq!(result["snapshot"]["name"], "验收 报告.html");
        assert_eq!(result["snapshot"]["preview"]["kind"], "text");
        assert_eq!(result["snapshot"]["preview"]["text"], text);
        assert!(!result.to_string().contains(root.to_str().unwrap()));
        let other = snapshot(direct_string(&other), None, &permission, || true).unwrap();
        assert_ne!(other["snapshot_id"], result["snapshot_id"]);
        assert!(snapshot(direct_string(&denied), None, &permission, || true).is_err());
        assert!(snapshot(direct_string(&report), Some(9), &permission, || true).is_err());
        assert!(snapshot(direct_string(&report), Some(4), &permission, || true).is_ok());
        assert_eq!(
            snapshot(direct_string(&report), None, &permission, || false).unwrap_err(),
            "display_cancelled"
        );
        assert_eq!(
            snapshot(
                direct_string(&repo.join("inside.log")),
                None,
                &permission,
                || true
            )
            .unwrap_err(),
            "workspace_file_use_relative_path"
        );
    }
}
