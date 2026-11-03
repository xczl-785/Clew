//! Non-interactive command requests use the existing supervised platform owner.

use super::{
    ManagedToolJob, ToolCallContext, ToolConcurrency, ToolExecutionKind, ToolFuture, ToolSpec,
    failure,
};
#[cfg(target_os = "macos")]
use crate::macos_shell::MacShell as HostShell;
use crate::permissions::{EffectivePermissions, NetworkPermission};
use crate::restricted_execution::{
    CommandSessions, Environment, ExecutionAdapter, ExecutionOptions, ExecutionRequest,
    FileSystemPolicy, NetworkMode,
};
#[cfg(windows)]
use crate::windows_powershell::WindowsPowerShell as HostShell;
#[cfg(windows)]
use restricted_execution_mxc::request::ReadOnlyVolumeSnapshot;
use serde::Deserialize;
use serde_json::json;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone)]
pub(super) struct CommandExecution {
    permissions: EffectivePermissions,
    adapter: ExecutionAdapter,
    shell: HostShell,
    sessions: CommandSessions,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    command: String,
    cwd: Option<PathBuf>,
    timeout: Option<u64>,
    yield_time_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlArguments {
    process_id: String,
    yield_time_ms: Option<u64>,
}

fn owner(context: Option<&ToolCallContext<'_>>) -> String {
    context.map_or_else(
        || "direct-library-command".to_owned(),
        |context| {
            format!(
                "{}/{}",
                context.identity.thread_id().as_str(),
                context.identity.session_id().as_str()
            )
        },
    )
}

impl CommandExecution {
    pub(super) fn permissions(&self) -> &EffectivePermissions {
        &self.permissions
    }
    pub(super) fn new(
        permissions: EffectivePermissions,
        adapter: ExecutionAdapter,
    ) -> io::Result<Self> {
        Ok(Self {
            permissions,
            adapter,
            shell: HostShell::new()?,
            sessions: CommandSessions::default(),
        })
    }

    pub(super) fn instructions(&self) -> &'static str {
        #[cfg(windows)]
        return "run_command uses this host-owned permission snapshot in Windows MXC. Changing cwd does not grant access. Supply yield_time_ms for a short observation and process_id continuation with poll_command/stop_command; timeout remains the total execution limit. While a process is active, repository workers remain exclusive. Commands may remain active across Turns in the same Session; stop them when no longer needed. Session replacement and application shutdown request cleanup. No approval, escalation, unsandboxed fallback, automatic retry, rollback or PTY is available. Completed writes may remain after a later failure. Repository tools use the same effective read/deny rules while remaining read-only and limited to repository-relative paths.";
        #[cfg(target_os = "macos")]
        "run_command uses this host-owned permission snapshot in macOS Seatbelt through /bin/sh -c. Changing cwd does not grant access. Supply yield_time_ms for short observations and poll_command/stop_command for continuation; timeout is the total execution limit. Active commands retain repository exclusivity. Commands may span Turns in the same Session. Stop them when no longer needed. No approval, escalation, unsandboxed fallback, automatic retry, rollback, stdin or PTY is available. Reclamation covers the original process group and captured streams; descendants that deliberately detach and host hard-exit cleanup are not guaranteed. Inspect reclamation_scope. Completed writes remain after failure. Repository tools keep their repository scope and effective read/deny rules."
    }

    pub(super) fn prepare(
        &self,
        arguments: &str,
        context: Option<&ToolCallContext<'_>>,
    ) -> ManagedToolJob {
        match self.request(arguments) {
            Ok((request, options)) => {
                let args: Arguments = serde_json::from_str(arguments).expect("request validated");
                match args.yield_time_ms {
                    Some(ms) => self.sessions.start_job(
                        &self.adapter,
                        request,
                        options,
                        Duration::from_millis(ms),
                        owner(context),
                    ),
                    None => self.adapter.job(request, options),
                }
            }
            Err(code) => Box::new(move |_, mut publisher| {
                let message = match code {
                    "InvalidArguments" => {
                        "Command was not started: supply a nonempty command, optional cwd, timeout from 1 to 86400 seconds and optional yield_time_ms from 1 to 30000; other fields are not supported."
                    }
                    "InvalidCommandCwd" => {
                        "Command was not started: cwd must resolve to an existing directory outside denied paths. Changing cwd does not grant access."
                    }
                    "UnsupportedPathEncoding" => {
                        "Command was not started: a required path cannot be represented as Unicode."
                    }
                    _ => {
                        "Command was not started: the execution request cannot be represented by the backend."
                    }
                };
                publisher.complete(failure(code, message));
            }),
        }
    }

