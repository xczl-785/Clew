//! Limited extraction from OpenAI Codex (Apache-2.0), revision
//! 013972416711fafcc05fee618d42d22d1a4e3c7c:
//! codex-rs/utils/pty/src/{posix_child.rs,process_group.rs,process.rs}.
//! Changes: macOS only; synchronous explicit absolute launcher, null stdin and
//! two pipes for ordinary commands; MCP explicitly requests a third stdin pipe.
//! Both use a fixed new session and CLOEXEC descriptor policy. No PATH search,
//! compatibility spawn fallback, PTY, inherited FDs, Linux helper or Tokio types.
//! Explicit Full Access can also launch a host-selected absolute program through
//! the same process-group owner; restricted execution still prepares sandbox-exec.
//! Spawn-action RAII retains the upstream pattern. Local lifecycle correction:
//! waitid(WNOWAIT) pins the group leader until other group members disappear;
//! retirement permanently forbids group signaling before waitpid releases its PID.

use std::ffi::CString;
use std::fs::File;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::process::ExitStatus;
use std::ptr;

// Apple's spawn.h extension is not bound by libc; same constant as upstream.
const POSIX_SPAWN_SETSID: libc::c_int = 0x0400;

unsafe extern "C" {
    fn posix_spawn_file_actions_addchdir_np(
        actions: *mut libc::posix_spawn_file_actions_t,
        path: *const libc::c_char,
    ) -> libc::c_int;
}

pub(super) struct Process {
    pid: Option<libc::pid_t>,
    status: Option<ExitStatus>,
    group: libc::pid_t,
    group_retired: bool,
    reaped: bool,
}

impl Process {
    pub(super) fn spawn(
        argv: &[String],
        cwd: &str,
        environment: &[String],
    ) -> io::Result<(Self, File, File)> {
        let (process, _, stdout, stderr) = Self::spawn_inner(argv, cwd, environment, false)?;
        Ok((process, stdout, stderr))
    }

    pub(super) fn spawn_with_stdin(
        argv: &[String],
        cwd: &str,
        environment: &[String],
    ) -> io::Result<(Self, File, File, File)> {
        let (process, stdin, stdout, stderr) = Self::spawn_inner(argv, cwd, environment, true)?;
        Ok((
            process,
            stdin.expect("piped stdin requested"),
            stdout,
            stderr,
        ))
    }

