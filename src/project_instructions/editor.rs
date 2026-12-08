//! Desktop editor for the application's own global rule file, not project files.
use crate::{local_data_root::LocalDataRoot, state_files};
use serde::Serialize;
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

type Result<T> = std::result::Result<T, &'static str>;
const UNREADABLE: &str = "global_rules_unreadable";
const INVALID: &str = "global_rules_invalid";
const PROTECTED: &str = "global_rules_protected";
const WRITE_FAILED: &str = "global_rules_write_failed";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GlobalRuleFile {
    #[serde(serialize_with = "serialize_display_path")]
    pub path: PathBuf,
    pub content: String,
    pub version: String,
    pub exists: bool,
    pub active: bool,
}

fn serialize_display_path<S>(path: &Path, serializer: S) -> std::result::Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    serializer.serialize_str(&path.to_string_lossy())
}

fn root_dir(root: &LocalDataRoot) -> Result<PathBuf> {
    let path = root.path();
    if !path.is_absolute() {
        return Err(PROTECTED);
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_dir() || meta.file_type().is_symlink() => Err(PROTECTED),
        Ok(_) => fs::canonicalize(path).map_err(|_| UNREADABLE),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            state_files::canonicalize_with_missing_tail(path).map_err(|_| UNREADABLE)
        }
        Err(_) => Err(UNREADABLE),
    }
}

fn read_file(path: &Path) -> Result<Option<String>> {
    let file = match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => return Err(PROTECTED),
        // The runtime likewise ignores non-files when selecting a candidate.
        Ok(meta) if !meta.is_file() => return Ok(None),
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(UNREADABLE),
        Ok(_) => {
            let mut options = OpenOptions::new();
            options.read(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;
                options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
            }
            options.open(path).map_err(|_| UNREADABLE)?
        }
    };
    let meta = file.metadata().map_err(|_| UNREADABLE)?;
    if !meta.is_file() || meta.file_type().is_symlink() {
        return Err(PROTECTED);
    }
    let mut bytes = Vec::new();
    file.take(super::GLOBAL_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| UNREADABLE)?;
    if bytes.len() > super::GLOBAL_BYTES {
        return Err(INVALID);
    }
    super::decode(path, &bytes, false)
        .map(Some)
        .map_err(|_| INVALID)
}

fn describe(path: PathBuf, content: Option<String>) -> GlobalRuleFile {
    let mut digest = ring::digest::Context::new(&ring::digest::SHA256);
    let exists = content.is_some();
    let content = content.unwrap_or_default();
    digest.update(path.as_os_str().as_encoded_bytes());
    digest.update(&[0, u8::from(exists)]);
    digest.update(content.as_bytes());
    let active = !content.trim().is_empty();
    GlobalRuleFile {
        path,
        content,
        version: digest
            .finish()
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect(),
        exists,
        active,
    }
}

fn current(root: &Path) -> Result<GlobalRuleFile> {
    // Use the runtime's exact ordered candidate names and blank fallback rule.
    let [override_name, default_name] = super::FILENAMES;
    let override_path = root.join(override_name);
    if let Some(content) = read_file(&override_path)?
        && !content.trim().is_empty()
    {
        return Ok(describe(override_path, Some(content)));
    }
    let path = root.join(default_name);
    let content = read_file(&path)?;
    Ok(describe(path, content))
}

pub fn read(root: &LocalDataRoot) -> Result<GlobalRuleFile> {
    current(&root_dir(root)?)
}

fn regular_destination(path: &Path) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() || meta.file_type().is_symlink() => Err(PROTECTED),
        Ok(meta) if meta.permissions().readonly() => Err(WRITE_FAILED),
        Ok(_) => Ok(()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        Err(_) => Err(WRITE_FAILED),
    }
}