    pub(super) fn control(
        &self,
        name: &str,
        arguments: &str,
        context: &ToolCallContext<'_>,
        cancellation: crate::TurnCancellation,
    ) -> ToolFuture {
        let args = serde_json::from_str::<ControlArguments>(arguments);
        match args {
            Ok(args)
                if !args.process_id.is_empty()
                    && args.process_id.len() <= 128
                    && (1..=30_000).contains(&args.yield_time_ms.unwrap_or(1000)) =>
            {
                Box::pin(self.sessions.control(
                    &args.process_id,
                    &owner(Some(context)),
                    name == "stop_command",
                    Duration::from_millis(args.yield_time_ms.unwrap_or(1000)),
                    cancellation,
                ))
            }
            _ => Box::pin(async {
                failure(
                    "InvalidArguments",
                    "Supply process_id and optional yield_time_ms from 1 to 30000",
                )
            }),
        }
    }

    fn request(
        &self,
        arguments: &str,
    ) -> Result<(ExecutionRequest, ExecutionOptions), &'static str> {
        let args: Arguments = serde_json::from_str(arguments).map_err(|_| "InvalidArguments")?;
        let seconds = args.timeout.unwrap_or(30);
        if args.command.trim().is_empty()
            || args.command.len() > 32_768
            || args.command.contains('\0')
            || !(1..=86_400).contains(&seconds)
            || args
                .yield_time_ms
                .is_some_and(|ms| !(1..=30_000).contains(&ms))
        {
            return Err("InvalidArguments");
        }
        let cwd = self
            .permissions
            .resolve_cwd(args.cwd.as_deref())
            .map_err(|_| "InvalidCommandCwd")?;
        #[cfg(windows)]
        let filesystem = FileSystemPolicy {
            readwrite: paths(self.permissions.readwrite())?,
            readonly: paths(self.permissions.readonly())?,
            denied: paths(self.permissions.denied())?,
            readonly_volume_snapshot: if self.permissions.broad_read() {
                Some(ReadOnlyVolumeSnapshot {
                    policy_cwd: path_text(self.permissions.workspace())?,
                })
            } else {
                None
            },
        };
        #[cfg(target_os = "macos")]
        let filesystem = FileSystemPolicy {
            readwrite: paths(self.permissions.readwrite())?,
            readonly: paths(self.permissions.readonly())?,
            denied: paths(self.permissions.denied())?,
            broad_read: self.permissions.broad_read(),
            include_platform_defaults: true,
            include_temp: self.permissions.include_temp(),
        };
        let command = self.shell.prepare(&args.command, &cwd)?;
        let request = ExecutionRequest {
            argv: command.argv,
            cwd: command.cwd,
            environment: Environment::Explicit(command.environment),
            filesystem,
            network: match self.permissions.network() {
                NetworkPermission::Deny => NetworkMode::Deny,
                NetworkPermission::Allow => NetworkMode::Allow,
            },
        };
        request
            .validate()
            .map_err(|_| "UnsupportedExecutionRequest")?;
        Ok((
            request,
            ExecutionOptions {
                execution_timeout: Duration::from_secs(seconds),
                ..ExecutionOptions::default()
            },
        ))
    }
}

fn path_text(path: &Path) -> Result<String, &'static str> {
    path.to_str()
        .map(str::to_owned)
        .ok_or("UnsupportedPathEncoding")
}

fn paths(paths: &[PathBuf]) -> Result<Vec<String>, &'static str> {
    paths.iter().map(|path| path_text(path)).collect()
}

pub(super) fn specification() -> ToolSpec {
    #[cfg(windows)]
    let platform = "Windows PowerShell command in MXC";
    #[cfg(target_os = "macos")]
    let platform = "/bin/sh command in macOS Seatbelt";
    let description = format!(
        "Run a non-interactive {platform} with host-configured permissions. Optional yield_time_ms returns after a short observation, with a process_id if ongoing; continue with poll_command or stop_command. Without yield_time_ms, wait for completion. timeout is the total execution limit, not the observation budget. Active commands retain exclusive repository execution until cleanup. Same-Session continuation survives Turn completion; replacing the Session requests cleanup. The host prepares cwd and a filtered environment; cwd never grants access. No escalation or automatic retry. Output is bounded; inspect byte offsets, gaps, diagnostic, reclamation_scope and resource facts. A nonzero exit is not proof of sandbox denial. A failure does not undo completed writes."
    );
    ToolSpec::new(
        "run_command",
        description,
        json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "minLength": 1},
                "cwd": {"type": "string"},
                "timeout": {"type": "integer", "minimum": 1, "maximum": 86400, "default": 30},
                "yield_time_ms": {"type": "integer", "minimum": 1, "maximum": 30000}
            },
            "required": ["command"],
            "additionalProperties": false
        }),
    )
}

