//! Trusted helper entry; business stdio is never used for control facts.
//! Adapted from Codex (Apache-2.0) mxc-sandbox/src/{native,windows,lib}.rs,
//! revision 59cd242d5ea7464c8450b9f50a802ffdba0a7407. Local changes: bounded
//! startup JSON, private non-inherited control channel, and uncertain launch errors
//! rather than treating every spawn error as proof that nothing executed.

#[cfg(windows)]
fn main() {
    use appcontainer_common::base_container_runner::BaseContainerRunner;
    use learning_mode_windows::SecurityEnvironmentApi;
    use restricted_execution_mxc::{
        execution::MAX_REQUEST_BYTES,
        protocol::{Event, Rejection, write_event},
        request::ExecutionRequest,
    };
    use std::fs::File;
    use std::io::Read;
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    use wxc_common::{
        logger::{Logger, Mode},
        sandbox_process::{SandboxBackend, StdioMode},
    };

    fn pipe_handle(raw: &str) -> usize {
        raw.parse::<usize>()
            .ok()
            .filter(|v| *v != 0 && *v != usize::MAX)
            .unwrap_or_else(|| std::process::exit(2))
    }

    fn private_pipe(raw: usize) -> File {
        let handle = raw as *mut std::ffi::c_void;
        // Do not pass the request or authoritative control channel to the
        // workload through a backend that inherits stdio.
        if unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) } == 0 {
            std::process::exit(2);
        }
        // SAFETY: The launcher transferred ownership of this inherited handle.
        unsafe { File::from_raw_handle(handle) }
    }

    let args: Vec<_> = std::env::args().collect();
    let (control, request) = match args.as_slice() {
        [_, flag, control] if flag == "--control" => (pipe_handle(control), None),
        [_, flag, control, request_flag, request]
            if flag == "--control" && request_flag == "--request" =>
        {
            (pipe_handle(control), Some(pipe_handle(request)))
        }
        _ => std::process::exit(2),
    };
    if request == Some(control) {
        std::process::exit(2);
    }
    let mut control = private_pipe(control);
    let mut request_pipe = request.map(private_pipe);
    let mut reject = |reason| {
        let _ = write_event(&mut control, Event::Rejected(reason));
    };
    let mut bytes = Vec::new();
    let mut stdin = std::io::stdin().lock();
    let source: &mut dyn Read = match request_pipe.as_mut() {
        Some(pipe) => pipe,
        None => &mut stdin,
    };
    if source
        .take(MAX_REQUEST_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() > MAX_REQUEST_BYTES
    {
        reject(Rejection::InvalidRequest);
        return;
    }
    drop(request_pipe);
    drop(stdin);
    let Ok(request) = serde_json::from_slice::<ExecutionRequest>(&bytes) else {
        reject(Rejection::InvalidRequest);
        return;
    };
    let Ok(native) = restricted_execution_mxc::helper_backend::to_native(&request) else {
        reject(Rejection::UnsupportedPolicy);
        return;
    };
    if !BaseContainerRunner::is_process_security_environment_usable() {
        reject(Rejection::BackendUnavailable);
        return;
    }
    if !native.policy.denied_paths.is_empty()
        && !SecurityEnvironmentApi::load()
            .and_then(|api| api.supports_deny_paths())
            .unwrap_or(false)
    {
        reject(Rejection::UnsupportedPolicy);
        return;
    }
    let mut logger = Logger::new(Mode::Buffer);
    let Ok(mut child) = BaseContainerRunner::new().spawn(&native, &mut logger, StdioMode::Inherit)
    else {
        let _ = write_event(&mut control, Event::LaunchFailedUnconfirmed);
        return;
    };
    if write_event(&mut control, Event::Started).is_err() {
        let _ = child.kill();
        return;
    }
    if let Ok(code) = child.wait() {
        let _ = write_event(&mut control, Event::Exited(code));
    }
    // The host independently confirms its outer Job is empty; MXC wait alone
    // may have returned after a best-effort descendant drain.
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows native MXC is unavailable on this platform");
    std::process::exit(2);
}