pub fn save(root: &LocalDataRoot, expected: &str, text: &str) -> Result<GlobalRuleFile> {
    if text.len() > super::GLOBAL_BYTES || text.contains('\0') {
        return Err(INVALID);
    }
    let directory = root_dir(root)?;
    let initial = current(&directory)?;
    if initial.version != expected {
        return Err("version_conflict");
    }
    regular_destination(&initial.path)?;
    fs::create_dir_all(&directory).map_err(|_| WRITE_FAILED)?;
    if root_dir(root)? != directory {
        return Err(PROTECTED);
    }
    let lock_anchor = directory.join(super::FILENAMES[1]);
    regular_destination(&crate::thread_store::thread_lock_path(&lock_anchor))?;
    let _lock = crate::thread_store::acquire_thread_lock(&lock_anchor).map_err(|_| "busy")?;

    let mut bytes = [0; 16];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes)
        .map_err(|_| WRITE_FAILED)?;
    let suffix: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let temporary = directory.join(format!(".global-rules-{suffix}.tmp"));
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file: File = options.open(&temporary).map_err(|_| WRITE_FAILED)?;
    let prepared = file
        .write_all(text.as_bytes())
        .and_then(|_| file.sync_all());
    drop(file);
    let result = (|| {
        prepared.map_err(|_| WRITE_FAILED)?;
        if root_dir(root)? != directory || current(&directory)?.version != expected {
            return Err("version_conflict");
        }
        regular_destination(&initial.path)?;
        // Clearing an effective override may reveal a previously hidden file.
        // Detect a broken fallback before saving instead of making the next run fail.
        if initial.path.file_name() == Some(super::FILENAMES[0].as_ref()) && text.trim().is_empty()
        {
            read_file(&directory.join(super::FILENAMES[1]))?;
        }
        state_files::replace(&temporary, &initial.path).map_err(|_| WRITE_FAILED)?;
        current(&directory).map_err(|_| "global_rules_saved_reload")
    })();
    if result.is_err() {
        let _ = fs::remove_file(temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_creates_normal_and_enforces_expected_revision() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path().join(".clew"));
        let first = read(&root).unwrap();
        assert!(!root.path().exists());
        assert!(first.path.ends_with("AGENTS.md"));
        assert!(!first.exists && !first.active);
        let saved = save(&root, &first.version, "中文\nA\n").unwrap();
        assert!(saved.exists && saved.active);
        assert_eq!(fs::read_to_string(&saved.path).unwrap(), "中文\nA\n");
        fs::write(&saved.path, "external").unwrap();
        assert_eq!(
            save(&root, &saved.version, "stale").err(),
            Some("version_conflict")
        );
        assert_eq!(read(&root).unwrap().content, "external");
    }

    #[test]
    fn override_fingerprint_and_empty_fallback_follow_runtime_choice() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        fs::write(temp.path().join("AGENTS.md"), "ordinary").unwrap();
        let first = read(&root).unwrap();
        let over = temp.path().join("AGENTS.override.md");
        fs::write(&over, "over").unwrap();
        assert_eq!(
            save(&root, &first.version, "not saved").err(),
            Some("version_conflict")
        );
        let current = read(&root).unwrap();
        assert_eq!(current.path, over.canonicalize().unwrap());
        let saved = save(&root, &current.version, "edited").unwrap();
        assert_eq!(fs::read_to_string(&over).unwrap(), "edited");
        let fallback = save(&root, &saved.version, "").unwrap();
        assert!(fallback.path.ends_with("AGENTS.md"));
        assert!(fallback.active);
        assert_eq!(fallback.content, "ordinary");
        assert_eq!(fs::read_to_string(over).unwrap(), "");
    }

    #[test]
    fn invalid_or_unwritable_file_is_not_silently_replaced() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let first = read(&root).unwrap();
        assert_eq!(
            save(
                &root,
                &first.version,
                &"x".repeat(super::super::GLOBAL_BYTES + 1)
            )
            .err(),
            Some(INVALID)
        );
        assert_eq!(save(&root, &first.version, "\0").err(), Some(INVALID));
        let path = temp.path().join("AGENTS.md");
        fs::create_dir(&path).unwrap();
        assert_eq!(
            save(&root, &first.version, "not written").err(),
            Some(PROTECTED)
        );
        assert!(path.is_dir());
        fs::remove_dir(&path).unwrap();
        fs::write(&path, [0xff]).unwrap();
        assert_eq!(read(&root).err(), Some(INVALID));
        assert_eq!(fs::read(path).unwrap(), [0xff]);
    }

    #[test]
    fn blanking_override_cannot_expose_a_known_unreadable_fallback() {
        let temp = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(temp.path());
        let over = temp.path().join("AGENTS.override.md");
        fs::write(&over, "active").unwrap();
        fs::write(temp.path().join("AGENTS.md"), [0xff]).unwrap();
        let existing = read(&root).unwrap();
        assert_eq!(save(&root, &existing.version, "").err(), Some(INVALID));
        assert_eq!(fs::read_to_string(over).unwrap(), "active");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_left_untouched() {
        let temp = tempfile::tempdir().unwrap();
        let data = temp.path().join("data");
        fs::create_dir(&data).unwrap();
        let outside = temp.path().join("outside.txt");
        fs::write(&outside, "untouched").unwrap();
        let root = LocalDataRoot::new(&data);
        let first = read(&root).unwrap();
        std::os::unix::fs::symlink(&outside, data.join("AGENTS.override.md")).unwrap();
        assert_eq!(read(&root).err(), Some(PROTECTED));
        assert_eq!(
            save(&root, &first.version, "not written").err(),
            Some(PROTECTED)
        );
        assert_eq!(fs::read_to_string(outside).unwrap(), "untouched");
    }
}