pub(super) fn control_specifications() -> Vec<ToolSpec> {
    [("poll_command", "Wait briefly for new output or final state from this Session's existing command. Does not restart it. Output is incremental with byte offsets and explicit gaps; retained output may remain after exit. Cancelling this observation does not stop the process."),
     ("stop_command", "Request termination of this Session's existing command and briefly observe its output and cleanup. A stop request is not proof of exit or resource reclamation. Completed filesystem effects remain.")]
    .into_iter().map(|(name, description)| ToolSpec::new(name, description,
        json!({"type":"object","properties":{"process_id":{"type":"string","minLength":1,"maxLength":128},"yield_time_ms":{"type":"integer","minimum":1,"maximum":30000,"default":1000}},"required":["process_id"],"additionalProperties":false}))
        .with_concurrency(ToolConcurrency::Shared).with_execution_kind(ToolExecutionKind::Coordination)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_execution_budget_and_short_observation_are_independent() {
        let workspace = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let permissions = crate::permissions::PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&workspace, &[])
        .unwrap();
        let command = CommandExecution::new(
            permissions,
            ExecutionAdapter::from_helper(workspace.join("absent-command-helper.exe")).unwrap(),
        )
        .unwrap();
        let (_, options) = command
            .request(&json!({"command":"exit 0", "timeout":3600, "yield_time_ms":100}).to_string())
            .unwrap();
        assert_eq!(options.execution_timeout, Duration::from_secs(3600));
        for yield_time in [0, 30_001] {
            assert!(
                command
                    .request(&json!({"command":"exit 0", "yield_time_ms":yield_time}).to_string())
                    .is_err()
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn request_preserves_shell_text_as_one_argument_and_explicit_environment() {
        let workspace = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let permissions = crate::permissions::PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&workspace, &[])
        .unwrap();
        let command = CommandExecution::new(
            permissions,
            ExecutionAdapter::from_helper(workspace.join("absent-command-helper.exe")).unwrap(),
        )
        .unwrap();
        let script = "Write-Output 'with spaces and \"quotes\" 中文'\nWrite-Output 'line2'";
        let (request, options) = command
            .request(&json!({"command":script}).to_string())
            .unwrap();
        assert_eq!(request.argv.len(), 6);
        assert!(request.argv[5].contains("Invoke-Expression"));
        assert!(request.argv[5].contains("[Console]::OutputEncoding="));
        assert_eq!(std::fs::canonicalize(&request.cwd).unwrap(), workspace);
        assert!(!request.cwd.starts_with(r"\\?\"));
        assert_eq!(
            request.filesystem.readwrite,
            paths(command.permissions.readwrite()).unwrap()
        );
        assert_eq!(
            request
                .filesystem
                .readonly_volume_snapshot
                .as_ref()
                .unwrap()
                .policy_cwd,
            path_text(&workspace).unwrap()
        );
        assert_eq!(
            &request.argv[1..5],
            ["-NoLogo", "-NoProfile", "-NonInteractive", "-Command"]
        );
        assert!(Path::new(&request.argv[0]).is_absolute());
        assert_eq!(options.execution_timeout, Duration::from_secs(30));
        assert_eq!(request.network, NetworkMode::Deny);
        assert!(request.filesystem.readonly_volume_snapshot.is_some());
        let Environment::Explicit(entries) = request.environment else {
            panic!("explicit environment required")
        };
        assert!(!entries.iter().any(
            |entry| entry.starts_with("OPENAI_API_KEY=") || entry.starts_with("CODEX_API_KEY=")
        ));
    }

    #[test]
    fn invalid_commands_and_model_control_fields_are_rejected_before_launch() {
        let workspace = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let permissions = crate::permissions::PermissionSettings {
            include_temp: false,
            ..Default::default()
        }
        .resolve(&workspace, &[])
        .unwrap();
        let command = CommandExecution::new(
            permissions,
            ExecutionAdapter::from_helper(workspace.join("absent-command-helper.exe")).unwrap(),
        )
        .unwrap();
        for value in [
            json!({"command":" "}),
            json!({"command":"x\u{0}"}),
            json!({"command":"exit 0", "timeout":0}),
            json!({"command":"exit 0", "timeout":86401}),
            json!({"command":"exit 0", "timeout":1.5}),
            json!({"command":"exit 0", "environment":{"PATH":"."}}),
            json!({"command":"exit 0", "helper":"evil.exe"}),
        ] {
            assert!(
                matches!(command.request(&value.to_string()), Err("InvalidArguments")),
                "{value}"
            );
        }
    }
}
