//! Windows OAuth records, protected by current-user DPAPI (not CredMan).
use super::{MAX_RECORD_BYTES, OAuthError, ProtectedRecords};
use std::{
    ffi::{OsStr, c_void},
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle},
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::{LocalFree, RPC_E_CHANGED_MODE},
    Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    },
    Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_TYPE_DISK,
        FileDispositionInfo, GetDriveTypeW, GetFileInformationByHandle, GetFileType,
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW, SetFileInformationByHandle,
    },
};

const MAX_CIPHERTEXT: usize = MAX_RECORD_BYTES * 2;

fn wide(text: &OsStr) -> Result<Vec<u16>, OAuthError> {
    let mut wide = text.encode_wide().collect::<Vec<_>>();
    if wide.contains(&0) {
        return Err(OAuthError::Storage);
    }
    wide.push(0);
    Ok(wide)
}

pub(super) fn root_identity(root: &Path) -> PathBuf {
    // Normalize ordinary/verbatim spelling and filesystem casing for the
    // record address only. The operational root remains the user-supplied
    // path so no canonicalization can hide a redirected ancestor.
    dunce::canonicalize(root)
        .or_else(|_| {
            let parent = root.parent().ok_or(ErrorKind::InvalidInput)?;
            let name = root.file_name().ok_or(ErrorKind::InvalidInput)?;
            Ok::<_, std::io::Error>(dunce::canonicalize(parent)?.join(name))
        })
        .unwrap_or_else(|_| dunce::simplified(root).to_owned())
}

/// Walk the supplied *unresolved* local path with no-follow handles. A
/// canonicalized path alone would accept redirection through a junction.
/// Retain every directory handle without delete sharing for the operation.
/// MoveFileExW opens the destination directory for adding a file. Permit that
/// on the records/locks directory and on the application root, where config
/// replacement must succeed while the OAuth destination lock is held.
/// All ancestors allow write sharing; delete sharing stays disabled so the
/// validated path cannot be renamed or replaced while an operation uses it.
pub(super) struct GuardedDirectory {
    pub(super) path: PathBuf,
    handles: Vec<File>,
}
impl GuardedDirectory {
    pub(super) fn open(root: &Path, leaf: &str, create: bool) -> Result<Option<Self>, OAuthError> {
        let root = dunce::simplified(root);
        let target = root.join(leaf);
        let mut parts = target.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return Err(OAuthError::Storage);
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || parts.next() != Some(Component::RootDir)
            || root.parent().is_none()
        {
            return Err(OAuthError::Storage);
        }
        let mut path = PathBuf::from(prefix.as_os_str());
        path.push("\\");
        // SAFETY: drive root is a live, NUL-terminated W string.
        if !matches!(
            unsafe { GetDriveTypeW(wide(path.as_os_str())?.as_ptr()) },
            2 | 3 | 4 | 6
        ) {
            return Err(OAuthError::Storage);
        }
        let mut handles = Vec::new();
        for name in parts {
            let Component::Normal(name) = name else {
                return Err(OAuthError::Storage);
            };
            let units = name.encode_wide().collect::<Vec<_>>();
            if units.iter().any(|c| matches!(*c, 0 | 58)) || matches!(units.last(), Some(32 | 46)) {
                return Err(OAuthError::Storage);
            }
            path.push(name);
            if create && (path == root || path == target) {
                // No create_dir_all: ancestors must have been opened intact
                // and the private leaf itself is checked just below.
                match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
                    Err(_) => return Err(OAuthError::Storage),
                }
            }
            let dir = match OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
                .open(&path)
            {
                Ok(file) => file,
                Err(error) if !create && error.kind() == ErrorKind::NotFound => return Ok(None),
                Err(_) => return Err(OAuthError::Storage),
            };
            let info = file_info(&dir)?;
            if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
                return Err(OAuthError::Storage);
            }
            handles.push(dir);
        }
        Ok(Some(Self { path, handles }))
    }
}

fn file_info(file: &File) -> Result<BY_HANDLE_FILE_INFORMATION, OAuthError> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    let handle = file.as_raw_handle();
    // SAFETY: file owns the handle, info is writable and correctly sized.
    if unsafe { GetFileType(handle) } != FILE_TYPE_DISK
        || unsafe { GetFileInformationByHandle(handle, &mut info) } == 0
        || info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
    {
        return Err(OAuthError::Storage);
    }
    Ok(info)
}

fn ordinary_file(file: &File) -> Result<(), OAuthError> {
    let info = file_info(file)?;
    if info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 || info.nNumberOfLinks != 1 {
        return Err(OAuthError::Storage);
    }
    Ok(())
}
fn open_optional(options: &OpenOptions, path: &Path) -> Result<Option<File>, OAuthError> {
    match retry_file_operation(|| options.open(path)) {
        Ok(file) => {
            ordinary_file(&file)?;
            Ok(Some(file))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(_) => Err(OAuthError::Storage),
    }
}

pub(super) fn open_lock(path: &Path, create: bool) -> Result<Option<File>, OAuthError> {
    open_optional(
        OpenOptions::new()
            .read(true)
            .write(create)
            .create(create)
            .truncate(false)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT),
        path,
    )
}

