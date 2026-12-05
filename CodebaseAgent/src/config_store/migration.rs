//! Startup-only transition away from the former ordinary-tool defaults.
//! Normal reads never call this module. The format marker is committed in the
//! same file as the migration, so restoring or editing it is not a split write.

use super::*;
use serde_json::{Value, json};

const DEFAULTS_VERSION: u32 = 1;

impl ConfigStore {
    pub(crate) fn load_for_startup(&self, selected_path: &Path) -> Result<ConfigSnapshot, Text> {
        let base = self.load()?;
        let Some(next) = migration_bytes(&base) else {
            return Ok(base);
        };
        // Selecting a link, a protected in-repo location, or an explicitly
        // read-only document is not permission to replace it at startup.
        if !fs::symlink_metadata(selected_path)
            .is_ok_and(|metadata| metadata.is_file() && !metadata.permissions().readonly())
            // A writable parent can permit rename even when this principal may
            // not write the file itself. Probe non-truncating write access.
            || OpenOptions::new().write(true).open(selected_path).is_err()
        {
            return Ok(base);
        }
        match self.logged_change("migrate_tool_defaults", || {
            self.commit_tool_defaults(&base, next, replace_file)
        }) {
            Ok(saved) => Ok(saved),
            // Preserve the application's ability to use the actual file. In a
            // CAS race, especially, don't publish a stale startup snapshot.
            Err(_) => self.load_unobserved(),
        }
    }

    pub(super) fn commit_explicit_restore(
        &self,
        base: &ConfigSnapshot,
        bytes: Vec<u8>,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        self.commit(base, mark_explicit_restore(bytes)?)
    }

    fn commit_tool_defaults(
        &self,
        base: &ConfigSnapshot,
        bytes: Vec<u8>,
        replace_current: impl FnOnce(&Path, &Path) -> Result<(), String>,
    ) -> Result<ConfigSnapshot, ConfigStoreError> {
        self.commit_with_io(
            base,
            bytes,
            |path| create_private_temporary(path, self.path()),
            replace_current,
        )
    }
}

fn old_defaults(value: &Value) -> bool {
    value["tools"].as_object().is_some_and(|tools| {
        !tools.contains_key("defaults_version")
            && tools.get("parallel_limit") == Some(&json!(2))
            && matches!(tools.get("execution_capacity"), Some(value) if value.is_null() || value == &json!(2))
    })
}

fn migration_bytes(base: &ConfigSnapshot) -> Option<Vec<u8>> {
    base.document.as_ref().ok()?;
    let mut value: Value = serde_json::from_slice(base.version.as_deref()?).ok()?;
    if !old_defaults(&value) {
        return None;
    }
    // Edit only the legacy envelope in the actual file, without materializing
    // unrelated defaults from the typed runtime or touching credential stores.
    value["tools"] = json!({"defaults_version": DEFAULTS_VERSION});
    encode(&value).ok()
}

pub(super) fn encode_save(
    base: &ConfigSnapshot,
    document: &ConfigFile,
) -> Result<Vec<u8>, ConfigStoreError> {
    // Desktop settings can save before the first managed runtime starts. An
    // unrelated save must not freeze old defaults or erase their null marker.
    if let Ok(previous) = &base.document
        && document.tools.defaults_version == previous.tools.defaults_version
        && document.tools.parallel_limit == previous.tools.parallel_limit
        && document.tools.execution_capacity == previous.tools.execution_capacity
        && let Some(original) = base.version.as_deref()
        && let Ok(original) = serde_json::from_slice::<Value>(original)
        && old_defaults(&original)
    {
        let mut value = serde_json::to_value(document)
            .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
        value["tools"] = original["tools"].clone();
        return encode(&value);
    }
    if document.tools.defaults_version.is_some() {
        return encode(document);
    }
    let mut document = document.clone();
    document.tools.defaults_version = Some(DEFAULTS_VERSION);
    encode(&document)
}

fn mark_explicit_restore(bytes: Vec<u8>) -> Result<Vec<u8>, ConfigStoreError> {
    let mut value: Value = serde_json::from_slice(&bytes)
        .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::BackupUnavailable))?;
    if !old_defaults(&value) {
        return Ok(bytes);
    }
    // Keep the restored limits, adding only the format guard. A repeat launch
    // must not undo the user's explicit restore and rotate the backup again.
    value["tools"]["defaults_version"] = json!(DEFAULTS_VERSION);
    encode(&value)
}

fn encode(value: &impl serde::Serialize) -> Result<Vec<u8>, ConfigStoreError> {
    let mut bytes = serde_json::to_vec_pretty(value)
        .map_err(|_| ConfigStoreError::new(ConfigStoreErrorKind::WriteFailed))?;
    bytes.push(b'\n');
    Ok(bytes)
}

#[cfg(unix)]
fn create_private_temporary(path: &Path, _: &Path) -> std::io::Result<fs::File> {
    use std::os::unix::fs::OpenOptionsExt;
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
}

#[cfg(windows)]
fn create_private_temporary(path: &Path, source: &Path) -> std::io::Result<fs::File> {
    use std::io;
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::{ERROR_SUCCESS, GENERIC_WRITE, LocalFree};
    use windows_sys::Win32::Security::{
        Authorization::{GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo},
        DACL_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
    };
    use windows_sys::Win32::Storage::FileSystem::WRITE_DAC;

    // The new files must not expose content via a weaker inherited directory
    // DACL. Copy the source's DACL by handle while the exclusive temp is empty.
    struct Descriptor(PSECURITY_DESCRIPTOR);
    impl Drop for Descriptor {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: GetSecurityInfo allocates the returned descriptor with LocalAlloc.
                unsafe { LocalFree(self.0) };
            }
        }
    }

    let source = fs::File::open(source)?;
    let mut dacl = null_mut();
    let mut descriptor = Descriptor(null_mut());
    // SAFETY: both out-pointers refer to live locals, and the handle stays
    // alive; the ACL points into the descriptor until Descriptor is dropped.
    let result = unsafe {
        GetSecurityInfo(
            source.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor.0,
        )
    };
    if result != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    if dacl.is_null() {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "no source DACL",
        ));
    }
    let temporary = OpenOptions::new()
        .write(true)
        .create_new(true)
        .access_mode(GENERIC_WRITE | WRITE_DAC)
        .share_mode(0)
        .open(path)?;
    // SAFETY: the file handle and source descriptor remain live; the DACL is
    // non-null. No owner/group/SACL fields are changed.
    let result = unsafe {
        SetSecurityInfo(
            temporary.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            dacl,
            null(),
        )
    };
    if result != ERROR_SUCCESS {
        drop(temporary);
        let _ = fs::remove_file(path);
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    Ok(temporary)
}

#[cfg(not(any(unix, windows)))]
fn create_private_temporary(_: &Path, _: &Path) -> std::io::Result<fs::File> {
    Err(std::io::Error::new(
        ErrorKind::Unsupported,
        "private config write unsupported",
    ))
}

#[cfg(test)]
mod tests;
