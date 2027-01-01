//! Private helper and explicitly unrestricted launch glue using process attributes.
//! The attribute list binds the Job atomically; no uncontained retry.

use std::ffi::OsStr;
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, IntoRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use tokio::net::windows::named_pipe::NamedPipeServer;
use windows_sys::Win32::Foundation::{
    HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
};
use windows_sys::Win32::Security::Cryptography::{
    BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND,
    SECURITY_IDENTIFICATION,
};
use windows_sys::Win32::System::Pipes::{CreateNamedPipeW, CreatePipe, PIPE_REJECT_REMOTE_CLIENTS};
use windows_sys::Win32::System::Threading::*;

use crate::job::ExecutionJob as Job;
use crate::proc_thread_attr::ProcThreadAttributeList;

pub(crate) struct Helper<Pipe = File> {
    pub job: Job,
    pub process: OwnedHandle,
    pub input: File,
    pub stdout: Pipe,
    pub stderr: Pipe,
    pub control: Pipe,
    pub diagnostics: Pipe,
}

pub(crate) struct Workload {
    pub job: Job,
    pub process: OwnedHandle,
    pub stdout: File,
    pub stderr: File,
}

// Windows CRT argument encoding. The executable is passed separately to
// CreateProcessW; this never introduces a shell or searches PATH.
fn command_line(argv: &[String]) -> io::Result<Vec<u16>> {
    let mut command = String::new();
    for argument in argv {
        if !command.is_empty() {
            command.push(' ');
        }
        command.push('"');
        let mut slashes = 0;
        for character in argument.chars() {
            if character == '\\' {
                slashes += 1;
                continue;
            }
            command.extend(std::iter::repeat_n(
                '\\',
                if character == '"' {
                    slashes * 2 + 1
                } else {
                    slashes
                },
            ));
            slashes = 0;
            command.push(character);
        }
        command.extend(std::iter::repeat_n('\\', slashes * 2));
        command.push('"');
    }
    let encoded = wide(OsStr::new(&command))?;
    if encoded.len() > 32_767 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "command line too long",
        ));
    }
    Ok(encoded)
}

fn environment_key(entry: &str) -> String {
    entry
        .split_once('=')
        .map_or(entry, |(key, _)| key)
        .to_ascii_uppercase()
}

/// Explicit host-authorized unsandboxed launch. The private non-breakaway Job
/// remains atomically assigned before the first child instruction executes.
pub(crate) fn spawn_unrestricted(
    request: &crate::request::ExecutionRequest,
) -> Result<Workload, SpawnError> {
    let create = || -> io::Result<(Workload, OwnedHandle)> {
        let executable = wide(OsStr::new(&request.argv[0]))?;
        let mut command = command_line(&request.argv)?;
        let cwd = wide(OsStr::new(&request.cwd))?;
        let crate::request::Environment::Explicit(entries) = &request.environment else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "explicit environment required",
            ));
        };
        let mut entries = entries.iter().collect::<Vec<_>>();
        entries.sort_by_key(|entry| environment_key(entry));
        let mut environment = Vec::<u16>::new();
        for entry in entries {
            environment.extend(OsStr::new(entry).encode_wide());
            environment.push(0);
        }
        environment.push(0);
        let job = Job::new()?;
        let (input, child_input) = pipe(false)?;
        drop(input); // No interactive input; the workload observes EOF.
        let (stdout, child_stdout) = pipe(true)?;
        let (stderr, child_stderr) = pipe(true)?;
        let mut attributes = ProcThreadAttributeList::new(2)?;
        attributes.set_handle_list(vec![
            child_input.as_raw_handle(),
            child_stdout.as_raw_handle(),
            child_stderr.as_raw_handle(),
        ])?;
        attributes.set_job(job.raw_handle())?;
        let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
        startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.StartupInfo.hStdInput = child_input.as_raw_handle();
        startup.StartupInfo.hStdOutput = child_stdout.as_raw_handle();
        startup.StartupInfo.hStdError = child_stderr.as_raw_handle();
        startup.lpAttributeList = attributes.as_mut_ptr();
        let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
        // SAFETY: Every buffer/attribute/handle remains live through the call;
        // the returned process and thread handles are adopted immediately.
        let created = unsafe {
            CreateProcessW(
                executable.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                environment.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            )
        };
        if created == 0 {
            return Err(io::Error::last_os_error());
        }
        let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
        let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
        Ok((
            Workload {
                job,
                process,
                stdout,
                stderr,
            },
            thread,
        ))
    };
    let (workload, thread) = create().map_err(SpawnError::NotCreated)?;
    if unsafe { ResumeThread(thread.as_raw_handle()) } != 1 {
        let error = io::Error::last_os_error();
        let _ = workload.job.terminate(u32::MAX);
        return Err(SpawnError::Unconfirmed(error));
    }
    Ok(workload)
}

fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut value: Vec<_> = value.encode_wide().collect();
    if value.contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "NUL in helper path",
        ));
    }
    value.push(0);
    Ok(value)
}