pub(super) fn read_file(path: &Path, limit: usize) -> Result<Option<Vec<u8>>, OAuthError> {
    let Some(file) = open_optional(
        OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT),
        path,
    )?
    else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take((limit + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| OAuthError::Storage)?;
    if bytes.is_empty() || bytes.len() > limit {
        return Err(OAuthError::Storage);
    }
    Ok(Some(bytes))
}

// Antivirus/indexers may briefly hold a file. Retry only idempotent file
// operations and only the documented sharing/access failures, never DPAPI.
fn retry_file_operation<T>(
    mut operation: impl FnMut() -> std::io::Result<T>,
) -> std::io::Result<T> {
    for attempt in 0..4 {
        match operation() {
            Err(error) if attempt < 3 && matches!(error.raw_os_error(), Some(5 | 32)) => {
                std::thread::sleep(std::time::Duration::from_millis(25 << attempt));
            }
            result => return result,
        }
    }
    unreachable!("last attempt returns")
}

fn clear_file(path: &Path) -> Result<(), OAuthError> {
    let Some(file) = open_optional(
        OpenOptions::new()
            .access_mode(DELETE | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT),
        path,
    )?
    else {
        return Ok(());
    };
    // Delete the inspected object through its handle, not a second name lookup.
    let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
    // SAFETY: the live handle has DELETE access and disposition has the API layout.
    retry_file_operation(|| {
        if unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfo,
                (&raw const disposition).cast(),
                std::mem::size_of_val(&disposition) as u32,
            )
        } == 0
        {
            Err(std::io::Error::last_os_error())
        } else {
            Ok(())
        }
    })
    .map_err(|_| OAuthError::Storage)
}

pub(super) fn atomic_replace(
    dir: &GuardedDirectory,
    path: &Path,
    bytes: &[u8],
) -> Result<(), OAuthError> {
    let stage = path.with_extension("stage");
    // A previous interrupted publish can only leave this record's own
    // stage. Refuse links rather than reading or cleaning a foreign object.
    clear_file(&stage)?;
    let mut pending = OpenOptions::new()
        .write(true)
        .create_new(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(&stage)
        .map_err(|_| OAuthError::Storage)?;
    // The stage now occupies the leaf. Recheck the retained no-follow
    // handle before writing any data or doing further path-based cleanup.
    file_info(dir.handles.last().ok_or(OAuthError::Storage)?)?;
    let result = (|| {
        ordinary_file(&pending)?;
        pending
            .write_all(bytes)
            .and_then(|_| pending.sync_all())
            .map_err(|_| OAuthError::Storage)?;
        // Windows may deny replacing a file even when a handle allows
        // deletion. Close our staged writer and the validated destination
        // before publishing. Callers still hold their service write lock and
        // the guarded directory, and this only renames a same-volume entry.
        drop(pending);
        drop(open_optional(
            OpenOptions::new()
                .access_mode(FILE_READ_ATTRIBUTES)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT),
            path,
        )?);
        let from = wide(stage.as_os_str())?;
        let to = wide(path.as_os_str())?;
        // SAFETY: both W strings are live and NUL terminated; both paths are
        // in the same guarded directory. No copy/delete fallback is enabled.
        retry_file_operation(|| {
            if unsafe {
                MoveFileExW(
                    from.as_ptr(),
                    to.as_ptr(),
                    MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
                )
            } == 0
            {
                Err(std::io::Error::last_os_error())
            } else {
                Ok(())
            }
        })
        .map_err(|_| OAuthError::Storage)
    })();
    if result.is_err() {
        let _ = clear_file(&stage);
    }
    result
}

