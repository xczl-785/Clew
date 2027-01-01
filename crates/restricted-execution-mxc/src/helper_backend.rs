//! Helper-only native policy conversion derived from OpenAI Codex (Apache-2.0).
//! codex-rs/mxc-sandbox/src/{policy,transport}.rs at
//! 59cd242d5ea7464c8450b9f50a802ffdba0a7407.
//! Local changes: neutral DTOs; optional read-only volume snapshot; no glob grants.
//! Conversion moved here unchanged when separating host and backend builds.

use crate::request::{
    Environment, ExecutionRequest, NetworkMode, RequestError, validate_environment,
};

/// Validate and normalize immediately before native launch. This performs
/// filesystem identity reads, but creates no container or business process.
pub fn to_native(
    request: &ExecutionRequest,
) -> Result<wxc_common::models::ExecutionRequest, RequestError> {
    use wxc_common::cmdline::{CommandLineContext, cmdline_from_argv_for_context};
    use wxc_common::models::*;

    request.validate()?;
    let mut egress = NetworkEgressPolicy {
        default: if request.network == NetworkMode::Allow {
            NetworkAction::Allow
        } else {
            NetworkAction::Deny
        },
        ..Default::default()
    };
    if request.network == NetworkMode::HostLoopback {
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
        readwrite_paths: request.filesystem.readwrite.clone(),
        readonly_paths: request.filesystem.readonly.clone(),
        denied_paths: request.filesystem.denied.clone(),
        fallback: FallbackPolicy {
            allow_dacl_mutation: false,
        },
        default_network_policy: if request.network == NetworkMode::Allow {
            NetworkPolicy::Allow
        } else {
            NetworkPolicy::Block
        },
        allow_local_network: request.network == NetworkMode::Allow,
        network_egress: Some(egress),
        network_ingress: Some(NetworkIngressPolicy {
            default: if request.network == NetworkMode::Allow {
                NetworkAction::Allow
            } else {
                NetworkAction::Deny
            },
            host_loopback: if request.network == NetworkMode::Deny {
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
    crate::volume_snapshot::prepare(request, &mut policy)?;
    Ok(wxc_common::models::ExecutionRequest {
        script_code: cmdline_from_argv_for_context(
            &request.argv,
            CommandLineContext::WindowsCreateProcess,
        )
        .map_err(|_| RequestError::CommandLine)?,
        working_directory: request.cwd.clone(),
        env: native_environment(&request.environment, |key| std::env::var(key).ok())?,
        policy,
        ..Default::default()
    })
}

fn native_environment(
    environment: &Environment,
    mut host: impl FnMut(&str) -> Option<String>,
) -> Result<Vec<String>, RequestError> {
    validate_environment(environment)?;
    let Environment::Explicit(entries) = environment else {
        return Ok(Vec::new());
    };
    let mut entries: Vec<String> = entries
        .iter()
        .filter(|entry| {
            entry
                .split_once('=')
                .is_some_and(|(key, _)| crate::environment_filter::allowed_environment_key(key))
        })
        .cloned()
        .collect();
    for reserved in ["SystemDrive", "LOCALAPPDATA"] {
        let value = host(reserved)
            .filter(|value| !value.is_empty() && !value.contains('\0'))
            .ok_or(RequestError::MissingHostEnvironment)?;
        entries.retain(|entry| {
            entry
                .split_once('=')
                .is_none_or(|(key, _)| !key.eq_ignore_ascii_case(reserved))
        });
        entries.push(format!("{reserved}={value}"));
    }
    Ok(entries)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request::FileSystemPolicy;

    #[test]
    fn startup_variables_are_host_owned_and_missing_host_is_rejected() {
        assert_eq!(
            native_environment(&Environment::ProfileDefault, |_| None).unwrap(),
            Vec::<String>::new()
        );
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

    #[test]
    fn explicit_environment_filters_credentials_but_retains_development_and_proxy() {
        let environment = Environment::Explicit(vec![
            "JAVA_HOME=C:\\Java".into(),
            "GITHUB_TOKEN=not-real".into(),
            "AWS_SECRET_ACCESS_KEY=not-real".into(),
            "HTTPS_PROXY=http://proxy.test:7890".into(),
        ]);
        let actual = native_environment(&environment, |_| Some("host".into())).unwrap();
        assert!(actual.contains(&"JAVA_HOME=C:\\Java".to_owned()));
        assert!(actual.contains(&"HTTPS_PROXY=http://proxy.test:7890".to_owned()));
        assert!(!actual.iter().any(|entry| entry.contains("not-real")));
    }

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
            let native = to_native(&request).unwrap();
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
