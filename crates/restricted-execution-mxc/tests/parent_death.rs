#![cfg(windows)]
//! Tests host-owned Job teardown with both mock and native MXC workloads.
//! Pre-resume parent death remains a separate gate: the public Execution API
//! intentionally does not expose a launch-pause hook merely for this test.

use std::io::{BufRead, BufReader};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;
use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, OpenProcess, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE, TerminateProcess,
    WaitForSingleObject,
};

struct Host(Child);
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct ObservedProcess(OwnedHandle);
impl ObservedProcess {
    fn open(pid: u32) -> Self {
        // The helper is alive and waiting during this handshake. Capture the
        // exact kernel object now, before host termination can recycle its PID.
        let raw = unsafe { OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_TERMINATE, 0, pid) };
        assert!(
            !raw.is_null(),
            "OpenProcess({pid}): {}",
            std::io::Error::last_os_error()
        );
        Self(unsafe { OwnedHandle::from_raw_handle(raw) })
    }
    fn wait(&self, milliseconds: u32) -> u32 {
        unsafe { WaitForSingleObject(self.0.as_raw_handle(), milliseconds) }
    }
}
impl Drop for ObservedProcess {
    fn drop(&mut self) {
        // Failure cleanup is deliberately after assertions, never their evidence.
        if self.wait(0) == WAIT_TIMEOUT {
            unsafe { TerminateProcess(self.0.as_raw_handle(), 99) };
            let _ = self.wait(2000);
        }
    }
}

#[test]
#[ignore = "explicit finite host/helper/descendant fixture; no native MXC isolation claim"]
fn killing_host_reaps_helper_and_descendant_without_cooperative_cleanup() {
    killing_host("host");
}

#[test]
#[ignore = "explicit native MXC host/root/descendant hard-exit fixture"]
fn killing_native_host_reaps_workload_and_descendant() {
    killing_host("host-native");
}

fn killing_host(role: &str) {
    let mut host = Host(
        Command::new(env!("CARGO_BIN_EXE_mxc-parent-fixture"))
            .arg(role)
            .creation_flags(CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap(),
    );
    let stdout = host.0.stdout.take().unwrap();
    let (sender, receiver) = mpsc::channel();
    let reader = std::thread::spawn(move || {
        let mut line = String::new();
        let result = BufReader::new(stdout).read_line(&mut line).map(|_| line);
        let _ = sender.send(result);
    });
    let line = receiver
        .recv_timeout(Duration::from_secs(10))
        .expect("host must publish live helper and descendant within ten seconds")
        .unwrap();
    reader.join().unwrap();
    let identities = line
        .trim()
        .strip_prefix("owned=")
        .expect("fixture handshake");
    let pids: Vec<u32> = identities
        .split(',')
        .map(|pid| pid.parse().unwrap())
        .collect();
    assert_eq!(pids.len(), 2);
    assert_ne!(pids[0], pids[1]);
    assert!(
        pids.iter()
            .all(|pid| *pid != host.0.id() && *pid != std::process::id())
    );
    let observed: Vec<_> = pids.into_iter().map(ObservedProcess::open).collect();
    assert!(host.0.try_wait().unwrap().is_none());
    for process in &observed {
        assert_eq!(
            process.wait(0),
            WAIT_TIMEOUT,
            "owned process must initially be alive"
        );
    }
    // Child::kill on Windows uses forced termination, so host destructors and
    // Execution::cancel cannot be responsible for the observed tree teardown.
    host.0.kill().unwrap();
    host.0.wait().unwrap();
    for process in &observed {
        assert_eq!(
            process.wait(5000),
            WAIT_OBJECT_0,
            "job member survived host death"
        );
    }
}
