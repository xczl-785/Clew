//! Derived from OpenAI Codex, Apache-2.0, fixed commit
//! 013972416711fafcc05fee618d42d22d1a4e3c7c.
//! Source: codex-rs/sandboxing/src/seatbelt.rs and utils/absolute-path/src/system_aliases.rs.
//! Local changes: neutral explicit DTO and PathBuf; no Codex config, legacy policy,
//! glob, managed proxy or daemon-service dependencies. See SOURCES.md.

use crate::request::{Environment, ExecutionRequest, NetworkMode, RequestError};
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const BASE_POLICY: &str = include_str!("seatbelt_base_policy.sbpl");
const NETWORK_POLICY: &str = include_str!("seatbelt_network_policy.sbpl");
const PLATFORM_POLICY: &str = include_str!("seatbelt_read_only_platform_defaults.sbpl");
const PREFERENCES_POLICY: &str = include_str!("seatbelt_preferences_policy.sbpl");
const TLS_POLICY: &str = "(allow mach-lookup (global-name \"com.apple.TrustEvaluationAgent\"))\n";
pub const SANDBOX_EXECUTABLE: &str = "/usr/bin/sandbox-exec";

#[derive(Clone, Debug)]
pub struct PreparedCommand {
    pub argv: Vec<String>,
    pub cwd: String,
    pub environment: Vec<String>,
}

#[derive(Debug)]
enum SeatbeltPreparationError {
    FileSystem(String),
}
impl From<SeatbeltPreparationError> for RequestError {
    fn from(error: SeatbeltPreparationError) -> Self {
        let SeatbeltPreparationError::FileSystem(_diagnostic) = error;
        Self::PathUnavailable
    }
}

// Adapted from upstream normalize_path_for_sandbox. Resolve the existing ancestor
// as well, so a missing suffix under a symbolic alias still receives the same policy.
fn normalize_path_for_sandbox(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut current = path;
    let mut suffix = Vec::new();
    loop {
        match current.canonicalize() {
            Ok(mut physical) => {
                for part in suffix.into_iter().rev() {
                    physical.push(part);
                }
                return Some(physical);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                suffix.push(current.file_name()?.to_os_string());
                current = current.parent()?;
            }
            Err(_) => return None,
        }
    }
}