    fn spawn_inner(
        argv: &[String],
        cwd: &str,
        environment: &[String],
        piped_stdin: bool,
    ) -> io::Result<(Self, Option<File>, File, File)> {
        if argv
            .first()
            .is_none_or(|program| !std::path::Path::new(program).is_absolute())
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "absolute host-selected executable required",
            ));
        }
        let args = argv
            .iter()
            .map(|value| c_string(value))
            .collect::<io::Result<Vec<_>>>()?;
        let argv = args
            .iter()
            .map(|arg| arg.as_ptr().cast_mut())
            .chain(std::iter::once(ptr::null_mut()))
            .collect::<Vec<_>>();
        let env = environment
            .iter()
            .map(|value| c_string(value))
            .collect::<io::Result<Vec<_>>>()?;
        let envp = env
            .iter()
            .map(|entry| entry.as_ptr().cast_mut())
            .chain(std::iter::once(ptr::null_mut()))
            .collect::<Vec<_>>();
        let cwd = c_string(cwd)?;
        let (stdin_read, stdin_write) = if piped_stdin {
            let (read, write) = io::pipe()?;
            let write = File::from(OwnedFd::from(write));
            nonblocking(&write)?;
            // Darwin fcntl.h: reject writes to a closed child pipe with EPIPE
            // without depending on the caller process's SIGPIPE disposition.
            const F_SETNOSIGPIPE: libc::c_int = 73;
            cvt_errno(unsafe { libc::fcntl(write.as_raw_fd(), F_SETNOSIGPIPE, 1) })?;
            (File::from(OwnedFd::from(read)), Some(write))
        } else {
            (File::open("/dev/null")?, None)
        };
        let (stdout_read, stdout_write) = io::pipe()?;
        let (stderr_read, stderr_write) = io::pipe()?;
        let child_fds = [
            child_fd(stdin_read.into())?,
            child_fd(stdout_write.into())?,
            child_fd(stderr_write.into())?,
        ];
        let stdout_read = File::from(OwnedFd::from(stdout_read));
        let stderr_read = File::from(OwnedFd::from(stderr_read));
        nonblocking(&stdout_read)?;
        nonblocking(&stderr_read)?;

        let mut actions = MaybeUninit::uninit();
        // SAFETY: RAII ownership begins only after successful initialization.
        cvt(unsafe { libc::posix_spawn_file_actions_init(actions.as_mut_ptr()) })?;
        let mut actions = FileActions(unsafe { actions.assume_init() });
        let mut attrs = MaybeUninit::uninit();
        cvt(unsafe { libc::posix_spawnattr_init(attrs.as_mut_ptr()) })?;
        let mut attrs = Attributes(unsafe { attrs.assume_init() });
        let mut pid = 0;
        // SAFETY: Strings, initialized attrs/actions and FDs outlive the call.
        unsafe {
            cvt(posix_spawn_file_actions_addchdir_np(
                &mut actions.0,
                cwd.as_ptr(),
            ))?;
            for (target, source) in child_fds.iter().enumerate() {
                cvt(libc::posix_spawn_file_actions_adddup2(
                    &mut actions.0,
                    source.as_raw_fd(),
                    target as i32,
                ))?;
            }
            let mut defaults = std::mem::zeroed();
            cvt_errno(libc::sigemptyset(&mut defaults))?;
            cvt_errno(libc::sigaddset(&mut defaults, libc::SIGPIPE))?;
            cvt(libc::posix_spawnattr_setsigdefault(&mut attrs.0, &defaults))?;
            cvt(libc::posix_spawnattr_setflags(
                &mut attrs.0,
                (POSIX_SPAWN_SETSID
                    | libc::POSIX_SPAWN_CLOEXEC_DEFAULT
                    | libc::POSIX_SPAWN_SETSIGDEF) as _,
            ))?;
            cvt(libc::posix_spawn(
                &mut pid,
                args[0].as_ptr(),
                &actions.0,
                &attrs.0,
                argv.as_ptr(),
                envp.as_ptr(),
            ))?;
        }
        Ok((
            Self {
                pid: Some(pid),
                status: None,
                group: pid,
                group_retired: false,
                reaped: false,
            },
            stdin_write,
            stdout_read,
            stderr_read,
        ))
    }

    /// Observe an exit without releasing the leader PID. Its zombie retains the
    /// original session/group identity while same-group cleanup is still active.
    pub(super) fn try_wait(&mut self) -> io::Result<Option<i32>> {
        if let Some(status) = self.status {
            return Ok(Some(exit_code_from_status(status)));
        }
        let pid = self
            .pid
            .ok_or_else(|| io::Error::from_raw_os_error(libc::ECHILD))?;
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        // SAFETY: We exclusively own this unreaped child PID and writable storage.
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                pid as _,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        if result == -1 {
            let error = io::Error::last_os_error();
            if error.raw_os_error() == Some(libc::ECHILD) {
                // Someone else released the PID: never signal its numeric group
                // again, and never turn this loss of ownership into reclamation.
                self.pid = None;
                self.group_retired = true;
            }
            return Err(error);
        }
        if info.si_pid == 0 {
            return Ok(None);
        }
        if info.si_pid != pid {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected waitid child identity",
            ));
        }
        let status = match info.si_code {
            libc::CLD_EXITED => info.si_status << 8,
            libc::CLD_KILLED => info.si_status,
            libc::CLD_DUMPED => info.si_status | 0x80,
            _ => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "unexpected waitid exit event",
                ));
            }
        };
        self.status = Some(ExitStatus::from_raw(status));
        Ok(Some(exit_code_from_status(self.status.unwrap())))
    }

    pub(super) fn signal(&mut self, signal: libc::c_int) -> io::Result<()> {
        // Unlike Codex's per-member EPERM fallback, this path never signals an
        // enumerated PID whose identity could change between getpgid and kill.
        // A group denial stays an error and the owner remains unconfirmed.
        self.signal_with(signal, |group, signal| {
            signal_process_group_id(group as libc::pid_t, signal)
        })
    }

    fn signal_with(
        &mut self,
        signal: libc::c_int,
        send: impl FnOnce(u32, libc::c_int) -> io::Result<bool>,
    ) -> io::Result<()> {
        if self.group_retired || self.pid.is_none() {
            return Ok(());
        }
        send(self.group as u32, signal).map(|_| ())
    }

    /// A terminal, still-unreaped leader cannot create any new members. Once the
    /// queried group contains no other PID, retire the numeric group permanently
    /// and only then reap. Reader EOF is independent and may arrive much later.
    pub(super) fn reap_if_group_complete(&mut self) -> io::Result<bool> {
        self.reap_with_members(group_members)
    }

    fn reap_with_members(
        &mut self,
        query: impl FnOnce(libc::pid_t) -> io::Result<Vec<libc::pid_t>>,
    ) -> io::Result<bool> {
        if self.reaped {
            return Ok(true);
        }
        let pid = self
            .pid
            .ok_or_else(|| io::Error::from_raw_os_error(libc::ECHILD))?;
        if self.status.is_none() {
            return Ok(false);
        }
        if !self.group_retired {
            if query(self.group)?
                .iter()
                .any(|member| *member > 0 && *member != pid)
            {
                return Ok(false);
            }
            // No signal path, including Drop, may use this PGID after this point.
            self.group_retired = true;
        }
        let mut status = 0;
        // SAFETY: waitid(WNOWAIT) observed this owned child as terminal. The wait
        // is nonblocking even if an unexpected external waiter changed its state.
        match unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } {
            0 => Ok(false),
            -1 => {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(libc::ECHILD) {
                    self.pid = None;
                }
                Err(error)
            }
            waited if waited == pid => {
                self.pid = None;
                self.status = Some(ExitStatus::from_raw(status));
                self.reaped = true;
                Ok(true)
            }
            _ => Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "unexpected waitpid child identity",
            )),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.signal(libc::SIGKILL);
        let Some(pid) = self.pid.take() else { return };
        self.group_retired = true;
        // SAFETY: An unreaped child retains its PID; it cannot have been reused.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
        }
        // Like Codex NativeChild, reap without depending on an async runtime.
        if std::thread::Builder::new()
            .name("seatbelt-child-reaper".into())
            .spawn(move || reap(pid))
            .is_err()
        {
            reap(pid);
        }
    }
}

