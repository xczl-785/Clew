//! Non-interactive command requests use the existing supervised MXC owner.

use super::{ManagedToolJob, ToolSpec, failure};
use crate::permissions::{EffectivePermissions, NetworkPermission};
use crate::restricted_execution::{
    Environment, ExecutionOptions, ExecutionRequest, FileSystemPolicy, MxcExecutionAdapter,
    NetworkMode,
};
use crate::windows_powershell::WindowsPowerShell;
use restricted_execution_mxc::request::ReadOnlyVolumeSnapshot;
use serde::Deserialize;
use serde_json::json;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone)]
pub(super) struct CommandExecution {
    permissions: EffectivePermissions,
    adapter: MxcExecutionAdapter,
    shell: WindowsPowerShell,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Arguments {
    command: String,
    cwd: Option<PathBuf>,
    timeout: Option<u64>,
}

impl CommandExecution {
    pub(super) fn permissions(&self) -> &EffectivePermissions {
        &self.permissions
    }
    pub(super) fn new(
        permissions: EffectivePermissions,
        adapter: MxcExecutionAdapter,
    ) -> io::Result<Self> {
        Ok(Self {
            permissions,
            adapter,
            shell: WindowsPowerShell::new()?,
        })
    }

    pub(super) fn permission_context(&self) -> String {
        format!(
            "{}\nrun_command uses this host-owned permission snapshot in Windows MXC. Changing cwd does not grant access. No approval, escalation, unsandboxed fallback, automatic retry, rollback, PTY or background session is available. Completed writes may remain after a later failure. Legacy repository tools remain read-only with their existing file exclusions; their filtering differs from command access. These command permissions do not claim to govern those legacy tools.",
            self.permissions.summary()
        )
    }

    pub(super) fn prepare(&self, arguments: &str) -> ManagedToolJob {
        match self.request(arguments) {
            Ok((request, options)) => self.adapter.job(request, options),
            Err(code) => Box::new(move |_, mut publisher| {
                let message = match code {
                    "InvalidArguments" => {
                        "Command was not started: supply a nonempty command, optional cwd, and timeout from 1 to 120 seconds; other fields are not supported."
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

    fn request(
        &self,
        arguments: &str,
    ) -> Result<(ExecutionRequest, ExecutionOptions), &'static str> {
        let args: Arguments = serde_json::from_str(arguments).map_err(|_| "InvalidArguments")?;
        let seconds = args.timeout.unwrap_or(30);
        if args.command.trim().is_empty()
            || args.command.len() > 32_768
            || args.command.contains('\0')
            || !(1..=120).contains(&seconds)
        {
            return Err("InvalidArguments");
        }
        let cwd = self
            .permissions
            .resolve_cwd(args.cwd.as_deref())
            .map_err(|_| "InvalidCommandCwd")?;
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
    ToolSpec::new(
        "run_command",
        "Run a non-interactive Windows PowerShell command in MXC with host-configured permissions. The host prepares a compatible cwd and initializes PowerShell UTF-8 output. cwd defaults to the workspace and never grants access. No escalation or automatic retry. Output is bounded; inspect diagnostic, truncation and resource facts. A nonzero exit is not proof of sandbox denial; null rejection is not proof that no operation was blocked. A failure does not undo completed writes. Legacy repository-tool file exclusions do not apply to command access.",
        json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "minLength": 1},
                "cwd": {"type": "string"},
                "timeout": {"type": "integer", "minimum": 1, "maximum": 120, "default": 30}
            },
            "required": ["command"],
            "additionalProperties": false
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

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
            MxcExecutionAdapter::from_helper(workspace.join("absent-command-helper.exe")).unwrap(),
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
            MxcExecutionAdapter::from_helper(workspace.join("absent-command-helper.exe")).unwrap(),
        )
        .unwrap();
        for value in [
            json!({"command":" "}),
            json!({"command":"x\u{0}"}),
            json!({"command":"exit 0", "timeout":0}),
            json!({"command":"exit 0", "timeout":121}),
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
