//! Local regression tests; not part of the upstream-derived component.
use crate::job::ExecutionJob;
use crate::proc_thread_attr::ProcThreadAttributeList;
use std::mem::{size_of, zeroed};
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use windows_sys::Win32::System::Threading::*;

#[test]
fn attribute_capacity_failure_can_be_dropped_and_recreated() {
    let job = ExecutionJob::new().unwrap();
    let mut attributes = ProcThreadAttributeList::new(1).unwrap();
    attributes.set_job(job.raw_handle()).unwrap();
    assert!(attributes.set_handle_list(vec![job.raw_handle()]).is_err());
    drop(attributes);
    let mut replacement = ProcThreadAttributeList::new(1).unwrap();
    replacement.set_job(job.raw_handle()).unwrap();
}

#[test]
fn wrong_object_type_in_job_list_prevents_process_creation() {
    // A real, live event handle avoids testing merely a stale/invalid address.
    let event = unsafe { CreateEventW(null(), 0, 0, null()) };
    assert!(!event.is_null());
    let event = unsafe { OwnedHandle::from_raw_handle(event) };
    let mut attributes = ProcThreadAttributeList::new(1).unwrap();
    attributes.set_job(event.as_raw_handle()).unwrap();
    let executable: Vec<u16> = std::env::current_exe()
        .unwrap()
        .as_os_str()
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut command: Vec<u16> = "attribute-fixture --help\0".encode_utf16().collect();
    let mut startup: STARTUPINFOEXW = unsafe { zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.lpAttributeList = attributes.as_mut_ptr();
    let mut process: PROCESS_INFORMATION = unsafe { zeroed() };
    let created = unsafe {
        CreateProcessW(
            executable.as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            0,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_SUSPENDED | CREATE_NO_WINDOW,
            null(),
            null(),
            &startup.StartupInfo,
            &mut process,
        )
    };
    let error = std::io::Error::last_os_error();
    if created != 0 {
        // Failure cleanup only: never resume the unexpectedly created child.
        let process_handle = unsafe { OwnedHandle::from_raw_handle(process.hProcess) };
        let _thread = unsafe { OwnedHandle::from_raw_handle(process.hThread) };
        unsafe {
            TerminateProcess(process_handle.as_raw_handle(), 99);
            WaitForSingleObject(process_handle.as_raw_handle(), 2000);
        }
    }
    assert_eq!(created, 0, "wrong-type Job unexpectedly accepted: {error}");
    assert_eq!(process.hProcess, null_mut());
}
