//! One protected bundle and one operating-system lock per registration.
use super::*;
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    path::Path,
};

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    pub id: Option<String>,
    pub scopes: Vec<String>,
    pub expires_at: u64,
    pub earliest_refresh_at: u64,
}
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Record {
    pub version: u32,
    pub generation: u64,
    pub client_id: Option<String>,
    pub identity: Option<oidc::Identity>,
    pub status: ConnectionStatus,
    pub tokens: Option<Tokens>,
    pub usage_notice_seen: bool,
    #[serde(default)]
    pub pending_identity_validation: bool,
}
impl Default for Record {
    fn default() -> Self {
        Self {
            version: 1,
            generation: 0,
            client_id: None,
            identity: None,
            status: ConnectionStatus::SignedOut,
            tokens: None,
            usage_notice_seen: false,
            pending_identity_validation: false,
        }
    }
}
fn safe_path(path: &Path) -> Result<(), SiwcAuthError> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Err(error(AuthErrorKind::Storage)),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err(error(AuthErrorKind::Storage)),
    }
}
pub(super) fn prepare_root(root: &Path) -> Result<(), SiwcAuthError> {
    fs::create_dir_all(root).map_err(|_| error(AuthErrorKind::Storage))
}
pub(super) fn lock(root: &Path, id: &str) -> Result<File, SiwcAuthError> {
    let path = root.join(format!("{id}.lock"));
    safe_path(&path)?;
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|_| error(AuthErrorKind::Storage))?;
    file.try_lock().map_err(|e| match e {
        std::fs::TryLockError::WouldBlock => error(AuthErrorKind::Busy),
        std::fs::TryLockError::Error(_) => error(AuthErrorKind::Storage),
    })?;
    Ok(file)
}
pub(super) fn read(root: &Path, id: &str) -> Result<Record, SiwcAuthError> {
    let path = root.join(format!("{id}.siwc"));
    safe_path(&path)?;
    let mut bytes = match fs::read(path) {
        Ok(v) => v,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Record::default()),
        Err(_) => return Err(error(AuthErrorKind::Storage)),
    };
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(error(AuthErrorKind::Storage));
    }
    #[cfg(windows)]
    let mut plain = unprotect(&bytes)?;
    #[cfg(not(windows))]
    let mut plain = {
        if bytes != b"protected-store-v1" {
            return Err(error(AuthErrorKind::Storage));
        }
        protected_store(root)?
            .read("siwc-v1", id)
            .map_err(storage_error)?
            .ok_or_else(|| error(AuthErrorKind::Storage))?
    };
    bytes.fill(0);
    let result: Result<Record, _> = serde_json::from_slice(&plain);
    plain.fill(0);
    let value = result.map_err(|_| error(AuthErrorKind::Storage))?;
    if value.version != 1 {
        return Err(error(AuthErrorKind::Storage));
    }
    Ok(value)
}
pub(super) fn read_status(root: &Path, id: &str) -> Result<ConnectionStatus, SiwcAuthError> {
    Ok(read(root, id)?.status)
}
pub(super) fn save(root: &Path, id: &str, record: &Record) -> Result<(), SiwcAuthError> {
    let mut plain = serde_json::to_vec(record).map_err(|_| error(AuthErrorKind::Storage))?;
    #[cfg(windows)]
    let result = protect(&plain)
        .and_then(|encrypted| atomic_write(&root.join(format!("{id}.siwc")), &encrypted));
    #[cfg(not(windows))]
    let result = (|| {
        safe_path(&root.join(format!("{id}.siwc")))?;
        protected_store(root)?
            .write("siwc-v1", id, &plain)
            .map_err(storage_error)?;
        atomic_write(&root.join(format!("{id}.siwc")), b"protected-store-v1")
    })();
    plain.fill(0);
    result
}
pub(super) fn host_id(root: &Path) -> Result<String, SiwcAuthError> {
    let _lock = lock(root, "installation-host")?;
    let path = root.join("installation-host.json");
    safe_path(&path)?;
    match fs::read(&path) {
        Ok(bytes) => {
            let id: String =
                serde_json::from_slice(&bytes).map_err(|_| error(AuthErrorKind::Storage))?;
            if !id.starts_with("urn:uuid:") || id.len() > 128 {
                return Err(error(AuthErrorKind::Storage));
            }
            Ok(id)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let mut bytes = [0; 16];
            super::entropy(&mut bytes)?;
            bytes[6] = (bytes[6] & 15) | 64;
            bytes[8] = (bytes[8] & 63) | 128;
            let hex: Vec<_> = bytes.iter().map(|v| format!("{v:02x}")).collect();
            let id = format!(
                "urn:uuid:{}-{}-{}-{}-{}",
                hex[0..4].concat(),
                hex[4..6].concat(),
                hex[6..8].concat(),
                hex[8..10].concat(),
                hex[10..16].concat()
            );
            atomic_write(
                &path,
                &serde_json::to_vec(&id).map_err(|_| error(AuthErrorKind::Storage))?,
            )?;
            Ok(id)
        }
        Err(_) => Err(error(AuthErrorKind::Storage)),
    }
}
fn atomic_write(path: &Path, bytes: &[u8]) -> Result<(), SiwcAuthError> {
    safe_path(path)?;
    let suffix = super::new_registration_id()?;
    let tmp = path.with_extension(format!("{suffix}.tmp"));
    let result = (|| {
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options
            .open(&tmp)
            .map_err(|_| error(AuthErrorKind::Storage))?;
        file.write_all(bytes)
            .and_then(|_| file.sync_all())
            .map_err(|_| error(AuthErrorKind::Storage))?;
        drop(file);
        replace(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}
#[cfg(windows)]
fn replace(source: &Path, destination: &Path) -> Result<(), SiwcAuthError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let a: Vec<_> = source.as_os_str().encode_wide().chain(Some(0)).collect();
    let b: Vec<_> = destination
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    for attempt in 0..5 {
        if unsafe {
            MoveFileExW(
                a.as_ptr(),
                b.as_ptr(),
                MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
            )
        } != 0
        {
            return Ok(());
        }
        let code = std::io::Error::last_os_error().raw_os_error();
        if !matches!(code, Some(5 | 32 | 33)) || attempt == 4 {
            tracing::warn!(event = "account_atomic_replace_failed", os_error = code);
            return Err(error(AuthErrorKind::Storage));
        }
        std::thread::sleep(Duration::from_millis(20 * (attempt + 1)));
    }
    unreachable!()
}
#[cfg(not(windows))]
fn replace(source: &Path, destination: &Path) -> Result<(), SiwcAuthError> {
    fs::rename(source, destination).map_err(|_| error(AuthErrorKind::Storage))
}
#[cfg(windows)]
fn crypt(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, SiwcAuthError> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| error(AuthErrorKind::Storage))?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    let ok = unsafe {
        if encrypt {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        }
    };
    if ok == 0 {
        return Err(error(AuthErrorKind::Storage));
    }
    let result = if output.cbData == 0 {
        Vec::new()
    } else {
        unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() }
    };
    unsafe {
        if output.cbData != 0 {
            std::slice::from_raw_parts_mut(output.pbData, output.cbData as usize).fill(0);
        }
        LocalFree(output.pbData.cast());
    }
    Ok(result)
}
#[cfg(windows)]
fn protect(bytes: &[u8]) -> Result<Vec<u8>, SiwcAuthError> {
    crypt(bytes, true)
}
#[cfg(windows)]
fn unprotect(bytes: &[u8]) -> Result<Vec<u8>, SiwcAuthError> {
    crypt(bytes, false)
}
#[cfg(not(windows))]
fn protected_store(root: &Path) -> Result<crate::protected_store::ProtectedStore, SiwcAuthError> {
    #[cfg(test)]
    {
        Ok(crate::protected_store::ProtectedStore::new(
            root.to_path_buf(),
            crate::protected_store::StorageMode::File,
        ))
    }
    #[cfg(not(test))]
    {
        crate::protected_store::ProtectedStore::from_environment(root.to_path_buf())
            .map_err(storage_error)
    }
}
#[cfg(not(windows))]
fn storage_error(reason: String) -> SiwcAuthError {
    // ProtectedStore diagnostics contain only the storage operation and OS code.
    tracing::warn!(event="account_protected_storage_failed", %reason);
    SiwcAuthError {
        kind: AuthErrorKind::Storage,
        storage_detail: Some(reason),
    }
}
