//! Non-interactive command requests use the existing supervised MXC owner.

use super::{ManagedToolJob, ToolSpec, failure};
use crate::permissions::{EffectivePermissions, NetworkPermission};
use crate::restricted_execution::{
    Environment, ExecutionOptions, ExecutionRequest, FileSystemPolicy, MxcExecutionAdapter,
    NetworkMode,
};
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
    shell: PathBuf,
    environment: Environment,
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
        let windows = windows_directory()?;
        let shell = windows.join("System32/WindowsPowerShell/v1.0/powershell.exe");
        if !shell.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Windows PowerShell unavailable",
            ));
        }
        let environment = environment(&windows);
        Ok(Self {
            permissions,
            adapter,
            shell,
            environment,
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
                publisher.complete(failure(code, "command request rejected before execution"));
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
        let request = ExecutionRequest {
            argv: vec![
                path_text(&self.shell)?,
                "-NoLogo".into(),
                "-NoProfile".into(),
                "-NonInteractive".into(),
                "-Command".into(),
                args.command,
            ],
            cwd: path_text(&cwd)?,
            environment: self.environment.clone(),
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

fn windows_directory() -> io::Result<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    let mut buffer = vec![0u16; 32768];
    // The OS supplies the interpreter root; never search repository cwd or PATH.
    let length = unsafe {
        windows_sys::Win32::System::SystemInformation::GetWindowsDirectoryW(
            buffer.as_mut_ptr(),
            buffer.len() as u32,
        )
    };
    if length == 0 || length as usize >= buffer.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(std::ffi::OsString::from_wide(
        &buffer[..length as usize],
    )))
}

fn environment(windows: &Path) -> Environment {
    // Explicit allowlist: never copy the application's full environment or credentials.
    let mut entries = vec![
        format!("SystemRoot={}", windows.display()),
        format!("windir={}", windows.display()),
    ];
    for key in [
        "SystemDrive",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "HOMEDRIVE",
        "HOMEPATH",
        "TEMP",
        "TMP",
        "PATH",
        "PATHEXT",
        "ProgramData",
        "ProgramFiles",
        "ProgramFiles(x86)",
    ] {
        if let Ok(value) = std::env::var(key) {
            entries.push(format!("{key}={value}"));
        }
    }
    Environment::Explicit(entries)
}

pub(super) fn specification() -> ToolSpec {
    ToolSpec::new(
        "run_command",
        "Run a non-interactive Windows PowerShell command in MXC with host-configured permissions. cwd defaults to the workspace and never grants access. No escalation or automatic retry. Output is bounded; inspect truncation and resource facts. A failure does not undo completed writes. Legacy repository-tool file exclusions do not apply to command access.",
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
        assert_eq!(request.argv[5], script);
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
