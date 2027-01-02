//! Explicit local MCP settings and diagnostic commands. No model or turn is opened.

use crate::config_store::ConfigStore;
use crate::mcp_auth::McpAuthVault;
use crate::mcp_management::{self, Destination, Edit, EditError, OAuthDestination};
use clew::i18n::{LocaleSnapshot, messages};
use clew::local_data_root::LocalDataRoot;
use clew::mcp::{McpProbeCleanup, McpProbeStatus, McpResourceCapability};
use clew::{RepositoryBinding, TurnCancellation};
use std::path::PathBuf;

enum Action {
    Help,
    List {
        json: bool,
    },
    Login {
        id: String,
    },
    Logout {
        id: String,
    },
    Add {
        id: String,
        destination: Destination,
    },
    Check {
        id: String,
        json: bool,
    },
    SetTools {
        id: String,
        tools: Vec<String>,
    },
    SetResources {
        id: String,
        allow: bool,
    },
    Enable {
        id: String,
        enabled: bool,
    },
    Remove {
        id: String,
    },
}

struct Arguments {
    action: Action,
    config: Option<PathBuf>,
    repo: Option<PathBuf>,
}

impl Arguments {
    fn parse(arguments: &[String]) -> Result<Self, ()> {
        let (options, launcher) = match arguments.iter().position(|arg| arg == "--") {
            Some(at) => (&arguments[..at], Some(&arguments[at + 1..])),
            None => (arguments, None),
        };
        let mut config = None;
        let mut repo = None;
        let mut url = None;
        let mut issuer = None;
        let mut client_id = None;
        let mut oauth = false;
        let mut cwd = None;
        let mut env_vars = Vec::new();
        let mut json = false;
        let mut clear = false;
        let mut positional = Vec::<&str>::new();
        let mut options = options.iter().map(String::as_str);
        while let Some(token) = options.next() {
            let slot = match token {
                "--config" => &mut config,
                "--repo" => &mut repo,
                "--url" => &mut url,
                "--issuer" => &mut issuer,
                "--client-id" => &mut client_id,
                "--oauth" if !oauth => {
                    oauth = true;
                    continue;
                }
                "--cwd" => &mut cwd,
                "--env-var" => {
                    env_vars.push(option_value(&mut options)?.to_owned());
                    continue;
                }
                "--json" if !json => {
                    json = true;
                    continue;
                }
                "--clear" if !clear => {
                    clear = true;
                    continue;
                }
                "--help" if arguments.len() == 1 => {
                    positional.push("help");
                    continue;
                }
                flag if flag.starts_with('-') => return Err(()),
                arg => {
                    positional.push(arg);
                    continue;
                }
            };
            if slot.replace(option_value(&mut options)?).is_some() {
                return Err(());
            }
        }
        if (issuer.is_some() || client_id.is_some()) && !oauth {
            return Err(());
        }
        let no_transport =
            launcher.is_none() && url.is_none() && cwd.is_none() && env_vars.is_empty() && !oauth;
        let action = match positional.as_slice() {
            ["help"] if no_transport && !json && !clear => Action::Help,
            ["list"] if no_transport && !clear => Action::List { json },
            ["login", id] if no_transport && !json && !clear => Action::Login { id: (*id).into() },
            ["logout", id] if no_transport && !json && !clear => {
                Action::Logout { id: (*id).into() }
            }
            ["check", id] if no_transport && !clear => Action::Check {
                id: (*id).into(),
                json,
            },
            ["add", id] if !json && !clear => {
                let destination = match (url, launcher) {
                    (Some(url), None) if cwd.is_none() && env_vars.is_empty() => {
                        Destination::StreamableHttp {
                            url: url.to_owned(),
                            oauth: oauth.then(|| OAuthDestination {
                                issuer: issuer.map(str::to_owned),
                                client_id: client_id.map(str::to_owned),
                            }),
                        }
                    }
                    (None, Some([command, args @ ..])) if !command.is_empty() && !oauth => {
                        Destination::Stdio {
                            command: command.clone(),
                            args: args.to_vec(),
                            cwd: cwd.map(str::to_owned),
                            env_vars,
                        }
                    }
                    _ => return Err(()),
                };
                Action::Add {
                    id: (*id).into(),
                    destination,
                }
            }
            ["set-tools", id, tools @ ..]
                if no_transport && !json && (clear == tools.is_empty()) =>
            {
                Action::SetTools {
                    id: (*id).into(),
                    tools: tools.iter().map(|tool| (*tool).to_owned()).collect(),
                }
            }
            ["set-resources", id, choice @ ("allow" | "deny")]
                if no_transport && !json && !clear =>
            {
                Action::SetResources {
                    id: (*id).into(),
                    allow: *choice == "allow",
                }
            }
            [choice @ ("enable" | "disable"), id] if no_transport && !json && !clear => {
                Action::Enable {
                    id: (*id).into(),
                    enabled: *choice == "enable",
                }
            }
            ["remove", id] if no_transport && !json && !clear => {
                Action::Remove { id: (*id).into() }
            }
            _ => return Err(()),
        };
        Ok(Self {
            action,
            config: config.map(PathBuf::from),
            repo: repo.map(PathBuf::from),
        })
    }