struct DpapiBuffer {
    blob: CRYPT_INTEGER_BLOB,
    plaintext: bool,
}
impl Drop for DpapiBuffer {
    fn drop(&mut self) {
        if self.blob.pbData.is_null() {
            return;
        }
        // SAFETY: successful DPAPI supplies this length/allocation; LocalFree
        // is its documented release API. Volatile writes clear native plaintext.
        unsafe {
            if self.plaintext {
                for offset in 0..self.blob.cbData as usize {
                    self.blob.pbData.add(offset).write_volatile(0);
                }
            }
            LocalFree(self.blob.pbData.cast::<c_void>());
        }
    }
}
fn crypt(input: &[u8], entropy: &[u8], decrypt: bool) -> Result<Vec<u8>, OAuthError> {
    fn blob(bytes: &[u8]) -> CRYPT_INTEGER_BLOB {
        CRYPT_INTEGER_BLOB {
            cbData: bytes.len() as u32,
            pbData: bytes.as_ptr().cast_mut(),
        }
    }
    let (limit, out_limit) = if decrypt {
        (MAX_CIPHERTEXT, MAX_RECORD_BYTES)
    } else {
        (MAX_RECORD_BYTES, MAX_CIPHERTEXT)
    };
    if input.is_empty() || input.len() > limit {
        return Err(OAuthError::Storage);
    }
    let mut out = DpapiBuffer {
        blob: CRYPT_INTEGER_BLOB {
            cbData: 0,
            pbData: null_mut(),
        },
        plaintext: decrypt,
    };
    let input = blob(input);
    let entropy = blob(entropy);
    // SAFETY: DPAPI reads the borrowed blobs; output is owned by DpapiBuffer.
    // UI is forbidden, and LOCAL_MACHINE is deliberately unset.
    let result = unsafe {
        if decrypt {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out.blob,
            )
        } else {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out.blob,
            )
        }
    };
    if result == 0
        || out.blob.pbData.is_null()
        || !(1..=out_limit).contains(&(out.blob.cbData as usize))
    {
        return Err(OAuthError::Storage);
    }
    // SAFETY: DPAPI returned this buffer and its length. It remains live until out is dropped.
    Ok(unsafe { std::slice::from_raw_parts(out.blob.pbData, out.blob.cbData as usize) }.to_vec())
}

pub(super) struct NativeRecords {
    pub(super) root: PathBuf,
}
fn record_path(dir: &GuardedDirectory, name: &str) -> Result<PathBuf, OAuthError> {
    if name.len() != 64 || !name.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(OAuthError::Storage);
    }
    Ok(dir.path.join(format!("{name}.dpapi")))
}
impl ProtectedRecords for NativeRecords {
    fn get(&self, name: &str) -> Result<Option<Vec<u8>>, OAuthError> {
        let Some(dir) = GuardedDirectory::open(&self.root, "mcp-oauth-records", false)? else {
            return Ok(None);
        };
        let path = record_path(&dir, name)?;
        read_file(&path, MAX_CIPHERTEXT)?
            .map(|bytes| crypt(&bytes, name.as_bytes(), true))
            .transpose()
    }
    fn put(&self, name: &str, value: &[u8]) -> Result<(), OAuthError> {
        let dir = GuardedDirectory::open(&self.root, "mcp-oauth-records", true)?
            .ok_or(OAuthError::Storage)?;
        let path = record_path(&dir, name)?;
        atomic_replace(&dir, &path, &crypt(value, name.as_bytes(), false)?)
    }
    fn clear(&self, name: &str) -> Result<(), OAuthError> {
        let Some(dir) = GuardedDirectory::open(&self.root, "mcp-oauth-records", false)? else {
            return Ok(());
        };
        let path = record_path(&dir, name)?;
        let record = clear_file(&path);
        let stage = clear_file(&path.with_extension("stage"));
        record.and(stage)
    }
}

#[cfg(not(test))]
pub(super) fn open_browser(url: &url::Url) -> Result<(), OAuthError> {
    use windows_sys::Win32::{
        System::Com::{
            COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
        },
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    };
    let wide = wide(OsStr::new(url.as_str())).map_err(|_| OAuthError::CallbackUnavailable)?;
    // SAFETY: initialize this thread for shell handlers that require COM.
    let initialized = unsafe {
        CoInitializeEx(
            null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    if initialized < 0 && initialized != RPC_E_CHANGED_MODE {
        return Err(OAuthError::CallbackUnavailable);
    }
    // SAFETY: exact validated authorization URL, no executable name, no argument
    // string or shell interpolation. Balances the successful COM init.
    let result = unsafe {
        let result = ShellExecuteW(
            null_mut(),
            windows_sys::w!("open"),
            wide.as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        );
        if initialized >= 0 {
            CoUninitialize();
        }
        result
    };
    if result as isize <= 32 {
        return Err(OAuthError::CallbackUnavailable);
    }
    Ok(())
}

#[cfg(test)]
mod retry_tests {
    use super::*;

    #[test]
    fn transient_file_failures_retry_but_other_errors_do_not() {
        for code in [5, 32] {
            let mut calls = 0;
            let result = retry_file_operation(|| {
                calls += 1;
                if calls < 3 {
                    Err(std::io::Error::from_raw_os_error(code))
                } else {
                    Ok(())
                }
            });
            assert!(result.is_ok());
            assert_eq!(calls, 3);
        }
        let mut calls = 0;
        let result: std::io::Result<()> = retry_file_operation(|| {
            calls += 1;
            Err(std::io::Error::from_raw_os_error(2))
        });
        assert_eq!(result.unwrap_err().raw_os_error(), Some(2));
        assert_eq!(calls, 1);
    }

    #[test]
    fn persistent_sharing_failure_is_bounded() {
        let mut calls = 0;
        let result: std::io::Result<()> = retry_file_operation(|| {
            calls += 1;
            Err(std::io::Error::from_raw_os_error(32))
        });
        assert!(result.is_err());
        assert_eq!(calls, 4);
    }
}