// Extracted from AbsolutePathBuf::normalize_system_aliases, using std PathBuf.
fn normalize_system_aliases(path: &Path) -> std::io::Result<PathBuf> {
    let Some(top_level) = path.ancestors().find(|ancestor| {
        ancestor.parent().is_some() && ancestor.parent().and_then(Path::parent).is_none()
    }) else {
        return Ok(path.to_path_buf());
    };
    match std::fs::symlink_metadata(top_level) {
        Ok(metadata) if metadata.file_type().is_symlink() => {}
        Ok(_) => return Ok(path.to_path_buf()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(path.to_path_buf()),
        Err(error) => return Err(error),
    }
    let canonical_top_level = std::fs::canonicalize(top_level)?;
    let suffix = path
        .strip_prefix(top_level)
        .map_err(std::io::Error::other)?;
    Ok(canonical_top_level.join(suffix))
}

#[derive(Debug, Clone)]
struct SeatbeltAccessRoot {
    root: PathBuf,
    excluded_subpaths: Vec<PathBuf>,
    protected_metadata_names: Vec<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SeatbeltAccessKind {
    Read,
    Write,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SeatbeltPathMatch {
    Literal,
    Subpath,
}

#[derive(Debug)]
enum NormalizedWritableRoot {
    Subpath(PathBuf),
    Literal(PathBuf),
}

fn nested_symlink_component(path: &Path) -> Option<&Path> {
    // Keep top-level macOS aliases such as `/tmp -> /private/tmp` compatible,
    // but reject symlinks in user-controlled path components.
    path.ancestors().find(|ancestor| {
        let Ok(metadata) = std::fs::symlink_metadata(ancestor) else {
            return false;
        };
        metadata.file_type().is_symlink() && ancestor.parent().and_then(Path::parent).is_some()
    })
}

fn normalize_top_level_alias_for_sandbox(
    path: PathBuf,
) -> Result<PathBuf, SeatbeltPreparationError> {
    normalize_system_aliases(&path).map_err(|err| {
        SeatbeltPreparationError::FileSystem(format!(
            "failed to normalize top-level alias for path {}: {err}",
            path.display()
        ))
    })
}

fn normalize_writable_root_for_sandbox(
    root: PathBuf,
    allowed_symlinked_host_home: Option<&PathBuf>,
) -> Result<NormalizedWritableRoot, SeatbeltPreparationError> {
    let allow_symlinks = allowed_symlinked_host_home.is_some_and(|home| {
        root.as_path().starts_with(home.as_path())
            || normalize_path_for_sandbox(home.as_path())
                .is_some_and(|target| root.as_path().starts_with(target.as_path()))
    });
    if !allow_symlinks && let Some(symlink) = nested_symlink_component(root.as_path()) {
        return Err(SeatbeltPreparationError::FileSystem(format!(
            "writable root {} contains unsupported symlink component {}",
            root.display(),
            symlink.display()
        )));
    }

    let normalized = if allow_symlinks {
        // This explicit opt-out trusts the current target, including targets
        // outside host home and links changed by an earlier command.
        normalize_path_for_sandbox(root.as_path()).unwrap_or(root)
    } else {
        // Otherwise preserve mutable components instead of granting their targets.
        normalize_top_level_alias_for_sandbox(root)?
    };

    let metadata = match std::fs::symlink_metadata(normalized.as_path()) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return Ok(NormalizedWritableRoot::Subpath(normalized));
        }
        Err(err) => {
            return Err(SeatbeltPreparationError::FileSystem(format!(
                "failed to inspect Seatbelt writable root {}: {err}",
                normalized.display()
            )));
        }
    };
    if metadata.is_dir() {
        return Ok(NormalizedWritableRoot::Subpath(normalized));
    }

    Ok(NormalizedWritableRoot::Literal(normalized))
}

fn build_seatbelt_access_policy(
    access_kind: SeatbeltAccessKind,
    roots: Vec<SeatbeltAccessRoot>,
    allowed_symlinked_host_home: Option<&PathBuf>,
) -> Result<(String, Vec<(String, PathBuf)>), SeatbeltPreparationError> {
    let mut policy_components = Vec::new();
    let mut root_anchor_denies = Vec::new();
    let mut params = Vec::new();
    let (action, param_prefix) = match access_kind {
        SeatbeltAccessKind::Read => ("file-read*", "READABLE_ROOT"),
        SeatbeltAccessKind::Write => ("file-write*", "WRITABLE_ROOT"),
    };

    for (index, access_root) in roots.into_iter().enumerate() {
        let (root, path_match) = match access_kind {
            SeatbeltAccessKind::Read => {
                let root = normalize_path_for_sandbox(access_root.root.as_path())
                    .unwrap_or(access_root.root);
                (root, SeatbeltPathMatch::Subpath)
            }
            SeatbeltAccessKind::Write => {
                match normalize_writable_root_for_sandbox(
                    access_root.root,
                    allowed_symlinked_host_home,
                )? {
                    NormalizedWritableRoot::Subpath(root) => (root, SeatbeltPathMatch::Subpath),
                    NormalizedWritableRoot::Literal(root) => (root, SeatbeltPathMatch::Literal),
                }
            }
        };
        let root_param = format!("{param_prefix}_{index}");
        params.push((root_param.clone(), root.clone()));
        if access_kind == SeatbeltAccessKind::Write {
            // A sandboxed process must not be able to replace an authority
            // boundary that will be reused to build the next sandbox policy.
            root_anchor_denies.push(format!(
                "(deny file-write-unlink (require-all (literal (param \"{root_param}\")) (vnode-type DIRECTORY)))"
            ));
        }
        let root_filter = match path_match {
            SeatbeltPathMatch::Literal => format!("(literal (param \"{root_param}\"))"),
            SeatbeltPathMatch::Subpath => format!("(subpath (param \"{root_param}\"))"),
        };

        if access_root.excluded_subpaths.is_empty()
            && access_root.protected_metadata_names.is_empty()
        {
            policy_components.push(root_filter);
            continue;
        }

        let mut require_parts = vec![root_filter];
        for (excluded_index, excluded_subpath) in
            access_root.excluded_subpaths.into_iter().enumerate()
        {
            let excluded_param = format!("{param_prefix}_{index}_EXCLUDED_{excluded_index}");
            let excluded_subpaths = match access_kind {
                SeatbeltAccessKind::Read => vec![(
                    excluded_param.clone(),
                    normalize_path_for_sandbox(excluded_subpath.as_path())
                        .unwrap_or(excluded_subpath),
                )],
                SeatbeltAccessKind::Write => {
                    let logical = normalize_top_level_alias_for_sandbox(excluded_subpath)?;
                    let resolved = normalize_path_for_sandbox(logical.as_path())
                        .filter(|resolved| resolved != &logical);
                    let mut paths = vec![(excluded_param.clone(), logical)];
                    if let Some(resolved) = resolved {
                        paths.push((format!("{excluded_param}_RESOLVED"), resolved));
                    }
                    paths
                }
            };
            for (excluded_param, excluded_subpath) in excluded_subpaths {
                params.push((excluded_param.clone(), excluded_subpath));
                // Exclude both the exact protected path and anything beneath it.
                // `subpath` alone leaves a gap for first-time creation of the
                // protected directory itself, such as `mkdir .codex`.
                require_parts.push(format!(
                    "(require-not (literal (param \"{excluded_param}\")))"
                ));
                require_parts.push(format!(
                    "(require-not (subpath (param \"{excluded_param}\")))"
                ));
            }
        }
        for metadata_name in access_root.protected_metadata_names {
            let regex =
                seatbelt_protected_metadata_name_regex(&root, &metadata_name).replace('"', "\\\"");
            require_parts.push(format!(r#"(require-not (regex #"{regex}"))"#));
        }
        policy_components.push(format!("(require-all {} )", require_parts.join(" ")));
    }

    if policy_components.is_empty() {
        Ok((String::new(), Vec::new()))
    } else {
        let mut policies = vec![format!(
            "(allow {action}\n{}\n)",
            policy_components.join(" ")
        )];
        policies.extend(root_anchor_denies);
        Ok((policies.join("\n"), params))
    }
}

fn seatbelt_protected_metadata_name_regex(root: &PathBuf, name: &str) -> String {
    let mut root = root.to_string_lossy().to_string();
    while root.len() > 1 && root.ends_with('/') {
        root.pop();
    }
    let root = regex_lite::escape(&root);
    let name = regex_lite::escape(name);
    if root == "/" {
        format!(r#"^/{name}(/.*)?$"#)
    } else {
        format!(r#"^{root}/{name}(/.*)?$"#)
    }
}

fn normalized_paths(paths: &[String]) -> Result<Vec<PathBuf>, RequestError> {
    let mut result = BTreeSet::new();
    for path in paths {
        let logical =
            normalize_path_for_sandbox(Path::new(path)).ok_or(RequestError::PathUnavailable)?;
        let physical = normalize_path_for_sandbox(&logical).ok_or(RequestError::PathUnavailable)?;
        result.insert(logical);
        result.insert(physical);
    }
    Ok(result.into_iter().collect())
}

/// Prepare only: this does not execute or silently retry an uncontained command.
pub fn prepare(request: &ExecutionRequest) -> Result<PreparedCommand, RequestError> {
    request.validate()?;
    let Environment::Explicit(environment) = &request.environment else {
        return Err(RequestError::UnsupportedPolicy);
    };
    let cwd =
        normalize_path_for_sandbox(Path::new(&request.cwd)).ok_or(RequestError::PathUnavailable)?;
    if !cwd.is_dir() {
        return Err(RequestError::PathUnavailable);
    }
    let filesystem = &request.filesystem;
    let denied = normalized_paths(&filesystem.denied)?;
    let readonly = normalized_paths(&filesystem.readonly)?;
    // These roots were explicitly authorized by the host. Bind their current
    // physical targets once; child symlinks do not gain separate write grants.
    let explicit_writes: Vec<PathBuf> = filesystem
        .readwrite
        .iter()
        .map(|path| {
            normalize_path_for_sandbox(Path::new(path)).ok_or(RequestError::PathUnavailable)
        })
        .collect::<Result<_, _>>()?;
    if denied.iter().any(|path| cwd.starts_with(path)) {
        return Err(RequestError::UnsupportedPolicy);
    }
    // Clew does not support re-opening a denied tree. Reject rather than letting
    // a deeper writable grant or an implicit scratch grant change that intent.
    if explicit_writes
        .iter()
        .any(|root| denied.iter().any(|path| root.starts_with(path)))
    {
        return Err(RequestError::UnsupportedPolicy);
    }
    let mut writable_paths = explicit_writes.clone();
    if filesystem.include_temp {
        // Upstream's process scratch roots, lowered through the same exclusions.
        for path in [
            PathBuf::from("/private/tmp"),
            PathBuf::from("/private/var/tmp"),
            std::env::temp_dir(),
        ] {
            let path = normalize_path_for_sandbox(&path).ok_or(RequestError::PathUnavailable)?;
            if !readonly
                .iter()
                .chain(&denied)
                .any(|restricted| path.starts_with(restricted))
            {
                writable_paths.push(path);
            }
        }
    }
    writable_paths.sort();
    writable_paths.dedup();
    let write_roots = writable_paths
        .iter()
        .map(|root| SeatbeltAccessRoot {
            root: root.clone(),
            excluded_subpaths: readonly
                .iter()
                .chain(&denied)
                .filter(|path| path.starts_with(root))
                .cloned()
                .collect(),
            protected_metadata_names: Vec::new(),
        })
        .collect();
    let (write_policy, write_params) =
        build_seatbelt_access_policy(SeatbeltAccessKind::Write, write_roots, None)?;
    let read_paths = if filesystem.broad_read {
        vec![PathBuf::from("/")]
    } else {
        let mut roots = normalized_paths(&filesystem.readonly)?;
        roots.extend(writable_paths.iter().cloned());
        roots.sort();
        roots.dedup();
        roots
    };
    let read_roots = read_paths
        .into_iter()
        .map(|root| SeatbeltAccessRoot {
            excluded_subpaths: denied
                .iter()
                .filter(|path| path.starts_with(&root))
                .cloned()
                .collect(),
            root,
            protected_metadata_names: Vec::new(),
        })
        .collect();
    let (read_policy, read_params) =
        build_seatbelt_access_policy(SeatbeltAccessKind::Read, read_roots, None)?;
    let mut sections = vec![BASE_POLICY.to_string(), read_policy, write_policy];
    if filesystem.broad_read {
        sections.push(PREFERENCES_POLICY.to_string());
    }
    if filesystem.include_platform_defaults {
        sections.push(PLATFORM_POLICY.to_string());
        sections.push("(allow file-read* (subpath \"/Applications\"))".to_string());
    }
    if request.network == NetworkMode::Allow {
        // Same no-proxy unrestricted-network branch as upstream. There is no
        // managed-proxy or implicit loopback exception in this request surface.
        sections.push(format!(
            "(allow network-outbound)\n(allow network-inbound)\n{NETWORK_POLICY}{TLS_POLICY}"
        ));
    }
    sections.push("(deny mach-lookup (xpc-service-name-prefix \"\"))".to_string());
    // Preserve upstream's explicit read-only descriptor mutation protections.
    sections.push("(deny system-fcntl (fcntl-command 80 110))".to_string());
    let mut params = read_params;
    params.extend(write_params);
    // Platform/default grants must not reopen explicit restrictions. For a
    // read-only root only a strictly deeper explicit write may override it,
    // matching the host permission precedence; the access lowerer handles the
    // matching excludes on each write grant.
    for (index, path) in readonly.iter().enumerate() {
        let key = format!("READONLY_{index}");
        params.push((key.clone(), path.clone()));
        let mut filters = vec![format!(
            "(require-any (literal (param \"{key}\")) (subpath (param \"{key}\")))"
        )];
        for (write_index, writer) in explicit_writes.iter().enumerate() {
            if writer != path && writer.starts_with(path) {
                let child_key = format!("READONLY_{index}_WRITE_{write_index}");
                params.push((child_key.clone(), writer.clone()));
                filters.push(format!("(require-not (literal (param \"{child_key}\")))"));
                filters.push(format!("(require-not (subpath (param \"{child_key}\")))"));
            }
        }
        sections.push(format!(
            "(deny file-write* file-write-data (require-all {}))",
            filters.join(" ")
        ));
        sections.push(format!(
            "(deny network-outbound (remote unix-socket (require-all {})))",
            filters.join(" ")
        ));
    }
    for (index, path) in denied.iter().enumerate() {
        let key = format!("DENIED_{index}");
        params.push((key.clone(), path.clone()));
        sections.push(format!(
            "(deny file-read* file-read-data file-read-metadata file-write* file-write-data (literal (param \"{key}\")) (subpath (param \"{key}\")))"
        ));
        sections.push(format!("(deny network-outbound (remote unix-socket (literal (param \"{key}\")) (subpath (param \"{key}\"))))"));
    }
    // Extracted from upstream's protected_ancestor_params loop: deny moving
    // read-only/denied descendants out of their pathname carveouts.
    let mut ancestors = BTreeSet::new();
    for restricted in readonly.iter().chain(&denied) {
        for writer in &writable_paths {
            if !restricted.starts_with(writer) {
                continue;
            }
            for ancestor in restricted.ancestors().skip(1) {
                if !ancestor.starts_with(writer) {
                    break;
                }
                ancestors.insert(ancestor.to_path_buf());
            }
        }
    }
    for (index, path) in ancestors.into_iter().enumerate() {
        let key = format!("PROTECTED_ANCESTOR_{index}");
        params.push((key.clone(), path));
        sections.push(format!("(deny file-write-unlink (require-all (vnode-type DIRECTORY) (literal (param \"{key}\"))))"));
    }
    let mut argv = vec![
        SANDBOX_EXECUTABLE.to_string(),
        "-p".into(),
        sections.join("\n"),
    ];
    argv.extend(
        params
            .into_iter()
            .map(|(key, path)| format!("-D{key}={}", path.display())),
    );
    argv.push("--".into());
    argv.extend(request.argv.iter().cloned());
    Ok(PreparedCommand {
        argv,
        cwd: cwd
            .to_str()
            .ok_or(RequestError::InvalidRequest)?
            .to_string(),
        environment: environment.clone(),
    })
}