    fn repository(&self) -> Result<Option<RepositoryBinding>, ()> {
        let path = self.repo.as_deref().or_else(|| match &self.action {
            Action::Help | Action::List { .. } => None,
            _ => Some(std::path::Path::new(".")),
        });
        path.map(|path| RepositoryBinding::new(path).map_err(|_| ()))
            .transpose()
    }
}

fn option_value<'a>(tokens: &mut impl Iterator<Item = &'a str>) -> Result<&'a str, ()> {
    tokens
        .next()
        .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
        .ok_or(())
}

/// The separator belongs to a server's argv; never inspect those arguments as
/// host logging scope flags or print them into a diagnostic.
pub(crate) fn logging_repositories(arguments: &[String]) -> Result<Vec<PathBuf>, &'static str> {
    let parsed = Arguments::parse(arguments).map_err(|_| "repository_unavailable")?;
    Ok(parsed
        .repository()
        .map_err(|_| "repository_unavailable")?
        .into_iter()
        .map(|repo| repo.root().to_path_buf())
        .collect())
}

fn settings_error(locale: &LocaleSnapshot, error: EditError) -> String {
    locale.format(&messages::cli_mcp_settings_error(error.code()))
}

fn output_json<T: serde::Serialize>(locale: &LocaleSnapshot, value: &T) -> Result<(), String> {
    let text = serde_json::to_string(value)
        .map_err(|_| locale.format(&messages::cli_mcp_format_error()))?;
    println!("{text}");
    Ok(())
}

fn check_summary(
    locale: &LocaleSnapshot,
    status: McpProbeStatus,
    cleanup: McpProbeCleanup,
) -> String {
    let status = match status {
        McpProbeStatus::Available => "available",
        McpProbeStatus::Unavailable => "unavailable",
        McpProbeStatus::UnsupportedPlatform => "unsupported-platform",
        McpProbeStatus::PolicyDenied => "policy-denied",
        McpProbeStatus::Cancelled => "cancelled",
        McpProbeStatus::NeedsAuthorization => "needs-authorization",
        McpProbeStatus::InsufficientScope => "insufficient-scope",
    };
    let cleanup = match cleanup {
        McpProbeCleanup::NotStarted => "not-started",
        McpProbeCleanup::ProcessGroupReclaimed => "reclaimed",
        McpProbeCleanup::TransportClosed => "closed",
        McpProbeCleanup::Unconfirmed => "unconfirmed",
    };
    locale.format(&messages::cli_mcp_check_summary(cleanup, status))
}

