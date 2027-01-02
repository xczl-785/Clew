//! Application credentials: native vault first, explicit/automatic private-file fallback.
//! Follows Codex's auto/keyring/file choice; never logs stored values.
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StorageMode {
    Auto,
    Keyring,
    File,
}
impl StorageMode {
    pub fn from_environment() -> Result<Self, String> {
        match std::env::var("CLEW_CREDENTIAL_STORE")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "" | "auto" => Ok(Self::Auto),
            "keyring" => Ok(Self::Keyring),
            "file" => Ok(Self::File),
            _ => Err("CLEW_CREDENTIAL_STORE must be auto, keyring or file".into()),
        }
    }
}
pub struct ProtectedStore {
    root: PathBuf,
    mode: StorageMode,
}
impl ProtectedStore {
    pub fn new(root: PathBuf, mode: StorageMode) -> Self {
        Self { root, mode }
    }
    pub fn from_environment(root: PathBuf) -> Result<Self, String> {
        Ok(Self::new(root, StorageMode::from_environment()?))
    }
    fn path(&self, namespace: &str, key: &str) -> Result<PathBuf, String> {
        if [namespace, key].iter().any(|s| {
            s.is_empty()
                || s.len() > 128
                || !s
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
        }) {
            return Err("invalid credential record name".into());
        }
        Ok(self.root.join(format!("{namespace}-{key}.credential")))
    }
    pub fn read(&self, namespace: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
        let path = self.path(namespace, key)?;
        if self.mode != StorageMode::Keyring {
            if let Some(value) = file_read(&path)? {
                return Ok(Some(value));
            }
            if self.mode == StorageMode::File {
                return Ok(None);
            }
        }
        match native::read(namespace, key) {
            Ok(value) => Ok(value),
            #[cfg(not(any(windows, target_os = "macos")))]
            Err(_) if self.mode == StorageMode::Auto => Ok(None),
            Err(error) => Err(error),
        }
    }
    pub fn write(&self, namespace: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
        let path = self.path(namespace, key)?;
        if self.mode == StorageMode::Auto && fs::symlink_metadata(&path).is_ok() {
            return file_write(&path, bytes);
        }
        if self.mode != StorageMode::File {
            match native::write(namespace, key, bytes) {
                Ok(()) => {
                    remove_file(&path)?;
                    return Ok(());
                }
                Err(error) if self.mode == StorageMode::Auto => {
                    tracing::warn!(%error, "Credential vault unavailable; saving to private-file store")
                }
                Err(error) => return Err(error),
            }
        }
        file_write(&path, bytes)
    }
    pub fn delete(&self, namespace: &str, key: &str) -> Result<(), String> {
        let path = self.path(namespace, key)?;
        // Always attempt fallback cleanup, including rollback when the vault is
        // still unavailable. Report a vault failure because a native record may remain.
        let native_result = if self.mode != StorageMode::File {
            native::delete(namespace, key)
        } else {
            Ok(())
        };
        finish_delete(&path, native_result)
    }
}
fn finish_delete(path: &Path, native_result: Result<(), String>) -> Result<(), String> {
    match (native_result, remove_file(path)) {
        (Err(native), Err(file)) => Err(format!("{native}; {file}")),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
        (Ok(()), Ok(())) => Ok(()),
    }
}
fn io_error(e: std::io::Error) -> String {
    format!(
        "credential file operation failed ({:?}, OS error {:?})",
        e.kind(),
        e.raw_os_error()
    )
}
fn check_file(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(m) if !m.is_file() || m.file_type().is_symlink() => {
            Err("credential record must be a regular file".into())
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(e)),
    }
}
fn file_read(path: &Path) -> Result<Option<Vec<u8>>, String> {
    check_file(path)?;
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let mut file = match options.open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(io_error(e)),
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let m = file.metadata().map_err(io_error)?;
        if m.uid() != unsafe { libc::geteuid() } || m.mode() & 0o077 != 0 {
            return Err("credential file must be owned by the current user with mode 0600".into());
        }
    }
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(io_error)?;
    #[cfg(windows)]
    {
        let result = crypt(&bytes, false);
        bytes.fill(0);
        return result.map(Some);
    }
    #[cfg(not(windows))]
    Ok(Some(bytes))
}
fn file_write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    check_file(path)?;
    let parent = path.parent().ok_or("credential directory unavailable")?;
    fs::create_dir_all(parent).map_err(io_error)?;
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(io_error)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(io_error)?;
    }
    #[cfg(windows)]
    let encrypted = crypt(bytes, true)?;
    #[cfg(windows)]
    let bytes = encrypted.as_slice();
    file.write_all(bytes)
        .and_then(|_| file.as_file().sync_all())
        .map_err(io_error)?;
    let temporary = file.into_temp_path();
    crate::state_files::replace(&temporary, path).map_err(io_error)
}
fn remove_file(path: &Path) -> Result<(), String> {
    check_file(path)?;
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(io_error(e)),
    }
}