fn reap(pid: libc::pid_t) {
    loop {
        // SAFETY: Drop transferred exclusive ownership of the unreaped PID.
        let result = unsafe { libc::waitpid(pid, ptr::null_mut(), 0) };
        if result != -1 || io::Error::last_os_error().kind() != io::ErrorKind::Interrupted {
            break;
        }
    }
}

fn exit_code_from_status(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| status.signal().map_or(-1, |signal| 128 + signal))
}

fn c_string(value: &str) -> io::Result<CString> {
    CString::new(value)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "nul byte in execution request"))
}

fn child_fd(fd: OwnedFd) -> io::Result<OwnedFd> {
    // SAFETY: Newly duplicated descriptor is exclusively owned by the returned FD.
    let duplicate = unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 3) };
    cvt_errno(duplicate)?;
    Ok(unsafe { OwnedFd::from_raw_fd(duplicate) })
}

fn nonblocking(file: &File) -> io::Result<()> {
    // SAFETY: The descriptor remains open and owned by file.
    let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
    cvt_errno(flags)?;
    cvt_errno(unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK) })
}

fn cvt(result: libc::c_int) -> io::Result<()> {
    if result == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(result))
    }
}

fn cvt_errno(result: libc::c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

struct FileActions(libc::posix_spawn_file_actions_t);
struct Attributes(libc::posix_spawnattr_t);
impl Drop for FileActions {
    fn drop(&mut self) {
        unsafe {
            libc::posix_spawn_file_actions_destroy(&mut self.0);
        }
    }
}
impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe {
            libc::posix_spawnattr_destroy(&mut self.0);
        }
    }
}

// The group signal body retains the fixed Codex source. The per-member
// EPERM fallback is intentionally omitted: enumerated member PID identities
// cannot be atomically bound to a later kill(pid) on this interface.
fn signal_process_group_id(pgid: libc::pid_t, signal: libc::c_int) -> io::Result<bool> {
    use std::io::ErrorKind;

    let result = unsafe { libc::killpg(pgid, signal) };
    if result == -1 {
        let err = io::Error::last_os_error();
        if err.kind() == ErrorKind::NotFound || err.raw_os_error() == Some(libc::ESRCH) {
            return Ok(false);
        }
        return Err(err);
    }

    Ok(true)
}

#[cfg(test)]
mod identity_tests {
    use super::*;
    use crate::request::{Environment, ExecutionRequest, FileSystemPolicy, NetworkMode};
    use std::time::{Duration, Instant};

    fn spawn_fixture(script: &str) -> Process {
        let cwd = std::env::temp_dir()
            .canonicalize()
            .unwrap()
            .to_string_lossy()
            .into_owned();
        let request = ExecutionRequest {
            argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
            cwd,
            environment: Environment::Explicit(vec!["PATH=/usr/bin:/bin".into()]),
            filesystem: FileSystemPolicy {
                broad_read: true,
                include_platform_defaults: true,
                ..Default::default()
            },
            network: NetworkMode::Deny,
        };
        let prepared = crate::policy::prepare(&request).unwrap();
        let (process, _stdout, _stderr) =
            Process::spawn(&prepared.argv, &prepared.cwd, &prepared.environment).unwrap();
        process
    }

