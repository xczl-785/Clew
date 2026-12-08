//! Adapted from OpenAI Codex (Apache-2.0), mxc-sandbox/src/{policy,windows}.rs
//! at 59cd242d5ea7464c8450b9f50a802ffdba0a7407.
//! Local changes: explicit read-only snapshot only; explicit root failures are
//! fatal, generated inaccessible roots may be omitted; no Codex policy types.
use crate::request::{ExecutionRequest, RequestError};
use std::path::{Path, PathBuf};
use wxc_common::filesystem_object::{
    ExistingObjectComparison, compare_existing_filesystem_objects, normalize_object_conflicts,
};
use wxc_common::logger::{Logger, Mode};
use wxc_common::models::ContainerPolicy;

fn same(a: &Path, b: &Path) -> bool {
    compare_existing_filesystem_objects(a, b) == ExistingObjectComparison::Same
}

fn normalize(policy: &mut ContainerPolicy) -> Result<(), RequestError> {
    if let Some(value) = normalize_object_conflicts(policy, &mut Logger::new(Mode::Buffer))
        .map_err(|_| RequestError::PolicyNormalization)?
    {
        *policy = value;
    }
    Ok(())
}

pub(super) fn prepare(
    request: &ExecutionRequest,
    policy: &mut ContainerPolicy,
) -> Result<(), RequestError> {
    // Resolve explicit aliases before any generated grant can interact with them.
    normalize(policy)?;
    let explicit_roots: Vec<PathBuf> = policy
        .readonly_paths
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.parent().is_none())
        .collect();
    let roots = if let Some(snapshot) = &request.filesystem.readonly_volume_snapshot {
        discover(Path::new(&snapshot.policy_cwd), Path::new(&request.cwd))?
    } else {
        Vec::new()
    };
    if roots.is_empty() && explicit_roots.is_empty() {
        return Ok(());
    }
    for root in &roots {
        if !policy
            .readonly_paths
            .iter()
            .any(|p| same(root, Path::new(p)))
        {
            policy
                .readonly_paths
                .push(root.to_str().ok_or(RequestError::InvalidPath)?.to_owned());
        }
    }
    normalize(policy)?;
    let mut expanded = Vec::new();
    for value in &policy.readonly_paths {
        let path = Path::new(value);
        if path.parent().is_some() {
            expanded.push(value.clone());
            continue;
        }
        let explicit = explicit_roots.iter().any(|p| same(p, path) || p == path);
        let Some(entries) = read_volume_entries(path, explicit)? else {
            continue;
        };
        expanded.push(value.clone());
        for entry in entries {
            let child = entry.path();
            let Some(child_text) = child.to_str() else {
                continue;
            };
            if !same(&child, &child) {
                continue;
            }
            // An implicit read never downgrades an explicit write. Explicit read
            // aliases were already tightened by the first normalization above.
            if policy
                .readwrite_paths
                .iter()
                .any(|p| same(&child, Path::new(p)))
            {
                continue;
            }
            expanded.push(child_text.to_owned());
        }
    }
    expanded.sort();
    expanded.dedup();
    policy.readonly_paths = expanded;
    normalize(policy)
}

fn discover(policy_cwd: &Path, command_cwd: &Path) -> Result<Vec<PathBuf>, RequestError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mask = unsafe { GetLogicalDrives() };
    if mask == 0 {
        return Err(RequestError::VolumeDiscovery);
    }
    let mut roots: Vec<_> = (0..26)
        .filter(|i| mask & (1 << i) != 0)
        .map(|i| PathBuf::from(format!("{}:\\", (b'A' + i as u8) as char)))
        .collect();
    for cwd in [policy_cwd, command_cwd] {
        if let Some(root) = cwd.ancestors().last() {
            roots.push(root.to_path_buf());
        }
    }
    roots.sort();
    roots.dedup();
    roots.retain(|root| {
        let wide: Vec<_> = root.as_os_str().encode_wide().chain([0]).collect();
        // DRIVE_REMOTE = 4; avoid an extra Windows API feature for this constant.
        (unsafe { GetDriveTypeW(wide.as_ptr()) != 4 })
            || policy_cwd.starts_with(root)
            || command_cwd.starts_with(root)
            || same(root, root)
    });
    // Skip only unavailable generated roots before MXC object normalization.
    roots.retain(|root| {
        std::fs::read_dir(root)
            .err()
            .is_none_or(|e| !inaccessible(&e))
    });
    Ok(roots)
}

fn inaccessible(error: &std::io::Error) -> bool {
    use std::io::ErrorKind::*;
    matches!(
        error.kind(),
        PermissionDenied | NotFound | NetworkUnreachable | HostUnreachable
    ) || matches!(error.raw_os_error(), Some(21 | 53 | 1201 | 1167))
}

fn read_volume_entries(
    path: &Path,
    explicit: bool,
) -> Result<Option<Vec<std::fs::DirEntry>>, RequestError> {
    match std::fs::read_dir(path).and_then(|i| i.collect::<std::io::Result<Vec<_>>>()) {
        Ok(entries) => Ok(Some(entries)),
        Err(error) if !explicit && inaccessible(&error) => Ok(None),
        Err(_) => Err(RequestError::VolumeEnumeration),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_generated_root_can_be_omitted_but_explicit_root_fails() {
        let missing = std::env::current_dir()
            .unwrap()
            .join(format!("local/missing-volume-{}", std::process::id()));
        assert!(!missing.exists());
        assert!(read_volume_entries(&missing, false).unwrap().is_none());
        assert!(matches!(
            read_volume_entries(&missing, true),
            Err(RequestError::VolumeEnumeration)
        ));
    }
    #[test]
    fn malformed_root_is_fatal_even_when_generated() {
        let file = std::env::current_dir().unwrap().join("Cargo.toml");
        assert!(file.is_file());
        assert!(matches!(
            read_volume_entries(&file, false),
            Err(RequestError::VolumeEnumeration)
        ));
    }
}