#[cfg(target_os = "macos")]
mod native {
    use security_framework::{
        item::{ItemClass, ItemSearchOptions},
        os::macos::keychain::{SecKeychain, SecPreferencesDomain},
    };
    use security_framework_sys::base::errSecItemNotFound;
    pub fn native_error(e: security_framework::base::Error) -> String {
        format!(
            "macOS Keychain access failed (OSStatus {}); unlock your user keychain with security unlock-keychain or select CLEW_CREDENTIAL_STORE=file",
            e.code()
        )
    }
    fn run<T>(f: impl FnOnce(&SecKeychain) -> Result<T, String>) -> Result<T, String> {
        super::with_keychain_no_prompt(|| {
            f(
                &SecKeychain::default_for_domain(SecPreferencesDomain::User)
                    .map_err(native_error)?,
            )
        })
    }
    pub fn read(ns: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
        run(
            |k| match k.find_generic_password(&format!("Clew/{ns}"), key) {
                Ok((v, _)) => Ok(Some(v.as_ref().to_vec())),
                Err(e) if e.code() == errSecItemNotFound => Ok(None),
                Err(e) => Err(native_error(e)),
            },
        )
    }
    pub fn write(ns: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
        run(
            |k| match k.find_generic_password(&format!("Clew/{ns}"), key) {
                Ok((_, mut item)) => item.set_password(bytes).map_err(native_error),
                Err(e) if e.code() == errSecItemNotFound => k
                    .add_generic_password(&format!("Clew/{ns}"), key, bytes)
                    .map_err(native_error),
                Err(e) => Err(native_error(e)),
            },
        )
    }
    pub fn delete(ns: &str, key: &str) -> Result<(), String> {
        run(|k| {
            match ItemSearchOptions::new()
                .keychains(std::slice::from_ref(k))
                .class(ItemClass::generic_password())
                .service(&format!("Clew/{ns}"))
                .account(key)
                .delete()
            {
                Ok(()) => Ok(()),
                Err(e) if e.code() == errSecItemNotFound => Ok(()),
                Err(e) => Err(native_error(e)),
            }
        })
    }
}
#[cfg(windows)]
mod native {
    use windows_sys::Win32::{Foundation::ERROR_NOT_FOUND, Security::Credentials::*};
    fn target(ns: &str, key: &str) -> Vec<u16> {
        let s = if ns == "model-service" {
            format!("Clew/{key}")
        } else {
            format!("Clew/{ns}/{key}")
        };
        s.encode_utf16().chain(Some(0)).collect()
    }
    fn error() -> String {
        format!(
            "Windows credential operation failed (OS error {:?})",
            std::io::Error::last_os_error().raw_os_error()
        )
    }
    pub fn read(ns: &str, key: &str) -> Result<Option<Vec<u8>>, String> {
        unsafe {
            let mut raw = std::ptr::null_mut();
            if CredReadW(target(ns, key).as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) == 0 {
                return if std::io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_NOT_FOUND as i32)
                {
                    Ok(None)
                } else {
                    Err(error())
                };
            }
            let c = &*raw;
            let bytes = if c.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
            };
            if c.CredentialBlobSize != 0 {
                std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize)
                    .fill(0);
            }
            CredFree(raw.cast());
            Ok(Some(bytes))
        }
    }
    pub fn write(ns: &str, key: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err("credential exceeds native vault limit".into());
        }
        let mut t = target(ns, key);
        let mut blob = bytes.to_vec();
        let c = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: t.as_mut_ptr(),
            CredentialBlobSize: blob.len() as u32,
            CredentialBlob: blob.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        let ok = unsafe { CredWriteW(&c, 0) };
        let failure = if ok == 0 { Some(error()) } else { None };
        blob.fill(0);
        failure.map_or(Ok(()), Err)
    }
    pub fn delete(ns: &str, key: &str) -> Result<(), String> {
        if unsafe { CredDeleteW(target(ns, key).as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
            && std::io::Error::last_os_error().raw_os_error() != Some(ERROR_NOT_FOUND as i32)
        {
            Err(error())
        } else {
            Ok(())
        }
    }
}
#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
mod native {
    pub fn read(_: &str, _: &str) -> Result<Option<Vec<u8>>, String> {
        Err("native credential vault unavailable; select auto or file storage".into())
    }
    pub fn write(_: &str, _: &str, _: &[u8]) -> Result<(), String> {
        Err("native credential vault unavailable; select auto or file storage".into())
    }
    pub fn delete(_: &str, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(any(target_os = "linux", all(test, unix)))]
#[path = "protected_store/linux.rs"]
mod linux;
#[cfg(target_os = "linux")]
use linux as native;

#[cfg(windows)]
fn crypt(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(|_| {
            format!(
                "Windows credential protection failed (OS error {:?})",
                std::io::Error::last_os_error().raw_os_error()
            )
        })?,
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
        return Err(format!(
            "Windows credential protection failed (OS error {:?})",
            std::io::Error::last_os_error().raw_os_error()
        ));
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_diagnostics_preserve_category_and_code_not_raw_details() {
        let diagnostic = io_error(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "secret-key at /private/sensitive/path?token=secret-key",
        ));
        assert!(diagnostic.contains("PermissionDenied"));
        assert!(!diagnostic.contains("secret-key"));
        assert!(!diagnostic.contains("/private"));
        let diagnostic = io_error(std::io::Error::from_raw_os_error(13));
        assert!(diagnostic.contains("Some(13)"));
    }
    #[test]
    fn private_file_roundtrip_update_and_namespaces() {
        let root = tempfile::tempdir().unwrap();
        let store = ProtectedStore::new(root.path().to_path_buf(), StorageMode::File);
        assert_eq!(store.read("models", "key").unwrap(), None);
        store.write("models", "key", b"synthetic-one").unwrap();
        store.write("siwc-v1", "key", b"synthetic-other").unwrap();
        store.write("models", "key", b"synthetic-two").unwrap();
        assert_eq!(
            store.read("models", "key").unwrap().unwrap(),
            b"synthetic-two"
        );
        assert_eq!(
            store.read("siwc-v1", "key").unwrap().unwrap(),
            b"synthetic-other"
        );
        store.delete("models", "key").unwrap();
        store.delete("models", "key").unwrap();
        assert!(store.read("models", "key").unwrap().is_none());
        assert!(store.write("models", "../bad", b"secret").is_err());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(store.path("siwc-v1", "key").unwrap())
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
    #[test]
    fn fallback_rollback_removes_file_even_when_native_delete_fails() {
        let root = tempfile::tempdir().unwrap();
        let store = ProtectedStore::new(root.path().to_path_buf(), StorageMode::File);
        store.write("models", "key", b"synthetic").unwrap();
        let path = store.path("models", "key").unwrap();
        assert!(path.exists());
        let failure = "synthetic vault unavailable";
        assert_eq!(
            finish_delete(&path, Err(failure.into())),
            Err(failure.into())
        );
        assert!(!path.exists());
        assert!(store.read("models", "key").unwrap().is_none());
    }
    #[cfg(unix)]
    #[test]
    fn parent_symlink_allowed_but_record_symlink_and_public_mode_rejected() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        fs::create_dir(root.path().join("real")).unwrap();
        symlink(root.path().join("real"), root.path().join("alias")).unwrap();
        let store = ProtectedStore::new(root.path().join("alias"), StorageMode::File);
        store.write("model", "key", b"synthetic").unwrap();
        let path = store.path("model", "key").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(store.read("model", "key").is_err());
        fs::remove_file(&path).unwrap();
        symlink(root.path().join("victim"), &path).unwrap();
        assert!(store.write("model", "key", b"no").is_err());
        assert!(store.delete("model", "key").is_err());
        assert!(!root.path().join("victim").exists());
    }
}

/// Serialize Keychain's process-wide interaction flag across model/MCP/SIWC stores.
#[cfg(target_os = "macos")]
pub fn with_keychain_no_prompt<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    use security_framework::os::macos::keychain::SecKeychain;
    static GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = GUARD.lock().unwrap_or_else(|e| e.into_inner());
    let _no_ui = if SecKeychain::user_interaction_allowed().map_err(native::native_error)? {
        Some(SecKeychain::disable_user_interaction().map_err(native::native_error)?)
    } else {
        None
    };
    run()
}
