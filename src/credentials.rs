//! Explicit authentication storage; no plaintext fallback and no secret diagnostics.

use std::sync::atomic::{AtomicU64, Ordering};

const BEARER_PREFIX: &str = "mcp-bearer-";

pub(crate) fn valid_reference(reference: &str) -> bool {
    valid_native_reference(reference) && !reference.starts_with(BEARER_PREFIX)
}

fn valid_native_reference(reference: &str) -> bool {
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

// The MCP account is a protected record in a separate native namespace. It
// must never be accepted as a model credential reference or expose that key.
#[cfg(all(test, target_os = "macos"))]
pub(crate) use macos::PrivateMcpTestVault;
#[cfg(target_os = "macos")]
pub(crate) use macos::{mcp_clear, mcp_read, mcp_write};

impl SystemCredentials {
    /// Support is a platform fact, not an assertion that a vault is unlocked or accessible.
    pub(crate) const fn supported() -> bool {
        cfg!(any(windows, target_os = "macos"))
    }

    pub(crate) fn create_mcp_bearer(&self, secret: &str) -> Result<String, String> {
        #[cfg(any(windows, target_os = "macos"))]
        {
            self.create_with_reference(format!("{BEARER_PREFIX}{}", fresh_reference()), secret)
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = secret;
            Err("protected local credentials are not supported".into())
        }
    }
}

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
        if !valid_native_reference(reference) {
            return Err("invalid local credential reference".to_owned());
        }
        Ok(format!("Clew/{reference}")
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
            self.create_with_reference(fresh_reference(), secret)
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

    impl SystemCredentials {
        pub(super) fn create_with_reference(
            &self,
            reference: String,
            secret: &str,
        ) -> Result<String, String> {
            if secret.trim().is_empty() || secret.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
                return Err(
                    "local credential must be nonempty and fit the platform limit".to_owned(),
                );
            }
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
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use security_framework::{
        item::{ItemClass, ItemSearchOptions},
        os::macos::keychain::{SecKeychain, SecPreferencesDomain},
    };
    use security_framework_sys::base::errSecItemNotFound;

    const SERVICE: &str = "Clew/model-service";
    #[cfg(not(test))]
    const MCP_SERVICE: &str = "Clew/mcp-oauth-v1";
    #[cfg(not(test))]
    const MCP_RECORD_LIMIT: usize = 64 * 1024;

    fn check_mcp_account(account: &str) -> Result<(), String> {
        (account.len() == 64 && account.bytes().all(|b| b.is_ascii_hexdigit()))
            .then_some(())
            .ok_or_else(|| "protected MCP account unavailable".to_owned())
    }

    #[cfg(not(test))]
    fn mcp_read_exact(keychain: &SecKeychain, account: &str) -> Result<Option<Vec<u8>>, String> {
        match keychain.find_generic_password(MCP_SERVICE, account) {
            Ok((secret, _)) if secret.as_ref().len() <= MCP_RECORD_LIMIT => {
                Ok(Some(secret.as_ref().to_vec()))
            }
            Ok(_) => Err("protected MCP record unavailable".to_owned()),
            Err(e) if e.code() == errSecItemNotFound => Ok(None),
            Err(e) => Err(native_error(e)),
        }
    }

    #[cfg(not(test))]
    fn mcp_write_exact(keychain: &SecKeychain, account: &str, value: &[u8]) -> Result<(), String> {
        if value.is_empty() || value.len() > MCP_RECORD_LIMIT {
            return Err("protected MCP record unavailable".to_owned());
        }
        match keychain.find_generic_password(MCP_SERVICE, account) {
            Ok((_, mut old)) => old.set_password(value).map_err(native_error),
            Err(e) if e.code() == errSecItemNotFound => keychain
                .add_generic_password(MCP_SERVICE, account, value)
                .map_err(native_error),
            Err(e) => Err(native_error(e)),
        }
    }

    #[cfg(not(test))]
    pub(crate) fn mcp_clear(account: &str) -> Result<(), String> {
        check_mcp_account(account)?;
        without_prompt(|| mcp_clear_exact(&user_keychain()?, account))
    }

    #[cfg(not(test))]
    fn mcp_clear_exact(keychain: &SecKeychain, account: &str) -> Result<(), String> {
        match ItemSearchOptions::new()
            .keychains(std::slice::from_ref(keychain))
            .class(ItemClass::generic_password())
            .service(MCP_SERVICE)
            .account(account)
            .delete()
        {
            Ok(()) => Ok(()),
            Err(e) if e.code() == errSecItemNotFound => Ok(()),
            Err(e) => Err(native_error(e)),
        }
    }

    #[cfg(test)]
    pub(crate) fn mcp_clear(account: &str) -> Result<(), String> {
        check_mcp_account(account)?;
        Err("use an isolated MCP fixture".into())
    }

    #[cfg(not(test))]
    pub(crate) fn mcp_read(account: &str) -> Result<Option<Vec<u8>>, String> {
        check_mcp_account(account)?;
        without_prompt(|| mcp_read_exact(&user_keychain()?, account))
    }

    #[cfg(not(test))]
    pub(crate) fn mcp_write(account: &str, value: &[u8]) -> Result<(), String> {
        check_mcp_account(account)?;
        without_prompt(|| mcp_write_exact(&user_keychain()?, account, value))
    }

    // A test binary cannot reach the user's native MCP Keychain at all.
    #[cfg(test)]
    pub(crate) fn mcp_read(account: &str) -> Result<Option<Vec<u8>>, String> {
        check_mcp_account(account)?;
        Err("use an isolated MCP fixture".into())
    }

    #[cfg(test)]
    pub(crate) fn mcp_write(account: &str, _: &[u8]) -> Result<(), String> {
        check_mcp_account(account)?;
        Err("use an isolated MCP fixture".into())
    }
    // Match the application credential size limit on Windows.
    const MAX_BYTES: usize = 2560;

    fn native_error(_: security_framework::base::Error) -> String {
        "macOS Keychain access failed; check that your user keychain is unlocked and this Clew executable has access".to_owned()
    }

    // Keychain Services' UI permission is process-wide. Scope/serialize the no-prompt
    // guard in this client only. Never unlock the keychain, edit its ACL or change prefs.
    fn without_prompt<T>(run: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
        static GUARD: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _serial = GUARD
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _no_ui = if SecKeychain::user_interaction_allowed().map_err(native_error)? {
            Some(SecKeychain::disable_user_interaction().map_err(native_error)?)
        } else {
            None
        };
        run()
    }

    // Select exactly one per-user keychain, never the machine-wide or global search list.
    fn user_keychain() -> Result<SecKeychain, String> {
        SecKeychain::default_for_domain(SecPreferencesDomain::User).map_err(native_error)
    }

    fn validate_ref(reference: &str) -> Result<(), String> {
        valid_native_reference(reference)
            .then_some(())
            .ok_or_else(|| "invalid local credential reference".to_owned())
    }

    fn read_exact(keychain: &SecKeychain, reference: &str) -> Result<Option<String>, String> {
        match keychain.find_generic_password(SERVICE, reference) {
            Ok((secret, _)) => std::str::from_utf8(secret.as_ref())
                .map(|s| Some(s.to_owned()))
                .map_err(|_| "invalid protected local credential encoding".to_owned()),
            Err(e) if e.code() == errSecItemNotFound => Ok(None),
            Err(e) => Err(native_error(e)),
        }
    }

    fn insert_exact(keychain: &SecKeychain, reference: &str, secret: &str) -> Result<(), String> {
        // Add-only (not set/upsert). A collision must never overwrite even another Clew item.
        keychain
            .add_generic_password(SERVICE, reference, secret.as_bytes())
            .map_err(native_error)
    }

    fn delete_exact(keychain: &SecKeychain, reference: &str) -> Result<(), String> {
        match ItemSearchOptions::new()
            .keychains(std::slice::from_ref(keychain))
            .class(ItemClass::generic_password())
            .service(SERVICE)
            .account(reference)
            .delete()
        {
            Ok(()) => Ok(()),
            Err(e) if e.code() == errSecItemNotFound => Ok(()),
            Err(e) => Err(native_error(e)),
        }
    }

    impl CredentialStore for SystemCredentials {
        fn read(&self, reference: &str) -> Result<Option<String>, String> {
            validate_ref(reference)?;
            without_prompt(|| read_exact(&user_keychain()?, reference))
        }

        fn create(&self, secret: &str) -> Result<String, String> {
            self.create_with_reference(fresh_reference(), secret)
        }

        fn delete(&self, reference: &str) -> Result<(), String> {
            validate_ref(reference)?;
            without_prompt(|| delete_exact(&user_keychain()?, reference))
        }
    }

    impl SystemCredentials {
        pub(super) fn create_with_reference(
            &self,
            reference: String,
            secret: &str,
        ) -> Result<String, String> {
            if secret.trim().is_empty() || secret.len() > MAX_BYTES {
                return Err(
                    "local credential must be nonempty and fit the platform limit".to_owned(),
                );
            }
            without_prompt(|| {
                insert_exact(&user_keychain()?, &reference, secret)?;
                Ok(reference)
            })
        }
    }

    /// Private test file only. Never changes the default keychain or its search list.
    #[cfg(test)]
    pub(crate) struct PrivateMcpTestVault {
        keychain: SecKeychain,
        _directory: tempfile::TempDir,
    }

    #[cfg(test)]
    impl PrivateMcpTestVault {
        pub(crate) fn new() -> Result<Self, String> {
            use security_framework::os::macos::keychain::CreateOptions;
            let directory = tempfile::tempdir().map_err(|error| error.to_string())?;
            let keychain = without_prompt(|| {
                CreateOptions::new()
                    .password("private-clew-test-file")
                    .prompt_user(false)
                    .create(directory.path().join("fixture.keychain"))
                    .map_err(native_error)
            })?;
            Ok(Self {
                keychain,
                _directory: directory,
            })
        }

        pub(crate) fn create(&self, secret: &str) -> Result<String, String> {
            let reference = format!("{BEARER_PREFIX}{}", fresh_reference());
            without_prompt(|| insert_exact(&self.keychain, &reference, secret))?;
            Ok(reference)
        }

        pub(crate) fn read(&self, reference: &str) -> Result<Option<String>, String> {
            without_prompt(|| read_exact(&self.keychain, reference))
        }

        pub(crate) fn delete(&self, reference: &str) -> Result<(), String> {
            without_prompt(|| delete_exact(&self.keychain, reference))
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use security_framework::os::macos::keychain::CreateOptions;

        #[test]
        fn malformed_requests_are_rejected_before_opening_any_keychain() {
            assert!(SystemCredentials.read("not/a/reference").is_err());
            assert!(SystemCredentials.delete("").is_err());
            assert!(SystemCredentials.create("  ").is_err());
            assert!(
                SystemCredentials
                    .create(&"x".repeat(MAX_BYTES + 1))
                    .is_err()
            );
        }

        #[test]
        #[ignore = "manual macOS QA: native cleanup tool, synthetic items in two private files only"]
        fn external_cleanup_of_new_fixture_item_is_exact_and_unattended() {
            use std::process::{Command, Stdio};
            use std::time::{Duration, Instant};
            let dir = tempfile::tempdir().unwrap();
            let item = fresh_reference();
            without_prompt(|| {
                let create = |name: &str| CreateOptions::new()
                    .password("fixture-private-file-only").prompt_user(false)
                    .create(dir.path().join(name)).map_err(native_error);
                let one = create("fixture-one.keychain")?;
                let two = create("fixture-two.keychain")?;
                insert_exact(&one, &item, "synthetic-one")?;
                insert_exact(&two, &item, "synthetic-two")?;
                // A different executable removes exactly our new item, never the secret
                // or a whole keychain. No interactive fallback if the OS wants a person.
                let mut child = Command::new("/usr/bin/security")
                    .args(["delete-generic-password", "-s", SERVICE, "-a", &item])
                    .arg(dir.path().join("fixture-one.keychain"))
                    .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
                    .spawn().unwrap();
                let started = Instant::now();
                loop {
                    if let Some(status) = child.try_wait().unwrap() {
                        assert!(status.success(), "native cleanup did not succeed");
                        break;
                    }
                    if started.elapsed() > Duration::from_secs(2) {
                        let _ = child.kill();
                        let _ = child.wait();
                        panic!("native cleanup did not finish unattended; do not test against the user vault");
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                assert!(read_exact(&one, &item)?.is_none());
                assert!(read_exact(&two, &item)?.as_deref() == Some("synthetic-two"));
                delete_exact(&two, &item)?;
                Ok(())
            }).unwrap();
        }

        #[test]
        fn macos_private_keychain_isolated_roundtrip_and_scope() {
            // Explicit private files, not the user's default keychain or search list.
            // Apple's StorageManager does not register these non-login/system paths.
            let dir = tempfile::tempdir().unwrap();
            without_prompt(|| {
                let create = |name: &str| {
                    CreateOptions::new()
                        .password("fixture-private-file-only")
                        .prompt_user(false)
                        .create(dir.path().join(name))
                        .map_err(native_error)
                };
                let one = create("fixture-one.keychain")?;
                let two = create("fixture-two.keychain")?;
                let reference = fresh_reference();
                assert!(read_exact(&one, &reference)?.is_none());
                insert_exact(&one, &reference, "synthetic-one")?;
                insert_exact(&two, &reference, "synthetic-two")?;
                assert!(insert_exact(&one, &reference, "must-not-replace").is_err());
                assert!(read_exact(&one, &reference)?.as_deref() == Some("synthetic-one"));
                delete_exact(&one, &reference)?;
                delete_exact(&one, &reference)?;
                assert!(read_exact(&one, &reference)?.is_none());
                assert!(read_exact(&two, &reference)?.as_deref() == Some("synthetic-two"));
                delete_exact(&two, &reference)?;
                assert!(read_exact(&two, &reference)?.is_none());
                Ok(())
            })
            .unwrap();
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
impl CredentialStore for SystemCredentials {
    fn read(&self, _: &str) -> Result<Option<String>, String> {
        Err("protected local credentials are currently supported only on macOS and Windows; use environment authentication".to_owned())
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
        let reference = store.create("clew-fake-test-key").unwrap();
        let read = store.read(&reference);
        let deleted = store.delete(&reference);
        assert_eq!(read.unwrap().as_deref(), Some("clew-fake-test-key"));
        deleted.unwrap();
        assert!(store.read(&reference).unwrap().is_none());
    }
}
