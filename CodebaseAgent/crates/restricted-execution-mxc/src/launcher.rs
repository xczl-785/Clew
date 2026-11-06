//! Private helper and explicitly unrestricted launch glue using process attributes.
//! The attribute list binds the Job atomically; no uncontained retry.

use std::ffi::OsStr;
use std::fs::File;
use std::io;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::*;

use crate::job::ExecutionJob as Job;
use crate::proc_thread_attr::ProcThreadAttributeList;

pub(crate) struct Helper {
    pub job: Job,
    pub process: OwnedHandle,
    pub input: File,
    pub stdout: File,
    pub stderr: File,
    pub control: File,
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
        entries.sort_by_key(|entry| entry.to_ascii_uppercase());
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

fn resume(helper: Helper, thread: OwnedHandle) -> Result<Helper, SpawnError> {
    if unsafe { ResumeThread(thread.as_raw_handle()) } != 1 {
        let error = io::Error::last_os_error();
        let _ = helper.job.terminate(u32::MAX);
        // Closing the Job requests cleanup; it is not observed reclamation.
        return Err(SpawnError::Unconfirmed(error));
    }
    Ok(helper)
}

// Every error here precedes successful CreateProcess; no fallible operations
// follow ownership of the returned process/thread handles.
fn create_suspended(helper_path: &Path) -> io::Result<(Helper, OwnedHandle)> {
    if !helper_path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "helper path must be absolute",
        ));
    }
    let executable = wide(helper_path.as_os_str())?;
    let job = Job::new()?;
    let (input, child_input) = pipe(false)?;
    let (stdout, child_stdout) = pipe(true)?;
    let (stderr, child_stderr) = pipe(true)?;
    let (control, child_control) = pipe(true)?;
    let mut attributes = ProcThreadAttributeList::new(2)?;
    attributes.set_handle_list(vec![
        child_input.as_raw_handle(),
        child_stdout.as_raw_handle(),
        child_stderr.as_raw_handle(),
        child_control.as_raw_handle(),
    ])?;
    attributes.set_job(job.raw_handle())?;
    let command = format!(
        "mxc-helper --control {}",
        child_control.as_raw_handle() as usize
    );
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
    Ok((
        Helper {
            job,
            process,
            input,
            stdout,
            stderr,
            control,
        },
        thread,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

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
