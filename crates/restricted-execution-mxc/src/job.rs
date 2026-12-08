//! Per-execution Windows ownership boundary for the helper and its descendants.
//!
//! This is a lifecycle boundary, not a replacement for MXC access restrictions.
//! See docs/helper-ownership-design.md for the source comparison and invariants.
//! The 2026-10-29 reuse review retains this thin wrapper: transplanting upstream
//! creation/termination adds handle/preservation adapters without removing any
//! mechanism. Active-process accounting is the separate local evidence layer.

use std::io;
use std::mem::size_of;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectBasicAccountingInformation,
    JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
    TerminateJobObject,
};

/// The last handle must remain owned by the host, never inherited by a child.
pub(crate) struct ExecutionJob {
    handle: OwnedHandle,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DrainStatus {
    Empty,
    Unconfirmed { active_processes: u32 },
}

impl ExecutionJob {
    pub(crate) fn new() -> io::Result<Self> {
        // SAFETY: Null attributes make the returned handle non-inheritable;
        // a null name creates a private, anonymous job.
        let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateJobObjectW transferred a new valid handle to us.
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        // SAFETY: The all-zero value is valid for this plain Win32 input record.
        let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        // Deliberately do not allow explicit or silent breakaway, or preservation.
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        // SAFETY: The job is live and the input buffer has the required layout
        // and remains alive for the duration of this synchronous call.
        let configured = unsafe {
            SetInformationJobObject(
                handle.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&limits).cast(),
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            )
        };
        if configured == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { handle })
    }

    /// Borrowed handle for PROC_THREAD_ATTRIBUTE_JOB_LIST, not HANDLE_LIST.
    /// The caller must keep this owner alive throughout creation and execution.
    pub(crate) fn raw_handle(&self) -> HANDLE {
        self.handle.as_raw_handle()
    }

    /// Includes processes in nested jobs; a root process exit is insufficient.
    pub(crate) fn active_processes(&self) -> io::Result<u32> {
        // SAFETY: Plain Win32 output record, initialized before the API writes it.
        let mut accounting: JOBOBJECT_BASIC_ACCOUNTING_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: The job handle is owned, and the output buffer is valid and
        // correctly sized. The optional returned-length pointer may be null.
        let queried = unsafe {
            QueryInformationJobObject(
                self.raw_handle(),
                JobObjectBasicAccountingInformation,
                std::ptr::from_mut(&mut accounting).cast(),
                size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                std::ptr::null_mut(),
            )
        };
        if queried == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(accounting.ActiveProcesses)
    }

    /// Requests termination; success does not itself establish an empty job.
    pub(crate) fn terminate(&self, exit_code: u32) -> io::Result<()> {
        // SAFETY: This object owns the live job handle with termination access.
        if unsafe { TerminateJobObject(self.raw_handle(), exit_code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    /// Polls only this execution's job. On timeout or query failure the caller
    /// retains this owner and must not report resources as reclaimed.
    ///
    /// Call only after launch admission is closed: observing an initially empty
    /// job before starting a helper is not execution-completion evidence.
    pub(crate) fn wait_empty(&self, timeout: Duration) -> io::Result<DrainStatus> {
        let started = Instant::now();
        loop {
            let active_processes = self.active_processes()?;
            if active_processes == 0 {
                return Ok(DrainStatus::Empty);
            }
            let remaining = timeout.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                return Ok(DrainStatus::Unconfirmed { active_processes });
            }
            std::thread::sleep(remaining.min(Duration::from_millis(10)));
        }
    }
}

// OwnedHandle closes the job on Drop. There is no preservation API and no
// potentially blocking wait in Drop. Closing requests OS cleanup but is not
// reported as an observed DrainStatus::Empty.
