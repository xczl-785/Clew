use super::{
    RepositoryAccess, RepositoryError, RepositoryFile, map_target_error, normalize_relative_path,
};
use crate::permissions::WritePermissions;
use std::fs;
use std::io::{ErrorKind, Read};
use std::path::{Path, PathBuf};

const MAXIMUM_EDIT_FILE_BYTES: usize = 1024 * 1024;

/// A single editing Call's resource view, independent of patch syntax.
#[derive(Debug, Clone)]
pub struct RepositoryEditAccess {
    access: RepositoryAccess,
    write_permissions: WritePermissions,
}

impl RepositoryEditAccess {
    pub fn new(access: RepositoryAccess) -> Result<Self, RepositoryError> {
        let write_permissions = access
            .permissions()
            .write_snapshot()
            .map_err(|_| RepositoryError::AccessDenied)?;
        Ok(Self {
            access,
            write_permissions,
        })
    }

    /// Checks every currently existing component, including parents of new files.
    /// This is not a handle-based defense against adversarial path replacement.
    pub fn validate_write(&self, relative: impl AsRef<Path>) -> Result<PathBuf, RepositoryError> {
        let path = self.resolve(relative.as_ref(), true)?;
        match fs::metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                self.read_text(relative, MAXIMUM_EDIT_FILE_BYTES as u64)?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(map_target_error(error)),
        }
        Ok(path)
    }

    pub fn read_text(
        &self,
        relative: impl AsRef<Path>,
        maximum_bytes: u64,
    ) -> Result<RepositoryFile, RepositoryError> {
        let relative = normalize_relative_path(relative.as_ref())?;
        let path = self.resolve(&relative, false)?;
        let metadata = fs::metadata(&path).map_err(map_target_error)?;
        if !metadata.is_file() {
            return Err(RepositoryError::NotAFile);
        }
        let limit = maximum_bytes.min(MAXIMUM_EDIT_FILE_BYTES as u64);
        if metadata.len() > limit {
            return Err(RepositoryError::FileTooLarge);
        }
        let mut bytes = Vec::new();
        fs::File::open(&path)
            .map_err(map_target_error)?
            .take(limit + 1)
            .read_to_end(&mut bytes)
            .map_err(map_target_error)?;
        if bytes.len() as u64 > limit {
            return Err(RepositoryError::FileTooLarge);
        }
        if bytes.contains(&0) {
            return Err(RepositoryError::BinaryFile);
        }
        let text = String::from_utf8(bytes).map_err(|_| RepositoryError::BinaryFile)?;
        Ok(RepositoryFile {
            relative_path: relative,
            text,
        })
    }

    pub fn metadata(&self, relative: impl AsRef<Path>) -> Result<fs::Metadata, RepositoryError> {
        fs::metadata(self.resolve(relative.as_ref(), false)?).map_err(map_target_error)
    }

    /// Uses the upstream engine's ordinary file-write boundary. An I/O error
    /// after this point may have changed bytes; the caller must preserve that fact.
    pub fn write(&self, relative: impl AsRef<Path>, bytes: &[u8]) -> Result<(), RepositoryError> {
        if bytes.len() > MAXIMUM_EDIT_FILE_BYTES {
            return Err(RepositoryError::FileTooLarge);
        }
        if bytes.contains(&0) || std::str::from_utf8(bytes).is_err() {
            return Err(RepositoryError::BinaryFile);
        }
        let path = self.validate_write(relative)?;
        if fs::metadata(&path).is_ok_and(|metadata| !metadata.is_file()) {
            return Err(RepositoryError::NotAFile);
        }
        fs::write(path, bytes).map_err(map_target_error)
    }

    /// Removes one supported text file. Directories are never recursively removed.
    pub fn remove_file(&self, relative: impl AsRef<Path>) -> Result<(), RepositoryError> {
        let path = self.validate_write(relative)?;
        if !fs::metadata(&path).map_err(map_target_error)?.is_file() {
            return Err(RepositoryError::NotAFile);
        }
        fs::remove_file(path).map_err(map_target_error)
    }

    /// Read-only preflight. The commit still repeats ordinary OS checks; this
    /// cannot prevent another process changing permissions or locks afterwards.
    pub fn preflight_remove(&self, relative: &Path) -> Result<(), RepositoryError> {
        let path = self.validate_write(relative)?;
        let metadata = match fs::metadata(&path) {
            Ok(metadata) => metadata,
            // A preceding Add may supply the source in this same patch.
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(map_target_error(error)),
        };
        if !metadata.is_file() {
            return Err(RepositoryError::NotAFile);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::{
                DELETE, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
            };
            if metadata.permissions().readonly() {
                return Err(RepositoryError::AccessDenied);
            }
            // Request DELETE permission without FILE_FLAG_DELETE_ON_CLOSE or any
            // write/delete operation. An existing handle denying delete is caught.
            fs::OpenOptions::new()
                .access_mode(DELETE)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
                .open(&path)
                .map_err(map_target_error)?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let parent = path.parent().ok_or(RepositoryError::NotAFile)?;
            let parent = std::ffi::CString::new(parent.as_os_str().as_bytes())
                .map_err(|_| RepositoryError::Io(ErrorKind::InvalidInput))?;
            // access() only inspects the deletion parent; it never changes it.
            if unsafe { libc::access(parent.as_ptr(), libc::W_OK | libc::X_OK) } != 0 {
                return Err(map_target_error(std::io::Error::last_os_error()));
            }
        }
        Ok(())
    }

    /// Identity check after the normal permission/link checks, also for a source
    /// staged by an earlier Add. Same-object moves must never write then remove.
    pub fn paths_same_file(
        &self,
        source: &Path,
        destination: &Path,
    ) -> Result<bool, RepositoryError> {
        let source = self.validate_write(source)?;
        let destination = self.validate_write(destination)?;
        if same_move_spelling(&source, &destination) {
            return Ok(true);
        }
        #[cfg(target_os = "macos")]
        if source
            .to_str()
            .zip(destination.to_str())
            .is_some_and(|(source, destination)| source.eq_ignore_ascii_case(destination))
        {
            // A preceding Add can make both names absent during preflight. Ask
            // the existing ancestor's filesystem, without creating a probe file.
            use std::os::unix::ffi::OsStrExt;
            if let Some(ancestor) = source.ancestors().skip(1).find(|path| path.is_dir()) {
                let ancestor = std::ffi::CString::new(ancestor.as_os_str().as_bytes())
                    .map_err(|_| RepositoryError::Io(ErrorKind::InvalidInput))?;
                if unsafe { libc::pathconf(ancestor.as_ptr(), libc::_PC_CASE_SENSITIVE) } == 0 {
                    return Ok(true);
                }
            }
        }
        match (fs::canonicalize(source), fs::canonicalize(destination)) {
            (Ok(source), Ok(destination)) => Ok(source == destination),
            (Err(error), _) | (_, Err(error)) if error.kind() != ErrorKind::NotFound => {
                Err(map_target_error(error))
            }
            _ => Ok(false),
        }
    }

    pub fn create_directory(&self, relative: impl AsRef<Path>) -> Result<(), RepositoryError> {
        let relative = normalize_relative_path(relative.as_ref())?;
        let mut current = PathBuf::new();
        // Preflight all components before creating any of them.
        self.validate_write(&relative)?;
        for component in relative.components() {
            current.push(component);
            let existing = self.resolve(&current, false)?;
            match fs::metadata(&existing) {
                Ok(metadata) if metadata.is_dir() => continue,
                Ok(_) => return Err(RepositoryError::RootNotDirectory),
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(map_target_error(error)),
            }
            let path = self.validate_write(&current)?;
            match fs::create_dir(&path) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists && path.is_dir() => {}
                Err(error) => return Err(map_target_error(error)),
            }
        }
        Ok(())
    }

    fn resolve(&self, relative: &Path, writing: bool) -> Result<PathBuf, RepositoryError> {
        let relative = normalize_relative_path(relative)?;
        let logical = self.access.tool_candidate(&relative)?;
        if writing && !self.write_permissions.can_write(&logical) {
            return Err(RepositoryError::AccessDenied);
        }
        let mut current = self.access.root().to_path_buf();
        for component in relative.components() {
            current.push(component);
            match fs::symlink_metadata(&current) {
                Ok(metadata) => {
                    if is_link(&metadata) || !metadata.is_dir() && !metadata.is_file() {
                        return Err(RepositoryError::Io(ErrorKind::Unsupported));
                    }
                    if metadata.is_file() {
                        reject_hard_links(&current, &metadata)?;
                    }
                    let actual = fs::canonicalize(&current).map_err(map_target_error)?;
                    if !actual.starts_with(self.access.root()) {
                        return Err(RepositoryError::PathEscapesRepository);
                    }
                    if !self.access.permissions().can_read(&actual)
                        || writing
                            && current == logical
                            && !self.write_permissions.can_write(&actual)
                    {
                        return Err(RepositoryError::AccessDenied);
                    }
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(map_target_error(error)),
            }
        }
        Ok(logical)
    }
}

