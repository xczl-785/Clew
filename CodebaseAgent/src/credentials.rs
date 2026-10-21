//! Explicit authentication storage; no plaintext fallback and no secret diagnostics.

use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) fn valid_reference(reference: &str) -> bool {
    !reference.is_empty()
        && reference.len() <= 128
        && reference
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

pub(crate) trait CredentialStore {
    fn read(&self, reference: &str) -> Result<Option<String>, String>;
    fn create(&self, secret: &str) -> Result<String, String>;
    fn delete(&self, reference: &str) -> Result<(), String>;
}

pub(crate) struct SystemCredentials;

fn fresh_reference() -> String {
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "key-{}-{timestamp}-{}",
        std::process::id(),
        SEQUENCE.fetch_add(1, Ordering::Relaxed)
    )
}

#[cfg(windows)]
mod platform {
    use super::*;
    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::*;

    fn target(reference: &str) -> Result<Vec<u16>, String> {
        if !valid_reference(reference) {
            return Err("invalid local credential reference".to_owned());
        }
        Ok(format!("CodebaseAgent/{reference}")
            .encode_utf16()
            .chain(Some(0))
            .collect())
    }

    impl CredentialStore for SystemCredentials {
        fn read(&self, reference: &str) -> Result<Option<String>, String> {
            let target = target(reference)?;
            let mut raw = std::ptr::null_mut();
            // CredRead owns the returned allocation until CredFree; copy the blob before releasing it.
            if unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) } == 0 {
                return if std::io::Error::last_os_error().raw_os_error()
                    == Some(ERROR_NOT_FOUND as i32)
                {
                    Ok(None)
                } else {
                    Err("cannot read protected local credential".to_owned())
                };
            }
            let result = unsafe {
                let credential = &*raw;
                let bytes = if credential.CredentialBlobSize == 0 {
                    &[][..]
                } else {
                    std::slice::from_raw_parts(
                        credential.CredentialBlob,
                        credential.CredentialBlobSize as usize,
                    )
                };
                String::from_utf8(bytes.to_vec())
                    .map(Some)
                    .map_err(|_| "invalid protected local credential encoding".to_owned())
            };
            unsafe { CredFree(raw.cast()) };
            result
        }

        fn create(&self, secret: &str) -> Result<String, String> {
            if secret.trim().is_empty() || secret.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
                return Err(
                    "local credential must be nonempty and fit the platform limit".to_owned(),
                );
            }
            let reference = fresh_reference();
            if self.read(&reference)?.is_some() {
                return Err("new local credential reference already exists".to_owned());
            }
            let mut target = target(&reference)?;
            let mut blob = secret.as_bytes().to_vec();
            let credential = CREDENTIALW {
                Type: CRED_TYPE_GENERIC,
                TargetName: target.as_mut_ptr(),
                CredentialBlobSize: blob.len() as u32,
                CredentialBlob: blob.as_mut_ptr(),
                Persist: CRED_PERSIST_LOCAL_MACHINE,
                ..Default::default()
            };
            let success = unsafe { CredWriteW(&credential, 0) } != 0;
            blob.fill(0);
            if !success {
                return Err("cannot save protected local credential".to_owned());
            }
            Ok(reference)
        }

        fn delete(&self, reference: &str) -> Result<(), String> {
            let target = target(reference)?;
            if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0
                && std::io::Error::last_os_error().raw_os_error() != Some(ERROR_NOT_FOUND as i32)
            {
                return Err("cannot delete protected local credential".to_owned());
            }
            Ok(())
        }
    }
}

#[cfg(not(windows))]
impl CredentialStore for SystemCredentials {
    fn read(&self, _: &str) -> Result<Option<String>, String> {
        Err("protected local credentials are currently supported only on Windows; use environment authentication".to_owned())
    }
    fn create(&self, _: &str) -> Result<String, String> {
        self.read("").map(|_| fresh_reference())
    }
    fn delete(&self, _: &str) -> Result<(), String> {
        self.read("").map(|_| ())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    #[ignore = "requires Windows Credential Manager access; run explicitly with --ignored on a supported host"]
    fn protected_store_roundtrip_uses_only_a_new_fake_credential() {
        let store = SystemCredentials;
        let reference = store.create("codebase-agent-fake-test-key").unwrap();
        let read = store.read(&reference);
        let deleted = store.delete(&reference);
        assert_eq!(
            read.unwrap().as_deref(),
            Some("codebase-agent-fake-test-key")
        );
        deleted.unwrap();
        assert!(store.read(&reference).unwrap().is_none());
    }
}