fn pipe(parent_reads: bool) -> io::Result<(File, OwnedHandle)> {
    let mut read = null_mut();
    let mut write = null_mut();
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    // SAFETY: valid output pointers and a fully initialized security descriptor.
    if unsafe { CreatePipe(&mut read, &mut write, &security, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful CreatePipe transfers two distinct owned handles.
    let (read, write) = unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    };
    let (parent, child) = if parent_reads {
        (read, write)
    } else {
        (write, read)
    };
    if unsafe { SetHandleInformation(parent.as_raw_handle(), HANDLE_FLAG_INHERIT, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((File::from(parent), child))
}

fn protocol_pipe(parent_reads: bool) -> io::Result<(NamedPipeServer, OwnedHandle)> {
    let mut random = [0u8; 16];
    // SAFETY: The default system RNG requires a null algorithm handle. The
    // supplied buffer is writable for exactly the specified number of bytes.
    let status = unsafe {
        BCryptGenRandom(
            null_mut(),
            random.as_mut_ptr(),
            random.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if status != 0 {
        return Err(io::Error::other("cannot generate an MXC pipe name"));
    }
    let address = format!(r"\\.\pipe\cba-mxc-{:032x}", u128::from_ne_bytes(random));
    let path = wide(OsStr::new(&address))?;
    let access = if parent_reads {
        PIPE_ACCESS_INBOUND
    } else {
        PIPE_ACCESS_OUTBOUND
    };
    // SAFETY: The path is NUL terminated and the null security attributes keep
    // the overlapped parent handle non-inheritable.
    let parent = unsafe {
        CreateNamedPipeW(
            path.as_ptr(),
            access | FILE_FLAG_OVERLAPPED | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            null(),
        )
    };
    if parent == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: Successful creation returns one owned pipe handle.
    let parent = unsafe { OwnedHandle::from_raw_handle(parent) };
    let child = OpenOptions::new()
        .read(!parent_reads)
        .write(parent_reads)
        .security_qos_flags(SECURITY_IDENTIFICATION)
        .open(&address)?;
    if unsafe {
        SetHandleInformation(
            child.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            HANDLE_FLAG_INHERIT,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The host end is an owned overlapped named pipe. Open the child
    // end before registering it so Tokio sees an already-connected byte pipe.
    let parent = unsafe { NamedPipeServer::from_raw_handle(parent.into_raw_handle())? };
    Ok((parent, child.into()))
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum SpawnError {
    #[error("helper was not created")]
    NotCreated(#[source] io::Error),
    #[error("helper creation succeeded but execution and cleanup are unconfirmed")]
    Unconfirmed(#[source] io::Error),
}

pub(crate) fn spawn(helper_path: &Path) -> Result<Helper, SpawnError> {
    let (helper, thread) = create_suspended(helper_path).map_err(SpawnError::NotCreated)?;
    resume(helper, thread)
}

pub(crate) fn spawn_stdio(
    helper_path: &Path,
) -> Result<(Helper<NamedPipeServer>, NamedPipeServer), SpawnError> {
    let create = || {
        let (input, request) = pipe(false)?;
        let (stdin, child_stdin) = protocol_pipe(false)?;
        let (stdout, child_stdout) = protocol_pipe(true)?;
        let (stderr, child_stderr) = protocol_pipe(true)?;
        let (control, child_control) = protocol_pipe(true)?;
        let (diagnostics, child_diagnostics) = protocol_pipe(true)?;
        let (job, process, thread) = create_helper_process(
            helper_path,
            &child_stdin,
            &child_stdout,
            &child_stderr,
            &child_control,
            &child_diagnostics,
            Some(&request),
        )?;
        Ok((
            Helper {
                job,
                process,
                input,
                stdout,
                stderr,
                control,
                diagnostics,
            },
            stdin,
            thread,
        ))
    };
    let (helper, stdin, thread) = create().map_err(SpawnError::NotCreated)?;
    Ok((resume(helper, thread)?, stdin))
}

fn resume<Pipe>(helper: Helper<Pipe>, thread: OwnedHandle) -> Result<Helper<Pipe>, SpawnError> {
    if unsafe { ResumeThread(thread.as_raw_handle()) } != 1 {
        let error = io::Error::last_os_error();
        let _ = helper.job.terminate(u32::MAX);
        // Closing the Job requests cleanup; it is not observed reclamation.
        return Err(SpawnError::Unconfirmed(error));
    }
    Ok(helper)
}

fn create_suspended(helper_path: &Path) -> io::Result<(Helper, OwnedHandle)> {
    let (input, child_input) = pipe(false)?;
    let (stdout, child_stdout) = pipe(true)?;
    let (stderr, child_stderr) = pipe(true)?;
    let (control, child_control) = pipe(true)?;
    let (diagnostics, child_diagnostics) = pipe(true)?;
    let (job, process, thread) = create_helper_process(
        helper_path,
        &child_input,
        &child_stdout,
        &child_stderr,
        &child_control,
        &child_diagnostics,
        None,
    )?;
    Ok((
        Helper {
            job,
            process,
            input,
            stdout,
            stderr,
            control,
            diagnostics,
        },
        thread,
    ))
}

// Every error here precedes successful CreateProcess; no fallible operations
// follow ownership of the returned process/thread handles.
fn create_helper_process(
    helper_path: &Path,
    child_input: &OwnedHandle,
    child_stdout: &OwnedHandle,
    child_stderr: &OwnedHandle,
    child_control: &OwnedHandle,
    child_diagnostics: &OwnedHandle,
    request: Option<&OwnedHandle>,
) -> io::Result<(Job, OwnedHandle, OwnedHandle)> {
    if !helper_path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "helper path must be absolute",
        ));
    }
    let executable = wide(helper_path.as_os_str())?;
    let job = Job::new()?;
    let mut attributes = ProcThreadAttributeList::new(2)?;
    let mut handles = vec![
        child_input.as_raw_handle(),
        child_stdout.as_raw_handle(),
        child_stderr.as_raw_handle(),
        child_control.as_raw_handle(),
        child_diagnostics.as_raw_handle(),
    ];
    let mut command = format!(
        "mxc-helper --control {} --diagnostics {}",
        child_control.as_raw_handle() as usize,
        child_diagnostics.as_raw_handle() as usize
    );
    if let Some(request) = request {
        let handle = request.as_raw_handle();
        handles.push(handle);
        command.push_str(&format!(" --request {}", handle as usize));
    }
    attributes.set_handle_list(handles)?;
    attributes.set_job(job.raw_handle())?;
    let mut command = wide(OsStr::new(&command))?;
    // Only bootstrap variables reach the trusted helper. Workload environment is
    // supplied separately through the validated request, never this environment.
    let mut environment = Vec::new();
    for key in ["LOCALAPPDATA", "SystemDrive", "SystemRoot", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(key) {
            environment.extend(OsStr::new(key).encode_wide());
            environment.push('=' as u16);
            environment.extend(value.encode_wide());
            environment.push(0);
        }
    }
    if environment.is_empty() {
        environment.push(0);
    }
    environment.push(0);
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdInput = child_input.as_raw_handle();
    startup.StartupInfo.hStdOutput = child_stdout.as_raw_handle();
    startup.StartupInfo.hStdError = child_stderr.as_raw_handle();
    startup.lpAttributeList = attributes.as_mut_ptr();
    let mut info: PROCESS_INFORMATION = unsafe { zeroed() };
    let created = unsafe {
        CreateProcessW(
            executable.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            CREATE_SUSPENDED
                | CREATE_NO_WINDOW
                | CREATE_UNICODE_ENVIRONMENT
                | EXTENDED_STARTUPINFO_PRESENT,
            environment.as_ptr().cast(),
            null(),
            &startup.StartupInfo,
            &mut info,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }
    // Both handles are owned immediately; job close covers every subsequent error.
    let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
    let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
    Ok((job, process, thread))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::time::Duration;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[test]
    fn environment_is_sorted_by_key_not_separator_or_value() {
        let mut entries = ["A-=first", "b=second", "A=last"];
        entries.sort_by_key(|entry| environment_key(entry));
        assert_eq!(entries, ["A=last", "A-=first", "b=second"]);
    }

    #[test]
    fn protocol_pipe_supports_asynchronous_host_and_blocking_child() {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_io()
            .enable_time()
            .build()
            .unwrap();
        runtime.block_on(async {
            let timeout = Duration::from_secs(3);
            let (mut parent, child) = protocol_pipe(true).unwrap();
            File::from(child).write_all(b"stdout").unwrap();
            let mut output = Vec::new();
            tokio::time::timeout(timeout, parent.read_to_end(&mut output))
                .await
                .expect("host reads data then EOF")
                .unwrap();
            assert_eq!(output, b"stdout");

            let (mut parent, child) = protocol_pipe(false).unwrap();
            let reader = tokio::task::spawn_blocking(move || {
                let mut request = Vec::new();
                File::from(child).read_to_end(&mut request).unwrap();
                request
            });
            tokio::time::timeout(timeout, parent.write_all(b"stdin"))
                .await
                .expect("host writes to child stdin")
                .unwrap();
            drop(parent);
            let request = tokio::time::timeout(timeout, reader)
                .await
                .expect("child reads data then EOF")
                .unwrap();
            assert_eq!(request, b"stdin");
        });
    }

    #[test]
    fn failed_resume_is_unconfirmed_even_when_job_drop_later_cleans_up() {
        // The test harness is created suspended; no child test code executes.
        let (helper, thread) = create_suspended(&std::env::current_exe().unwrap()).unwrap();
        let process = helper.process.try_clone().unwrap();
        let raw = unsafe { CreateEventW(null(), 0, 0, null()) };
        assert!(!raw.is_null());
        let wrong_thread = unsafe { OwnedHandle::from_raw_handle(raw) };
        drop(thread);
        assert!(matches!(
            resume(helper, wrong_thread),
            Err(SpawnError::Unconfirmed(_))
        ));
        // This later test observation is not available to the failed start call.
        assert_eq!(
            unsafe { WaitForSingleObject(process.as_raw_handle(), 2000) },
            windows_sys::Win32::Foundation::WAIT_OBJECT_0
        );
    }
}