fn same_move_spelling(source: &Path, destination: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Globalization::{CSTR_EQUAL, CompareStringOrdinal};
        let source: Vec<u16> = source.as_os_str().encode_wide().collect();
        let destination: Vec<u16> = destination.as_os_str().encode_wide().collect();
        // Both buffers remain live and lengths exclude any terminator. Windows
        // ordinal casing also catches aliases whose files do not exist yet.
        unsafe {
            CompareStringOrdinal(
                source.as_ptr(),
                source.len() as i32,
                destination.as_ptr(),
                destination.len() as i32,
                1,
            ) == CSTR_EQUAL
        }
    }
    #[cfg(not(windows))]
    {
        source == destination
    }
}

fn is_link(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn reject_hard_links(path: &Path, metadata: &fs::Metadata) -> Result<(), RepositoryError> {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
        };
        let _ = metadata;
        let file = fs::File::open(path).map_err(map_target_error)?;
        let mut information = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
        // The file owns the live handle; success initializes the complete output structure.
        if unsafe { GetFileInformationByHandle(file.as_raw_handle(), information.as_mut_ptr()) }
            == 0
        {
            return Err(map_target_error(std::io::Error::last_os_error()));
        }
        if unsafe { information.assume_init() }.nNumberOfLinks > 1 {
            return Err(RepositoryError::Io(ErrorKind::Unsupported));
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let _ = path;
        if metadata.nlink() > 1 {
            return Err(RepositoryError::Io(ErrorKind::Unsupported));
        }
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = (path, metadata);
        return Err(RepositoryError::Io(ErrorKind::Unsupported));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::permissions::PermissionSettings;
    use crate::repository::RepositoryBinding;
    use std::fs;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let root = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("local/repository-edit-tests")
                .join(format!(
                    "{}-{}",
                    std::process::id(),
                    NEXT.fetch_add(1, Ordering::Relaxed)
                ));
            fs::create_dir_all(&root).unwrap();
            Self(fs::canonicalize(root).unwrap())
        }
        fn edit(&self, settings: PermissionSettings) -> RepositoryEditAccess {
            let binding = RepositoryBinding::new(&self.0).unwrap();
            let permissions = settings.resolve(&self.0, &[]).unwrap();
            RepositoryEditAccess::new(RepositoryAccess::new(binding, permissions).unwrap()).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn removal_requires_writable_text_file_and_never_removes_a_directory() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("remove.txt"), "old\n").unwrap();
        fs::write(fixture.0.join("readonly.txt"), "keep\n").unwrap();
        fs::create_dir(fixture.0.join("directory")).unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("readonly.txt")],
            ..Default::default()
        });
        edit.remove_file("remove.txt").unwrap();
        assert!(!fixture.0.join("remove.txt").exists());
        assert_eq!(
            edit.remove_file("readonly.txt"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(
            edit.remove_file("directory"),
            Err(RepositoryError::NotAFile)
        );
        assert!(fixture.0.join("directory").is_dir());
        assert_eq!(
            fs::read_to_string(fixture.0.join("readonly.txt")).unwrap(),
            "keep\n"
        );
    }

    #[test]
    fn write_preserves_raw_utf8_and_supports_controlled_parent_creation() {
        let fixture = Fixture::new();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            ..Default::default()
        });
        edit.create_directory("src/nested").unwrap();
        let expected = "\u{feff}中文\r\nsecond\n";
        edit.write("src/nested/file.rs", expected.as_bytes())
            .unwrap();
        assert_eq!(
            fs::read(fixture.0.join("src/nested/file.rs")).unwrap(),
            expected.as_bytes()
        );
        assert_eq!(
            edit.read_text("src/nested/file.rs", 1024).unwrap().text(),
            expected
        );
    }

    #[test]
    fn readonly_and_deny_are_checked_before_write() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("readonly.rs"), "old").unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("readonly.rs")],
            denied: vec![fixture.0.join("hidden")],
            ..Default::default()
        });
        assert_eq!(
            edit.write("readonly.rs", b"new"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(
            edit.write("hidden", b"new"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(fs::read(fixture.0.join("readonly.rs")).unwrap(), b"old");
        assert!(!fixture.0.join("hidden").exists());
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn readonly_missing_path_is_materialized_once_per_edit_call() {
        let fixture = Fixture::new();
        let settings = PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("later")],
            ..Default::default()
        };
        let edit = fixture.edit(settings.clone());
        edit.create_directory("later").unwrap();
        edit.write("later/file.rs", b"first").unwrap();
        edit.write("later/file.rs", b"same-call").unwrap();
        let next = fixture.edit(settings);
        assert_eq!(
            next.write("later/file.rs", b"next-call"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(
            fs::read(fixture.0.join("later/file.rs")).unwrap(),
            b"same-call"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn readonly_missing_path_cannot_be_created_by_macos_editing() {
        let fixture = Fixture::new();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("later")],
            ..Default::default()
        });
        assert_eq!(
            edit.create_directory("later"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(
            edit.write("later", b"first"),
            Err(RepositoryError::AccessDenied)
        );
        assert!(!fixture.0.join("later").exists());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn missing_readonly_case_and_unicode_aliases_do_not_grant_macos_writes() {
        let fixture = Fixture::new();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("café")],
            ..Default::default()
        });
        for name in [".GIT", ".Agents", "CAFÉ", "cafe\u{301}"] {
            assert_eq!(
                edit.create_directory(name),
                Err(RepositoryError::AccessDenied),
                "{name}"
            );
            assert_eq!(
                edit.write(name, b"first"),
                Err(RepositoryError::AccessDenied),
                "{name}"
            );
            assert!(!fixture.0.join(name).exists());
        }
    }

    #[test]
    fn read_only_library_view_never_grants_write() {
        let fixture = Fixture::new();
        let binding = RepositoryBinding::new(&fixture.0).unwrap();
        let edit = RepositoryEditAccess::new(RepositoryAccess::read_only(binding)).unwrap();
        assert_eq!(
            edit.write("new.rs", b"new"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(
            edit.create_directory("new"),
            Err(RepositoryError::AccessDenied)
        );
        assert!(!fixture.0.join("new.rs").exists());
    }

    #[test]
    fn invalid_paths_and_existing_metadata_are_not_writable() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join(".git")).unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            ..Default::default()
        });
        assert_eq!(
            edit.validate_write("../outside.rs"),
            Err(RepositoryError::ParentTraversalNotAllowed)
        );
        assert_eq!(
            edit.validate_write(fixture.0.join("absolute.rs")),
            Err(RepositoryError::AbsolutePathNotAllowed)
        );
        assert_eq!(
            edit.write(".git/config", b"changed"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(edit.write("", b"changed"), Err(RepositoryError::NotAFile));
        #[cfg(windows)]
        assert_eq!(
            edit.write("file.rs:stream", b"changed"),
            Err(RepositoryError::AccessDenied)
        );
    }

    #[test]
    fn more_specific_write_can_use_an_existing_readonly_parent() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("readonly")).unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("readonly")],
            readwrite: vec![fixture.0.join("readonly/open")],
            ..Default::default()
        });
        edit.create_directory("readonly/open/nested").unwrap();
        edit.write("readonly/open/nested/file.rs", b"allowed")
            .unwrap();
        assert_eq!(
            edit.write("readonly/blocked.rs", b"no"),
            Err(RepositoryError::AccessDenied)
        );
        assert_eq!(
            fs::read(fixture.0.join("readonly/open/nested/file.rs")).unwrap(),
            b"allowed"
        );
    }

    #[test]
    fn hard_link_alias_cannot_modify_a_protected_object() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("protected.rs"), "original").unwrap();
        fs::hard_link(fixture.0.join("protected.rs"), fixture.0.join("alias.rs")).unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            readonly: vec![fixture.0.join("protected.rs")],
            ..Default::default()
        });
        assert_eq!(
            edit.write("alias.rs", b"changed"),
            Err(RepositoryError::Io(ErrorKind::Unsupported))
        );
        assert_eq!(
            fs::read(fixture.0.join("protected.rs")).unwrap(),
            b"original"
        );
    }

    #[test]
    fn binary_and_oversized_files_are_rejected_before_truncation() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("binary"), [0_u8, 1, 2]).unwrap();
        fs::write(
            fixture.0.join("oversized"),
            vec![b'x'; MAXIMUM_EDIT_FILE_BYTES + 1],
        )
        .unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            ..Default::default()
        });
        assert_eq!(
            edit.write("binary", b"text"),
            Err(RepositoryError::BinaryFile)
        );
        assert_eq!(
            edit.write("oversized", b"text"),
            Err(RepositoryError::FileTooLarge)
        );
        assert_eq!(edit.write("new", &[0]), Err(RepositoryError::BinaryFile));
        assert_eq!(edit.write("new", &[0xff]), Err(RepositoryError::BinaryFile));
        assert_eq!(
            edit.write("new", &vec![b'x'; MAXIMUM_EDIT_FILE_BYTES + 1]),
            Err(RepositoryError::FileTooLarge)
        );
        assert_eq!(fs::read(fixture.0.join("binary")).unwrap(), [0_u8, 1, 2]);
        assert_eq!(
            fs::metadata(fixture.0.join("oversized")).unwrap().len(),
            MAXIMUM_EDIT_FILE_BYTES as u64 + 1
        );
        assert!(!fixture.0.join("new").exists());
    }

    #[test]
    fn metadata_and_reads_do_not_expose_denied_files() {
        let fixture = Fixture::new();
        fs::write(fixture.0.join("hidden.rs"), "secret").unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            denied: vec![fixture.0.join("hidden.rs")],
            ..Default::default()
        });
        assert_eq!(
            edit.metadata("hidden.rs").unwrap_err(),
            RepositoryError::AccessDenied
        );
        assert_eq!(
            edit.read_text("hidden.rs", 1024),
            Err(RepositoryError::AccessDenied)
        );
    }

    #[cfg(windows)]
    #[test]
    fn directory_junction_cannot_be_used_for_write_or_parent_creation() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("target")).unwrap();
        let output = std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .arg(fixture.0.join("alias"))
            .arg(fixture.0.join("target"))
            .output()
            .unwrap();
        assert!(output.status.success(), "junction fixture creation failed");
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            ..Default::default()
        });
        assert_eq!(
            edit.write("alias/new.rs", b"no"),
            Err(RepositoryError::Io(ErrorKind::Unsupported))
        );
        assert_eq!(
            edit.create_directory("alias/new"),
            Err(RepositoryError::Io(ErrorKind::Unsupported))
        );
        assert!(!fixture.0.join("target/new.rs").exists());
        assert!(!fixture.0.join("target/new").exists());
    }

    #[cfg(unix)]
    #[test]
    fn symbolic_link_cannot_be_used_for_write() {
        let fixture = Fixture::new();
        fs::create_dir(fixture.0.join("target")).unwrap();
        std::os::unix::fs::symlink(fixture.0.join("target"), fixture.0.join("alias")).unwrap();
        let edit = fixture.edit(PermissionSettings {
            include_temp: false,
            ..Default::default()
        });
        assert_eq!(
            edit.write("alias/new.rs", b"no"),
            Err(RepositoryError::Io(ErrorKind::Unsupported))
        );
        assert!(!fixture.0.join("target/new.rs").exists());
    }
}
