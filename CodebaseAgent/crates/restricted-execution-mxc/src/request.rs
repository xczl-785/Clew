//! Explicit, immutable inputs for the initial Windows execution slice.
//!
//! Backend policy conversion lives in helper_backend; this host interface has no SDK types.
//! Local validation: independent DTOs; explicit paths and opt-in read-only volume
//! snapshots; no glob, platform-default grants or managed proxy product.
//! Empty explicit environments are rejected rather than becoming profile defaults.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExecutionRequest {
    pub argv: Vec<String>,
    pub cwd: String,
    pub environment: Environment,
    pub filesystem: FileSystemPolicy,
    pub network: NetworkMode,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "mode", content = "entries", deny_unknown_fields)]
pub enum Environment {
    /// MXC constructs the Windows user-profile environment, not an empty one.
    ProfileDefault,
    /// ASCII KEY=Unicode VALUE entries. SystemDrive and LOCALAPPDATA remain host-owned.
    Explicit(Vec<String>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileSystemPolicy {
    /// Opt in to a launch-time snapshot of readable Windows volumes. No write grant.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub readonly_volume_snapshot: Option<ReadOnlyVolumeSnapshot>,
    pub readwrite: Vec<String>,
    pub readonly: Vec<String>,
    pub denied: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReadOnlyVolumeSnapshot {
    /// Used only to discover the policy's volume (including an explicit UNC cwd).
    pub policy_cwd: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NetworkMode {
    Deny,
    Allow,
    /// MXC host communication capability, including host interface addresses;
    /// not an address-only 127/8 or ::1 rule, and not proxy-port-only access.
    HostLoopback,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestError {
    UnsupportedPlatform,
    EmptyCommand,
    EmbeddedNul,
    InvalidPath,
    UnsupportedPath,
    DuplicatePath,
    EmptyExplicitEnvironment,
    InvalidEnvironment,
    DuplicateEnvironmentKey,
    MissingHostEnvironment,
    CommandLine,
    PolicyNormalization,
    VolumeDiscovery,
    VolumeEnumeration,
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Do not put request contents or environment values into diagnostics.
        f.write_str(match self {
            Self::UnsupportedPlatform => "native MXC requests require Windows",
            Self::EmptyCommand => "program must not be empty",
            Self::EmbeddedNul => "request contains NUL",
            Self::InvalidPath => "path must be absolute without parent traversal",
            Self::UnsupportedPath => {
                "unsupported filesystem path (only read-only volume roots are allowed)"
            }
            Self::DuplicatePath => "duplicate filesystem paths require one explicit access mode",
            Self::EmptyExplicitEnvironment => "explicit environment must not be empty",
            Self::InvalidEnvironment => {
                "environment entry must have a nonempty ASCII key and separator"
            }
            Self::DuplicateEnvironmentKey => "environment keys must be unique ignoring ASCII case",
            Self::MissingHostEnvironment => "required host startup environment is unavailable",
            Self::CommandLine => "command cannot be represented by Windows CreateProcess",
            Self::PolicyNormalization => "filesystem policy normalization failed",
            Self::VolumeDiscovery => "cannot discover Windows volumes",
            Self::VolumeEnumeration => "cannot enumerate a filesystem volume",
        })
    }
}

impl std::error::Error for RequestError {}

impl ExecutionRequest {
    pub fn validate(&self) -> Result<(), RequestError> {
        if self.argv.first().is_none_or(String::is_empty) {
            return Err(RequestError::EmptyCommand);
        }
        if self.argv.iter().any(|arg| arg.contains('\0')) {
            return Err(RequestError::EmbeddedNul);
        }
        validate_environment(&self.environment)?;
        validate_path(&self.cwd, false)?;
        if let Some(snapshot) = &self.filesystem.readonly_volume_snapshot {
            validate_path(&snapshot.policy_cwd, false)?;
        }
        let mut paths = std::collections::HashSet::new();
        for path in self
            .filesystem
            .readwrite
            .iter()
            .chain(&self.filesystem.readonly)
            .chain(&self.filesystem.denied)
        {
            // Only explicit read-only volume roots are supported; root writes/denies
            // have different native semantics and are outside this interface.
            validate_path(path, !self.filesystem.readonly.contains(path))?;
            // Reject ambiguous repeated declarations, including absent paths
            // that the object-identity normalizer cannot group yet. Case-folding
            // may conservatively reject distinct names; it never grants access.
            let spelling = path.replace('/', "\\");
            let spelling = if let Some(unc) = spelling.strip_prefix(r"\\?\UNC\") {
                format!(r"\\{unc}")
            } else {
                spelling
                    .strip_prefix(r"\\?\")
                    .unwrap_or(&spelling)
                    .to_owned()
            };
            let key = spelling.trim_end_matches('\\').to_uppercase();
            if !paths.insert(key) {
                return Err(RequestError::DuplicatePath);
            }
        }
        Ok(())
    }
}

pub(crate) fn validate_environment(environment: &Environment) -> Result<(), RequestError> {
    if let Environment::Explicit(entries) = environment {
        if entries.is_empty() {
            return Err(RequestError::EmptyExplicitEnvironment);
        }
        let mut names = std::collections::HashSet::new();
        for entry in entries {
            if entry.contains('\0') {
                return Err(RequestError::EmbeddedNul);
            }
            let (key, _) = entry
                .split_once('=')
                .ok_or(RequestError::InvalidEnvironment)?;
            if key.is_empty() || !key.is_ascii() {
                return Err(RequestError::InvalidEnvironment);
            }
            if !names.insert(key.to_ascii_uppercase()) {
                return Err(RequestError::DuplicateEnvironmentKey);
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn validate_path(value: &str, grant: bool) -> Result<(), RequestError> {
    use std::path::{Component, Path, Prefix};
    if value.contains('\0') {
        return Err(RequestError::EmbeddedNul);
    }
    let spelling = value.strip_prefix(r"\\?\").unwrap_or(value);
    if spelling.contains(['*', '?'])
        || spelling
            .split(['\\', '/'])
            .any(|part| part == "." || part == "..")
    {
        return Err(RequestError::UnsupportedPath);
    }
    let path = Path::new(value);
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(RequestError::InvalidPath);
    }
    // Support drive/UNC paths and their verbatim forms; reject device namespaces.
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        return Err(RequestError::InvalidPath);
    };
    if !matches!(
        prefix.kind(),
        Prefix::Disk(_) | Prefix::UNC(_, _) | Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_, _)
    ) {
        return Err(RequestError::UnsupportedPath);
    }
    if parts.any(|part| matches!(part, Component::Normal(name) if name.to_string_lossy().contains(['*', '?']))) {
        return Err(RequestError::UnsupportedPath);
    }
    if grant && path.parent().is_none() {
        return Err(RequestError::UnsupportedPath);
    }
    Ok(())
}

#[cfg(not(windows))]
fn validate_path(_value: &str, _grant: bool) -> Result<(), RequestError> {
    Err(RequestError::UnsupportedPlatform)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volume_snapshot_is_explicit_and_old_requests_stay_explicit() {
        let old: FileSystemPolicy =
            serde_json::from_str(r#"{"readwrite":[],"readonly":[],"denied":[]}"#).unwrap();
        assert!(
            !serde_json::to_string(&old)
                .unwrap()
                .contains("readonly_volume_snapshot")
        );
        let new = serde_json::from_str::<FileSystemPolicy>(
            r#"{"readwrite":[],"readonly":[],"denied":[],"readonly_volume_snapshot":{"policy_cwd":"C:\\work"}}"#,
        );
        assert!(new.is_ok(), "explicit volume snapshot must be understood");
    }

    #[cfg(windows)]
    #[test]
    fn only_readonly_volume_roots_are_allowed() {
        for root in [r"C:\", r"\\server\share\"] {
            let mut request = valid_request();
            request.filesystem.readonly.push(root.into());
            assert!(request.validate().is_ok());
            request.filesystem.readonly.clear();
            request.filesystem.readwrite.push(root.into());
            assert_eq!(request.validate(), Err(RequestError::UnsupportedPath));
            request.filesystem.readwrite.clear();
            request.filesystem.denied.push(root.into());
            assert_eq!(request.validate(), Err(RequestError::UnsupportedPath));
        }
    }

    #[test]
    fn explicit_environment_never_silently_becomes_profile_defaults() {
        assert_eq!(
            validate_environment(&Environment::Explicit(vec![])),
            Err(RequestError::EmptyExplicitEnvironment)
        );
        for entry in ["missing-separator", "=empty-key", "KEY=bad\0value"] {
            assert!(validate_environment(&Environment::Explicit(vec![entry.into()])).is_err());
        }
        assert_eq!(
            validate_environment(&Environment::Explicit(vec![
                "Path=a".into(),
                "PATH=b".into()
            ])),
            Err(RequestError::DuplicateEnvironmentKey)
        );
        assert!(
            validate_environment(&Environment::Explicit(vec![
                "EMPTY=".into(),
                "EQUAL=a=b".into()
            ]))
            .is_ok()
        );
    }

    #[cfg(windows)]
    fn valid_request() -> ExecutionRequest {
        ExecutionRequest {
            argv: vec![
                "program.exe".into(),
                "".into(),
                "a b".into(),
                "中文".into(),
                "quote\"slash\\".into(),
            ],
            cwd: std::env::current_dir().unwrap().to_str().unwrap().into(),
            environment: Environment::ProfileDefault,
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Deny,
        }
    }

    #[cfg(windows)]
    #[test]
    fn unsupported_paths_are_rejected_before_native_policy() {
        for path in [
            r"relative",
            r"C:relative",
            r"\root-relative",
            r"C:\path\..\other",
            r"C:\path\*.txt",
            r"\\.\pipe\name",
        ] {
            let mut request = valid_request();
            request.filesystem.readonly.push(path.into());
            assert!(request.validate().is_err(), "accepted {path}");
        }
        let mut request = valid_request();
        request.argv.clear();
        assert_eq!(request.validate(), Err(RequestError::EmptyCommand));
        request.argv = vec!["bad\0program".into()];
        assert_eq!(request.validate(), Err(RequestError::EmbeddedNul));
        assert!(valid_request().validate().is_ok());
    }

    #[cfg(windows)]
    #[test]
    fn conflicting_missing_path_declarations_are_rejected() {
        let mut request = valid_request();
        request
            .filesystem
            .readwrite
            .push(r"C:\mxc-fixture-not-created\child".into());
        request
            .filesystem
            .denied
            .push(r"\\?\C:\MXC-FIXTURE-NOT-CREATED\child".into());
        assert_eq!(request.validate(), Err(RequestError::DuplicatePath));
    }
}
