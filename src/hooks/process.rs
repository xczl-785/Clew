use super::*;
use std::process::Stdio;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};

// Keep draining after the preview fills, so verbose formatters cannot deadlock.
async fn bounded_read(mut pipe: impl AsyncRead + Unpin) -> Vec<u8> {
    let mut out = Vec::new();
    let mut buf = [0; 8192];
    while let Ok(n) = pipe.read(&mut buf).await {
        if n == 0 {
            break;
        }
        let keep = n.min(OUTPUT_LIMIT.saturating_sub(out.len()));
        out.extend_from_slice(&buf[..keep]);
    }
    out
}
// This is lifecycle ownership, not a sandbox for trusted user scripts.
struct ProcessTree {
    #[cfg(unix)]
    pid: u32,
    #[cfg(windows)]
    _job: std::os::windows::io::OwnedHandle,
}
impl ProcessTree {
    fn attach(child: &tokio::process::Child) -> std::io::Result<Self> {
        #[cfg(unix)]
        {
            Ok(Self {
                pid: child.id().expect("newly spawned child"),
            })
        }
        #[cfg(windows)]
        {
            use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
            use windows_sys::Win32::System::JobObjects::*;
            let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if raw.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY: newly created, non-inheritable owned Win32 handle.
            let job = unsafe { OwnedHandle::from_raw_handle(raw) };
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let process = child
                .raw_handle()
                .ok_or_else(|| std::io::Error::other("Hook process already exited"))?;
            if unsafe {
                SetInformationJobObject(
                    job.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of_val(&limits) as u32,
                )
            } == 0
                || unsafe { AssignProcessToJobObject(job.as_raw_handle(), process) } == 0
            {
                return Err(std::io::Error::last_os_error());
            }
            Ok(Self { _job: job })
        }
    }
}
impl Drop for ProcessTree {
    fn drop(&mut self) {
        #[cfg(unix)]
        unsafe {
            libc::kill(-(self.pid as i32), libc::SIGKILL);
        }
        // Windows OwnedHandle closes KILL_ON_JOB_CLOSE after this method.
    }
}
pub(super) async fn run(
    command: &config::HookCommand,
    workspace: &std::path::Path,
    input: &Value,
    cancellation: &TurnCancellation,
) -> HookOutcome {
    #[cfg(windows)]
    let mut child = {
        let mut c = tokio::process::Command::new("powershell.exe");
        c.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            &command.command,
        ]);
        c
    };
    #[cfg(not(windows))]
    let mut child = {
        let mut c = tokio::process::Command::new("/bin/sh");
        c.args(["-c", &command.command]);
        c
    };
    child
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    // User-owned/trusted scripts retain their ordinary local environment.
    // Credentials are excluded from serialized stdin and model-visible feedback;
    // this process is not a sandbox for a script the user has explicitly trusted.
    #[cfg(unix)]
    child.process_group(0);
    let mut child = match child.spawn() {
        Ok(child) => child,
        Err(e) => return HookOutcome::diagnostic(format!("Hook could not start: {e}")),
    };
    let tree = match ProcessTree::attach(&child) {
        Ok(tree) => tree,
        Err(error) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            return HookOutcome::diagnostic(format!("Hook lifecycle owner unavailable: {error}"));
        }
    };
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let bytes = serde_json::to_vec(input).unwrap_or_default();
    let work = async {
        let write = async {
            let _ = stdin.write_all(&bytes).await;
            drop(stdin);
        };
        let (status, stdout, stderr, _) = tokio::join!(
            child.wait(),
            bounded_read(stdout),
            bounded_read(stderr),
            write
        );
        (status, stdout, stderr)
    };
    let result = tokio::select! {
        _ = cancellation.cancelled() => None,
        result = tokio::time::timeout(std::time::Duration::from_secs(command.timeout.max(1)), work) => result.ok(),
    };
    // A descendant can keep pipes open after its parent exits. Timeout and
    // cancellation reclaim the whole Unix process group, not just the shell.
    drop(tree);
    let Some((status, stdout, stderr)) = result else {
        let _ = child.kill().await;
        let _ = child.wait().await;
        return HookOutcome::diagnostic(
            if cancellation.is_cancelled() {
                "Hook cancelled"
            } else {
                "Hook timed out"
            }
            .into(),
        );
    };
    let stderr = scrub_text(&String::from_utf8_lossy(&stderr));
    let mut outcome = match serde_json::from_slice::<Value>(&stdout) {
        Ok(value) => HookOutcome::from_json(&value),
        Err(_) if stdout.iter().any(|b| !b.is_ascii_whitespace()) => {
            HookOutcome::diagnostic("Hook stdout was not bounded JSON; decision ignored".into())
        }
        Err(_) => HookOutcome::default(),
    };
    match status.ok().and_then(|s| s.code()) {
        Some(2) => {
            outcome.decision = HookDecision::Deny;
            outcome.feedback.push(if stderr.is_empty() {
                "Hook blocked this action (exit 2)".into()
            } else {
                stderr
            });
        }
        Some(0) => {}
        code => outcome
            .diagnostics
            .push(format!("Hook exited {code:?}: {stderr}")),
    }
    outcome
}