async fn stop_signal() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            _ = interrupt.recv() => {},
            _ = terminate.recv() => {},
        }
        Ok(())
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

pub(crate) async fn run(
    arguments: &[String],
    data_root: Option<&LocalDataRoot>,
    locale: &LocaleSnapshot,
) -> Result<(), String> {
    let arguments =
        Arguments::parse(arguments).map_err(|()| locale.format(&messages::cli_mcp_usage()))?;
    if matches!(arguments.action, Action::Help) {
        println!("{}", locale.format(&messages::cli_mcp_usage()));
        return Ok(());
    }
    let workspace_error = || locale.format(&messages::cli_mcp_workspace_unavailable());
    let repository = arguments.repository().map_err(|()| workspace_error())?;
    let config = arguments
        .config
        .or_else(|| data_root.map(LocalDataRoot::config_path))
        .ok_or_else(|| locale.format(&messages::cli_config_required()))?;
    let store = ConfigStore::new(config, repository.as_ref().map(|repo| repo.root()))
        .map_err(|_| locale.format(&messages::cli_mcp_config_path_unavailable()))?;
    let vault = data_root.map(|root| McpAuthVault::system(root, &store));
    let snapshot = mcp_management::read_with_auth(&store, vault.as_ref())
        .map_err(|error| settings_error(locale, error))?;
    let (edit, success) = match arguments.action {
        Action::Help => unreachable!(),
        Action::List { json } => {
            if json {
                return output_json(locale, &snapshot);
            }
            if snapshot.servers.is_empty() {
                println!("{}", locale.format(&messages::cli_mcp_empty()));
            }
            for entry in snapshot.servers {
                let state = if entry.configuration_error.is_some() {
                    "invalid_configuration"
                } else if entry.enabled {
                    "enabled"
                } else {
                    "disabled"
                };
                let destination = entry
                    .http_origin
                    .unwrap_or_else(|| locale.format(&messages::cli_mcp_local_program()));
                let resources = if entry.allow_resources {
                    "allowed"
                } else {
                    "denied"
                };
                let message = match &entry.denied_tools {
                    Some(denied) => messages::cli_mcp_list_discovery(
                        denied.len() as u64,
                        destination,
                        entry.id,
                        resources,
                        state,
                        entry.transport,
                    ),
                    None => messages::cli_mcp_list_entry(
                        entry.enabled_tools.len() as u64,
                        destination,
                        entry.id,
                        resources,
                        state,
                        entry.transport,
                    ),
                };
                println!("{}", locale.format(&message));
            }
            return Ok(());
        }
        Action::Check { id, json } => {
            let cancellation = TurnCancellation::new();
            let check = mcp_management::check(
                &store,
                &snapshot.version,
                &id,
                repository.as_ref(),
                data_root,
                &cancellation,
            );
            tokio::pin!(check);
            let report = tokio::select! {
                // Register the process-local handlers before starting the probe.
                biased;
                signal = stop_signal() => {
                    cancellation.cancel();
                    // Do not drop the operation: its verified bounded cleanup
                    // must settle before this management command can return.
                    let report = check.await;
                    signal.map_err(|_| locale.format(&messages::cli_mcp_cancel_handler_unavailable()))?;
                    report
                }
                report = &mut check => report,
            }
            .map_err(|error| settings_error(locale, error))?;
            if json {
                output_json(locale, &report)?;
            } else {
                println!("{}", check_summary(locale, report.status, report.cleanup));
                if let Some(code) = report.code {
                    println!("{}", locale.format(&messages::cli_mcp_check_reason(code)));
                }
                if let Some(tail) = &report.stderr_tail {
                    eprintln!("{tail}");
                }
                if matches!(report.status, McpProbeStatus::Available) {
                    println!(
                        "{}",
                        locale.format(&messages::cli_mcp_check_tools(report.tools.len() as u64))
                    );
                    if let Some(capability) = report.resources {
                        let declaration = match capability {
                            McpResourceCapability::Advertised => "advertised",
                            McpResourceCapability::NotAdvertised => "not-advertised",
                        };
                        println!(
                            "{}",
                            locale.format(&messages::cli_mcp_check_resources(declaration))
                        );
                    }
                    for tool in &report.tools {
                        if tool.schema_supported {
                            println!("{}", tool.name);
                        } else if tool
                            .schema_diagnostic
                            .as_ref()
                            .is_some_and(|d| d.code == "duplicate_tool_name")
                        {
                            println!(
                                "{}",
                                locale.format(&messages::cli_mcp_check_duplicate_name(
                                    tool.name.clone()
                                ))
                            );
                        } else {
                            println!(
                                "{}",
                                locale.format(&messages::cli_mcp_check_unsupported_schema(
                                    tool.name.clone()
                                ))
                            );
                        }
                    }
                }
            }
            return if matches!(report.status, McpProbeStatus::Available) {
                Ok(())
            } else {
                Err(locale.format(&messages::cli_mcp_check_no_availability()))
            };
        }
        Action::Login { id } => {
            let root = data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
            let cancellation = TurnCancellation::new();
            let auth = mcp_management::login(
                &store,
                &snapshot.version,
                &id,
                root,
                &cancellation,
                |url| async move {
                    let browser_url = url.clone();
                    let opened = tokio::task::spawn_blocking(move || {
                        crate::mcp_auth::open_system_browser(&browser_url)
                    })
                    .await;
                    match opened {
                        Ok(Ok(())) => Ok(()),
                        Ok(Err(clew::mcp::oauth::OAuthError::CallbackUnavailable)) => {
                            // The explicit CLI login owns this URL; never write it to
                            // diagnostics or model context. Headless users can open it themselves.
                            println!("Open this URL to authorize MCP: {url}");
                            Ok(())
                        }
                        Ok(Err(error)) => Err(error),
                        Err(_) => Err(clew::mcp::oauth::OAuthError::CallbackUnavailable),
                    }
                },
            );
            tokio::pin!(auth);
            tokio::select! {
                biased;
                signal = stop_signal() => {
                    cancellation.cancel();
                    let result = auth.await;
                    signal.map_err(|_| locale.format(&messages::cli_mcp_cancel_handler_unavailable()))?;
                    result
                }
                result = &mut auth => result,
            }.map_err(|error| settings_error(locale, error))?;
            println!(
                "{}",
                locale.format(&messages::cli_mcp_settings_saved("login"))
            );
            return Ok(());
        }
        Action::Logout { id } => {
            let root = data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
            mcp_management::logout(&store, &snapshot.version, &id, root)
                .map_err(|error| settings_error(locale, error))?;
            println!(
                "{}",
                locale.format(&messages::cli_mcp_settings_saved("logout"))
            );
            return Ok(());
        }
        Action::Add { id, destination } => (Edit::Add { id, destination }, "add"),
        Action::SetTools { id, tools } => (
            Edit::Update {
                id,
                destination: None,
                enabled_tools: Some(tools),
                denied_tools: None,
                allow_resources: None,
            },
            "set-tools",
        ),
        Action::SetResources { id, allow } => (
            Edit::Update {
                id,
                destination: None,
                enabled_tools: None,
                denied_tools: None,
                allow_resources: Some(allow),
            },
            "set-resources",
        ),
        Action::Enable { id, enabled } => (
            Edit::SetEnabled { id, enabled },
            if enabled { "enable" } else { "disable" },
        ),
        Action::Remove { id } => (Edit::Remove { id }, "remove"),
    };
    mcp_management::apply_with_auth(&store, &snapshot.version, edit, vault.as_ref())
        .map_err(|error| settings_error(locale, error))?;
    println!(
        "{}",
        locale.format(&messages::cli_mcp_settings_saved(success))
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Arguments, ()> {
        Arguments::parse(&args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
    }

    #[test]
    fn mcp_oauth_cli_intents_are_explicit_and_cannot_take_an_authorization_url() {
        assert!(matches!(
            parse(&["login", "fixture"]).unwrap().action,
            Action::Login { .. }
        ));
        assert!(matches!(
            parse(&["logout", "fixture"]).unwrap().action,
            Action::Logout { .. }
        ));
        assert!(
            parse(&[
                "login",
                "fixture",
                "--url",
                "https://synthetic.example.test"
            ])
            .is_err()
        );
        assert!(parse(&["login", "fixture", "--", "https://synthetic.example.test"]).is_err());
        assert!(parse(&["add", "fixture", "--oauth", "--", "/synthetic"]).is_err());
        assert!(
            parse(&[
                "add",
                "fixture",
                "--url",
                "https://synthetic.example.test",
                "--client-id",
                "fixture"
            ])
            .is_err()
        );
        assert!(matches!(
            parse(&[
                "add",
                "fixture",
                "--url",
                "https://synthetic.example.test",
                "--oauth"
            ])
            .unwrap()
            .action,
            Action::Add {
                destination: Destination::StreamableHttp { oauth: Some(_), .. },
                ..
            }
        ));
    }

    #[test]
    fn mcp_resources_cli_controls_explicit_scope_only() {
        for (mode, expected) in [("allow", true), ("deny", false)] {
            assert!(
                matches!(parse(&["set-resources", "fixture", mode]).unwrap().action,
                Action::SetResources { id, allow } if id == "fixture" && allow == expected)
            );
        }
        for args in [
            vec!["set-resources", "fixture"],
            vec!["set-resources", "fixture", "true"],
            vec![
                "set-resources",
                "fixture",
                "allow",
                "--url",
                "https://invalid.test",
            ],
            vec!["set-resources", "fixture", "allow", "--json"],
        ] {
            assert!(parse(&args).is_err());
        }
    }

    #[test]
    fn separator_preserves_exact_launcher_argv_without_interpreting_host_flags() {
        let parsed = parse(&[
            "--config",
            "/fixture/config.json",
            "add",
            "docs",
            "--repo",
            "/fixture/project",
            "--cwd",
            "subfolder",
            "--env-var",
            "SERVICE_KEY",
            "--",
            "/fixture/bin",
            "--repo",
            "argument with spaces",
            "--",
            "",
        ])
        .ok()
        .unwrap();
        assert_eq!(parsed.config, Some(PathBuf::from("/fixture/config.json")));
        assert_eq!(parsed.repo, Some(PathBuf::from("/fixture/project")));
        let Action::Add {
            id,
            destination:
                Destination::Stdio {
                    command,
                    args,
                    cwd,
                    env_vars,
                },
        } = parsed.action
        else {
            panic!("expected STDIO add");
        };
        assert_eq!(id, "docs");
        assert_eq!(command, "/fixture/bin");
        assert_eq!(args, ["--repo", "argument with spaces", "--", ""]);
        assert_eq!(cwd.as_deref(), Some("subfolder"));
        assert_eq!(env_vars, ["SERVICE_KEY"]);
    }

    #[test]
    fn invalid_mix_and_ambiguous_empty_selection_are_rejected_without_echoing_values() {
        for args in [
            &[
                "add",
                "docs",
                "--url",
                "https://example.test",
                "--",
                "launcher",
            ][..],
            &["add", "docs", "--"],
            &[
                "add",
                "docs",
                "--url",
                "https://example.test",
                "--cwd",
                "sub",
            ],
            &["set-tools", "docs"],
            &["set-tools", "docs", "read", "--clear"],
            &["check", "docs", "--", "launcher"],
            &["list", "--config", "first", "--config", "second"],
        ] {
            assert!(parse(args).is_err());
        }
        assert!(parse(&["set-tools", "docs", "--clear"]).is_ok());
        assert!(parse(&["check", "docs", "--json", "--repo", "dir"]).is_ok());
    }
}
