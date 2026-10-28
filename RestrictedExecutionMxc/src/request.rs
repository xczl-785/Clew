//! Explicit, immutable inputs for the initial Windows execution slice.
//!
//! Policy mapping is derived from OpenAI Codex (Apache-2.0),
//! codex-rs/mxc-sandbox/src/policy.rs and transport.rs at
//! 59cd242d5ea7464c8450b9f50a802ffdba0a7407.
//! Local changes: independent DTOs; explicit path lists only; no symbolic paths,
//! globs, implicit platform grants, volume expansion or managed proxy product.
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
    pub readwrite: Vec<String>,
    pub readonly: Vec<String>,
    pub denied: Vec<String>,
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
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Do not put request contents or environment values into diagnostics.
        f.write_str(match self {
            Self::UnsupportedPlatform => "native MXC requests require Windows",
            Self::EmptyCommand => "program must not be empty",
            Self::EmbeddedNul => "request contains NUL",
            Self::InvalidPath => "path must be absolute without parent traversal",
            Self::UnsupportedPath => "only explicit non-root filesystem paths are supported",
            Self::DuplicatePath => "duplicate filesystem paths require one explicit access mode",
            Self::EmptyExplicitEnvironment => "explicit environment must not be empty",
            Self::InvalidEnvironment => {
                "environment entry must have a nonempty ASCII key and separator"
            }
            Self::DuplicateEnvironmentKey => "environment keys must be unique ignoring ASCII case",
            Self::MissingHostEnvironment => "required host startup environment is unavailable",
            Self::CommandLine => "command cannot be represented by Windows CreateProcess",
            Self::PolicyNormalization => "filesystem policy normalization failed",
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
        let mut paths = std::collections::HashSet::new();
        for path in self
            .filesystem
            .readwrite
            .iter()
            .chain(&self.filesystem.readonly)
            .chain(&self.filesystem.denied)
        {
            validate_path(path, true)?;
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

    /// Validate and normalize immediately before native launch. This performs
    /// filesystem identity reads, but creates no container or business process.
    #[cfg(windows)]
    pub fn to_native(&self) -> Result<wxc_common::models::ExecutionRequest, RequestError> {
        use wxc_common::cmdline::{CommandLineContext, cmdline_from_argv_for_context};
        use wxc_common::filesystem_object::normalize_object_conflicts;
        use wxc_common::logger::{Logger, Mode};
        use wxc_common::models::*;

        self.validate()?;
        let mut egress = NetworkEgressPolicy {
            default: if self.network == NetworkMode::Allow {
                NetworkAction::Allow
            } else {
                NetworkAction::Deny
            },
            ..Default::default()
        };
        if self.network == NetworkMode::HostLoopback {
            egress.allow.push(NetworkRule {
                to: vec![
                    NetworkPeer {
                        cidr: NetworkCidr {
                            address: std::net::Ipv4Addr::new(127, 0, 0, 0).into(),
                            prefix_length: 8,
                        },
                        except: Vec::new(),
                    },
                    NetworkPeer {
                        cidr: NetworkCidr {
                            address: std::net::Ipv6Addr::LOCALHOST.into(),
                            prefix_length: 128,
                        },
                        except: Vec::new(),
                    },
                ],
                ports: Vec::new(),
            });
        }
        let mut policy = ContainerPolicy {
            capabilities: vec!["registryRead".into()],
            readwrite_paths: self.filesystem.readwrite.clone(),
            readonly_paths: self.filesystem.readonly.clone(),
            denied_paths: self.filesystem.denied.clone(),
            fallback: FallbackPolicy {
                allow_dacl_mutation: false,
            },
            default_network_policy: if self.network == NetworkMode::Allow {
                NetworkPolicy::Allow
            } else {
                NetworkPolicy::Block
            },
            allow_local_network: self.network == NetworkMode::Allow,
            network_egress: Some(egress),
            network_ingress: Some(NetworkIngressPolicy {
                default: if self.network == NetworkMode::Allow {
                    NetworkAction::Allow
                } else {
                    NetworkAction::Deny
                },
                host_loopback: if self.network == NetworkMode::Deny {
                    NetworkAction::Deny
                } else {
                    NetworkAction::Allow
                },
            }),
            network_specified: true,
            network_mode_specified: true,
            ui: UiPolicy {
                disable: false,
                ..Default::default()
            },
            base_process_ui: BaseProcessUiConfig {
                isolation: "desktop".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let mut logger = Logger::new(Mode::Buffer);
        if let Some(normalized) = normalize_object_conflicts(&policy, &mut logger)
            .map_err(|_| RequestError::PolicyNormalization)?
        {
            policy = normalized;
        }
        Ok(wxc_common::models::ExecutionRequest {
            script_code: cmdline_from_argv_for_context(
                &self.argv,
                CommandLineContext::WindowsCreateProcess,
            )
            .map_err(|_| RequestError::CommandLine)?,
            working_directory: self.cwd.clone(),
            env: native_environment(&self.environment, |key| std::env::var(key).ok())?,
            policy,
            ..Default::default()
        })
    }
}

fn validate_environment(environment: &Environment) -> Result<(), RequestError> {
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

#[cfg(any(windows, test))]
fn native_environment(
    environment: &Environment,
    mut host: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<String>, RequestError> {
    validate_environment(environment)?;
    let Environment::Explicit(entries) = environment else {
        return Ok(Vec::new());
    };
    let mut entries = entries.clone();
    for reserved in ["SystemDrive", "LOCALAPPDATA"] {
        let value = host(reserved)
            .filter(|value| !value.is_empty() && !value.contains('\0'))
            .ok_or(RequestError::MissingHostEnvironment)?;
        entries.retain(|entry| {
            !entry
                .split_once('=')
                .unwrap()
                .0
                .eq_ignore_ascii_case(reserved)
        });
        entries.push(format!("{reserved}={value}"));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(
            native_environment(&Environment::ProfileDefault, |_| None).unwrap(),
            Vec::<String>::new()
        );
    }

    #[test]
    fn startup_variables_are_host_owned_and_missing_host_is_rejected() {
        let env = Environment::Explicit(vec![
            "systemdrive=X:".into(),
            "LocalAppData=bad".into(),
            "MARKER=ok".into(),
        ]);
        let actual = native_environment(&env, |key| Some(format!("host-{key}"))).unwrap();
        assert_eq!(
            actual,
            vec![
                "MARKER=ok",
                "SystemDrive=host-SystemDrive",
                "LOCALAPPDATA=host-LOCALAPPDATA"
            ]
        );
        assert_eq!(
            native_environment(&env, |_| None),
            Err(RequestError::MissingHostEnvironment)
        );
        assert_eq!(
            native_environment(&env, |_| Some(String::new())),
            Err(RequestError::MissingHostEnvironment)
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
            r"C:\",
            r"C:\path\..\other",
            r"C:\path\*.txt",
            r"\\server\share\",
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

    #[cfg(windows)]
    #[test]
    fn native_mapping_keeps_strict_fallback_and_network_boundaries() {
        use wxc_common::models::NetworkAction;
        for mode in [
            NetworkMode::Deny,
            NetworkMode::Allow,
            NetworkMode::HostLoopback,
        ] {
            let mut request = valid_request();
            request.network = mode;
            let native = request.to_native().unwrap();
            assert!(!native.policy.fallback.allow_dacl_mutation);
            assert_eq!(native.policy.capabilities, vec!["registryRead"]);
            assert_eq!(native.working_directory, request.cwd);
            assert_eq!(
                native.script_code,
                wxc_common::cmdline::cmdline_from_argv_for_context(
                    &request.argv,
                    wxc_common::cmdline::CommandLineContext::WindowsCreateProcess
                )
                .unwrap()
            );
            let ingress = native.policy.network_ingress.unwrap();
            let egress = native.policy.network_egress.unwrap();
            assert_eq!(
                egress.default,
                if mode == NetworkMode::Allow {
                    NetworkAction::Allow
                } else {
                    NetworkAction::Deny
                }
            );
            assert_eq!(ingress.default, egress.default);
            assert_eq!(
                ingress.host_loopback,
                if mode == NetworkMode::Deny {
                    NetworkAction::Deny
                } else {
                    NetworkAction::Allow
                }
            );
            if mode == NetworkMode::HostLoopback {
                assert_eq!(egress.allow.len(), 1);
                assert!(egress.allow[0].ports.is_empty());
                assert_eq!(egress.allow[0].to[0].cidr.prefix_length, 8);
                assert_eq!(egress.allow[0].to[1].cidr.prefix_length, 128);
            } else {
                assert!(egress.allow.is_empty());
            }
        }
    }
}
