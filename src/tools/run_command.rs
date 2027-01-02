//! Non-interactive command requests use the existing supervised platform owner.

use super::{
    ManagedToolJob, READ_COMMAND_OUTPUT, ToolCallContext, ToolConcurrency, ToolExecutionKind,
    ToolFuture, ToolResult, ToolSpec, failure, parse_arguments,
};
#[cfg(target_os = "macos")]
use crate::macos_shell::MacShell as HostShell;
use crate::permissions::{EffectivePermissions, NetworkPermission};
use crate::restricted_execution::{
    CommandOutputStream, CommandSessions, Environment, ExecutionAdapter, ExecutionOptions,
    ExecutionRequest, FileSystemPolicy, NetworkMode, STREAM_BYTES,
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
    #[serde(default, deserialize_with = "super::deserialize_tool_cwd")]
    cwd: Option<PathBuf>,
    timeout: Option<u64>,
    yield_time_ms: Option<u64>,
    completion: Option<crate::command_activity::CommandContinuation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlArguments {
    process_id: String,
    yield_time_ms: Option<u64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WaitArguments {
    process_id: String,
    timeout_ms: Option<u64>,
}

const MINIMUM_INSPECTION_BYTES: usize = 4;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OutputArguments {
    process_id: String,
    #[serde(default)]
    stream: CommandOutputStream,
    #[serde(default, deserialize_with = "parse_offset")]
    start_offset: Option<u64>,
    #[serde(default = "output_limit")]
    limit_bytes: usize,
}

fn parse_offset<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Option<u64>, D::Error> {
    u64::deserialize(input).map(Some)
}

const fn output_limit() -> usize {
    STREAM_BYTES
}

fn valid_process_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 128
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
    pub(super) fn set_output_files(&mut self, files: Option<(PathBuf, PathBuf)>) {
        self.adapter = self.adapter.clone().with_output_files(files);
    }

    pub(super) fn with_permissions(&self, permissions: EffectivePermissions) -> Self {
        let adapter = if permissions.is_unrestricted() {
            self.adapter.clone().with_unrestricted()
        } else {
            self.adapter.clone()
        };
        Self {
            permissions,
            adapter,
            shell: self.shell.clone(),
            sessions: self.sessions.clone(),
        }
    }

    pub(super) fn retained_command_sessions(&self) -> CommandSessions {
        self.sessions.clone()
    }

    pub(super) fn activity_handle(&self) -> crate::command_activity::CommandActivityHandle {
        self.sessions.activity_handle()
    }

    pub(super) fn permissions(&self) -> &EffectivePermissions {
        &self.permissions
    }
    pub(super) fn new(
        permissions: EffectivePermissions,
        adapter: ExecutionAdapter,
    ) -> io::Result<Self> {
        let adapter = if permissions.is_unrestricted() {
            adapter.with_unrestricted()
        } else {
            adapter
        };
        Ok(Self {
            permissions,
            adapter,
            shell: HostShell::new()?,
            sessions: CommandSessions::default(),
        })
    }

    pub(super) fn instructions(&self) -> &'static str {
        #[cfg(windows)]
        return "run_command executes host-authorized Windows PowerShell. The current host mode determines sandbox and approval behavior; permission metadata requests a decision, never grants access itself. Full Access is explicitly unsandboxed, not a fallback after sandbox failure. Changing cwd alone does not grant access. Supply yield_time_ms for a short observation and process_id continuation with poll_command/stop_command; timeout remains the total execution limit. Once an ongoing command has been confirmed and yielded, other tools may run while the session still owns the command. Commands may remain active across Turns in the same Session; stop them when no longer needed. Session replacement and application shutdown request cleanup. No automatic retry, rollback or PTY is available. Completed writes may remain after a later failure. Repository tools remain limited to their bound repository.";
        #[cfg(target_os = "macos")]
        "run_command executes host-authorized /bin/sh -c on macOS. The current host mode determines Seatbelt and approval behavior; permission metadata only requests authorization. Full Access explicitly omits Seatbelt and is not a sandbox-error fallback. Changing cwd alone does not grant access. Supply yield_time_ms for short observations and wait_command for completion or poll_command/stop_command for continuation; timeout is the total execution limit. Once an ongoing command has been confirmed and yielded, other tools may run while the session still owns the command. Commands may span Turns in the same Session. Stop them when no longer needed. No automatic retry, rollback, stdin or PTY is available. Reclamation covers the original process group and captured streams; detached descendants and host hard-exit cleanup are not guaranteed. Inspect reclamation_scope. Completed writes remain after failure. Repository tools retain their repository scope."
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
                    Some(ms) => self.sessions.start_job_with_activity(
                        &self.adapter,
                        request,
                        options,
                        Duration::from_millis(ms),
                        owner(context),
                        context.map(|context| crate::command_activity::CommandActivity {
                            thread_id: context.identity.thread_id().as_str().to_owned(),
                            session_id: context.identity.session_id().as_str().to_owned(),
                            origin_turn: context.turn_id.value(),
                            origin_step: context.step_id.value(),
                            origin_call: context.call_id.value(),
                            process_id: String::new(),
                            state: crate::command_activity::CommandActivityState::Running,
                            exit_code: None,
                            stop_reason: None,
                            resources_reclaimed: false,
                            continuation: args
                                .completion
                                .unwrap_or(crate::command_activity::CommandContinuation::Resume),
                        }),
                    ),
                    None => self.adapter.job(request, options),
                }
            }
            Err(result) => Box::new(move |_, mut publisher| {
                publisher.complete(result);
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
        if name == "wait_command" {
            return match serde_json::from_str::<WaitArguments>(arguments) {
                Ok(args)
                    if valid_process_id(&args.process_id)
                        && (1..=3_600_000).contains(&args.timeout_ms.unwrap_or(30_000)) =>
                {
                    Box::pin(self.sessions.wait(
                        &args.process_id,
                        &owner(Some(context)),
                        Duration::from_millis(args.timeout_ms.unwrap_or(30_000)),
                        context.turn_input.clone(),
                        cancellation,
                    ))
                }
                _ => Box::pin(async {
                    failure(
                        "InvalidArguments",
                        "Supply process_id and optional timeout_ms from 1 to 3600000.",
                    )
                }),
            };
        }
        if name == READ_COMMAND_OUTPUT {
            let args = serde_json::from_str::<OutputArguments>(arguments);
            let sessions = self.sessions.clone();
            let owner = owner(Some(context));
            return Box::pin(async move {
                match args {
                    Ok(args)
                        if valid_process_id(&args.process_id)
                            && (MINIMUM_INSPECTION_BYTES..=STREAM_BYTES)
                                .contains(&args.limit_bytes) =>
                    {
                        sessions.read_output(
                            &args.process_id,
                            &owner,
                            args.stream,
                            args.start_offset,
                            args.limit_bytes,
                            &cancellation,
                        )
                    }
                    _ => failure(
                        "InvalidArguments",
                        &format!(
                            "Supply process_id, optional stdout/stderr, absolute nonnegative byte offset, and limit_bytes from 4 to {STREAM_BYTES}."
                        ),
                    ),
                }
            });
        }
        let args = serde_json::from_str::<ControlArguments>(arguments);
        match args {
            Ok(args)
                if valid_process_id(&args.process_id)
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

    fn request(&self, arguments: &str) -> Result<(ExecutionRequest, ExecutionOptions), ToolResult> {
        let args: Arguments = parse_arguments(arguments)?;
        let seconds = args.timeout.unwrap_or(120);
        if args.command.len() > super::MAXIMUM_COMMAND_BYTES {
            return Err(command_failure("CommandInputTooLarge"));
        }
        if args.command.trim().is_empty()
            || args.command.contains('\0')
            || !(1..=86_400).contains(&seconds)
            || args
                .yield_time_ms
                .is_some_and(|ms| !(1..=30_000).contains(&ms))
        {
            return Err(command_failure("InvalidArguments"));
        }
        let cwd = self
            .permissions
            .resolve_cwd(args.cwd.as_deref())
            .map_err(|_| command_failure("InvalidCommandCwd"))?;
        #[cfg(windows)]
        let filesystem = FileSystemPolicy {
            readwrite: paths(self.permissions.readwrite()).map_err(command_failure)?,
            readonly: paths(self.permissions.readonly()).map_err(command_failure)?,
            denied: paths(self.permissions.denied()).map_err(command_failure)?,
            readonly_volume_snapshot: if self.permissions.broad_read()
                && !self.permissions.is_unrestricted()
            {
                Some(ReadOnlyVolumeSnapshot {
                    policy_cwd: path_text(self.permissions.workspace()).map_err(command_failure)?,
                })
            } else {
                None
            },
        };
        #[cfg(target_os = "macos")]
        let filesystem = FileSystemPolicy {
            readwrite: paths(self.permissions.readwrite()).map_err(command_failure)?,
            readonly: paths(self.permissions.readonly()).map_err(command_failure)?,
            denied: paths(self.permissions.denied()).map_err(command_failure)?,
            broad_read: self.permissions.broad_read(),
            include_platform_defaults: true,
            include_temp: self.permissions.include_temp(),
        };
        let command = self
            .shell
            .prepare(&args.command, &cwd)
            .map_err(command_failure)?;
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
            .map_err(|_| command_failure("UnsupportedExecutionRequest"))?;
        Ok((
            request,
            ExecutionOptions {
                execution_timeout: Duration::from_secs(seconds),
                ..ExecutionOptions::default()
            },
        ))
    }
}

fn command_failure(code: &'static str) -> ToolResult {
    let message = match code {
        "InvalidArguments" => {
            "Command was not started: supply a nonempty command, optional cwd, timeout from 1 to 86400 seconds and optional yield_time_ms from 1 to 30000, and completion resume or notify; other fields are not supported."
        }
        "CommandInputTooLarge" => {
            "Command was not started: the script exceeds the 32 KiB input limit."
        }
        "CommandTooLarge" => {
            "Command was not started: the final Windows command line exceeds 32,767 UTF-16 code units. Split the script into smaller commands."
        }
        "InvalidCommandCwd" => {
            "Command was not started: cwd must resolve to an existing directory outside denied paths. Changing cwd does not grant access."
        }
        "UnsupportedPathEncoding" => {
            "Command was not started: a required path cannot be represented as Unicode."
        }
        _ => "Command was not started: the execution request cannot be represented by the backend.",
    };
    failure(code, message)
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
    let windows = true;
    #[cfg(target_os = "macos")]
    let windows = false;
    specification_for(windows)
}

fn specification_for(windows: bool) -> ToolSpec {
    let platform = if windows {
        "Windows PowerShell command"
    } else {
        "/bin/sh command on macOS"
    };
    let mut description = format!(
        "Run a non-interactive {platform} with host-authorized permissions and sandbox mode. Optional yield_time_ms returns after a short observation, with a process_id if ongoing; continue with wait_command for the final result, poll_command for new output, or stop_command. Without yield_time_ms, wait for completion. timeout is the total execution limit, not the observation budget. A confirmed yielded command does not block other tools; the session still owns its process until cleanup. Same-Session continuation survives Turn completion; replacing the Session requests cleanup. The host prepares cwd and a filtered environment; cwd alone never grants access. No automatic retry or implicit unsandboxed fallback. Output is bounded; inspect byte offsets, gaps, diagnostic, reclamation_scope and resource facts. A nonzero exit is not proof of sandbox denial. A failure does not undo completed writes."
    );
    if windows {
        description.push_str(
            "\nWindows PowerShell guidance: Keep destructive file operations in one shell. Use native Remove-Item or Move-Item with -LiteralPath; do not hand paths to cmd /c or construct commands out of strings. Before recursively deleting or moving, resolve the absolute target and verify that it is within the intended workspace or explicitly named directory. When using Start-Process for an authorized background helper or service, pass -WindowStyle Hidden unless the user explicitly asks for a visible interactive window.",
        );
    }
    ToolSpec::new(
        "run_command",
        description,
        json!({
            "type": "object",
            "properties": {
                "command": {"type": "string", "minLength": 1},
                "cwd": super::tool_cwd_schema(),
                "timeout": {"type": "integer", "minimum": 1, "maximum": 86400, "default": 120},
                "yield_time_ms": {"type": "integer", "minimum": 1, "maximum": 30000},
                "completion": {"type":"string","enum":["resume","notify"],"default":"resume","description":"For a yielded command: resume permits its result to continue the original live session; notify only updates its activity without starting a new turn."}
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
        .with_concurrency(ToolConcurrency::Shared).with_execution_kind(ToolExecutionKind::Coordination))
    .chain(std::iter::once(ToolSpec::new("wait_command",
        "Wait for your existing command to finish, or for accepted user input or the wait deadline. Ordinary output does not end this wait. Does not restart or stop the command; timeout_ms is only the wait budget. Returns actual exit/reclamation facts and a bounded non-consuming output tail on completion; use read_command_output for other ranges. An observation error can return before reclamation is confirmed.",
        json!({"type":"object","properties":{
            "process_id":{"type":"string","minLength":1,"maxLength":128},
            "timeout_ms":{"type":"integer","minimum":1,"maximum":3600000,"default":30000}
        },"required":["process_id"],"additionalProperties":false}))
        .with_concurrency(ToolConcurrency::Shared).with_execution_kind(ToolExecutionKind::Coordination)))
    .chain(std::iter::once(ToolSpec::new(READ_COMMAND_OUTPUT,
        "Immediately inspect the retained stdout or stderr of your existing command ID, even after exit. Omit start_offset for the tail, or give an absolute byte offset. This never starts a command, waits for output, or advances poll/stop's cursor. Each response describes its actual byte range and retained bounds; older bytes can be missing. Exit and reclamation are independent of reading success.",
        json!({"type":"object","properties":{
            "process_id":{"type":"string","minLength":1,"maxLength":128},
            "stream":{"type":"string","enum":["stdout","stderr"],"default":"stdout"},
            "start_offset":{"type":"integer","minimum":0,"description":"Absolute byte position. Omit to inspect the tail."},
            "limit_bytes":{"type":"integer","minimum":MINIMUM_INSPECTION_BYTES,"maximum":STREAM_BYTES,"default":STREAM_BYTES}
        },"required":["process_id"],"additionalProperties":false}))
        .with_concurrency(ToolConcurrency::Shared).with_execution_kind(ToolExecutionKind::Coordination)))
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_shell_guidance_is_published_only_for_powershell() {
        let windows = specification_for(true);
        let mac = specification_for(false);
        for hint in [
            "-LiteralPath",
            "one shell",
            "resolve the absolute target",
            "-WindowStyle Hidden",
        ] {
            assert!(windows.description().contains(hint), "{hint}");
            assert!(!mac.description().contains(hint), "{hint}");
        }
        assert_eq!(
            specification().description(),
            specification_for(cfg!(windows)).description()
        );
    }

    #[test]
    fn command_wait_is_shared_coordination_with_distinct_deadline() {
        let spec = control_specifications()
            .into_iter()
            .find(|s| s.name() == "wait_command")
            .expect("terminal-only command waiting is a published capability");
        assert_eq!(spec.concurrency(), ToolConcurrency::Shared);
        assert_eq!(spec.execution_kind(), ToolExecutionKind::Coordination);
        assert_eq!(
            spec.parameters()["properties"]["timeout_ms"]["default"],
            30_000
        );
        assert_eq!(
            spec.parameters()["properties"]["timeout_ms"]["maximum"],
            3_600_000
        );
        assert_eq!(spec.parameters()["properties"]["timeout_ms"]["minimum"], 1);
        assert!(
            spec.parameters()["properties"]
                .get("yield_time_ms")
                .is_none()
        );
    }

    #[test]
    fn full_access_request_has_no_leftover_sandbox_policy_or_inherited_environment() {
        let workspace = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let command = CommandExecution::new(
            EffectivePermissions::unrestricted(workspace),
            ExecutionAdapter::unrestricted(),
        )
        .unwrap();
        let (request, _) = command
            .request(&json!({"command":"exit 0"}).to_string())
            .unwrap();
        let (null_cwd, _) = command
            .request(&json!({"command":"exit 0", "cwd":null}).to_string())
            .unwrap();
        assert_eq!(null_cwd.cwd, request.cwd);
        assert_eq!(
            specification().parameters()["properties"]["cwd"]["type"],
            json!(["string", "null"])
        );
        let result = command
            .request(r#"{"command":"exit 0","cwd":42}"#)
            .err()
            .unwrap();
        let error: serde_json::Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(error["error"]["code"], "InvalidArguments");
        assert!(
            error["error"]["message"]
                .as_str()
                .unwrap()
                .contains("invalid type")
        );
        assert_eq!(
            result.failed_execution,
            Some(crate::history::FailedExecution::NotStarted)
        );
        assert_eq!(request.network, NetworkMode::Allow);
        assert!(request.filesystem.readwrite.is_empty());
        assert!(request.filesystem.readonly.is_empty());
        assert!(request.filesystem.denied.is_empty());
        #[cfg(windows)]
        assert!(request.filesystem.readonly_volume_snapshot.is_none());
        assert!(matches!(request.environment, Environment::Explicit(_)));
    }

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
        assert!(!request.argv[5].contains("Invoke-Expression"));
        assert!(request.argv[5].contains(&script.replace('\'', "''")));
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
        assert_eq!(options.execution_timeout, Duration::from_secs(120));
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
                command.request(&value.to_string()).is_err_and(|result| {
                    serde_json::from_str::<serde_json::Value>(result.content()).unwrap()["error"]["code"] == "InvalidArguments"
                }),
                "{value}"
            );
        }
    }
}