    fn exited_fixture() -> Process {
        let mut process = spawn_fixture("exit 7");
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if process.try_wait().unwrap().is_some() {
                return process;
            }
            assert!(
                Instant::now() < deadline,
                "fixture must exit within its bound"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn observing_exit_keeps_the_leader_pid_reserved_until_group_cleanup() {
        let process = exited_fixture();
        assert_eq!(
            process.pid,
            Some(process.group),
            "exit observation must not reap the group leader"
        );
        let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
        let result = unsafe {
            libc::waitid(
                libc::P_PID,
                process.group as _,
                &mut info,
                libc::WEXITED | libc::WNOHANG | libc::WNOWAIT,
            )
        };
        assert_eq!(result, 0, "WNOWAIT observation leaves our child waitable");
        assert_eq!(info.si_pid, process.group);
        assert_eq!(info.si_status, 7);
    }
    #[test]
    fn reaping_permanently_retires_the_numeric_group_before_any_later_signal() {
        let mut process = exited_fixture();
        assert!(process.reap_if_group_complete().unwrap());
        assert!(process.pid.is_none());
        assert!(process.reaped && process.group_retired);
        let mut calls = 0;
        process
            .signal_with(libc::SIGKILL, |_, _| {
                calls += 1;
                Ok(true)
            })
            .unwrap();
        assert_eq!(
            calls, 0,
            "the PGID may already belong to an unrelated group after reap"
        );
        assert!(process.reap_if_group_complete().unwrap());
        // The direct leader was actually reaped, rather than held for pipe EOF.
        let mut status = 0;
        assert_eq!(
            unsafe { libc::waitpid(process.group, &mut status, libc::WNOHANG) },
            -1
        );
        assert_eq!(
            io::Error::last_os_error().raw_os_error(),
            Some(libc::ECHILD)
        );
    }

    #[test]
    fn failed_group_query_keeps_identity_and_does_not_certify_reclamation() {
        let mut process = exited_fixture();
        let failure = process.reap_with_members(|_| Err(io::Error::from_raw_os_error(libc::EPERM)));
        assert_eq!(failure.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(process.pid, Some(process.group));
        assert!(!process.reaped && !process.group_retired);
        let mut calls = 0;
        process
            .signal_with(libc::SIGKILL, |_, _| {
                calls += 1;
                Ok(true)
            })
            .unwrap();
        assert_eq!(
            calls, 1,
            "the reserved leader still protects group identity during retry"
        );
        assert!(process.reap_if_group_complete().unwrap());
    }
    #[test]
    fn eperm_does_not_signal_unowned_member_pids() {
        let mut process = spawn_fixture("sleep 30");
        let mut group_attempts = 0;
        let result = process.signal_with(libc::SIGKILL, |_, _| {
            group_attempts += 1;
            Err(io::Error::from_raw_os_error(libc::EPERM))
        });
        assert_eq!(group_attempts, 1);
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(
            process.pid,
            Some(process.group),
            "a denied signal must retain owned leader identity"
        );
        assert!(!process.reaped && !process.group_retired);
        assert!(
            !process.reap_if_group_complete().unwrap(),
            "signal failure is not termination confirmation"
        );
    }
}

fn group_members(process_group_id: libc::pid_t) -> io::Result<Vec<libc::pid_t>> {
    let mut process_ids: Vec<libc::pid_t> = vec![0; 16];
    loop {
        let buffer_size = libc::c_int::try_from(std::mem::size_of_val(process_ids.as_slice()))
            .map_err(|_| {
                io::Error::new(io::ErrorKind::InvalidData, "process group is too large")
            })?;
        // libproc can return zero with errno set on a failed query.
        unsafe {
            *libc::__error() = 0;
        }
        let count = unsafe {
            libc::proc_listpgrppids(
                process_group_id,
                process_ids.as_mut_ptr().cast(),
                buffer_size,
            )
        };
        if count < 0 || (count == 0 && unsafe { *libc::__error() } != 0) {
            return Err(io::Error::last_os_error());
        }
        let count = count as usize;
        if count < process_ids.len() {
            process_ids.truncate(count);
            break;
        }
        let capacity = process_ids.len().checked_mul(2).ok_or_else(|| {
            io::Error::new(io::ErrorKind::InvalidData, "process group is too large")
        })?;
        process_ids.resize(capacity, 0);
    }
    Ok(process_ids)
}
