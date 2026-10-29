//! Host-owned execution. A timed observation never transfers or drops ownership.

use crate::job::{DrainStatus, ExecutionJob};
use crate::{
    launcher,
    protocol::{self, Event, ExecutionFact, Observer},
    request::ExecutionRequest,
};
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::io::OwnedHandle;
use std::path::Path;
use std::sync::{Arc, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::WAIT_OBJECT_0;
use windows_sys::Win32::System::Threading::WaitForSingleObject;

pub const MAX_REQUEST_BYTES: usize = 1024 * 1024;

/// Launch failure facts, independent of OS error text or transport details.
/// Only Unconfirmed permits a helper to have been created; callers must retain
/// their execution-domain quarantine in that case.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum StartError {
    #[error("invalid or oversized execution request")]
    InvalidRequest,
    #[error("helper is unavailable")]
    HelperUnavailable,
    #[error("helper was not started")]
    NotStarted,
    #[error("helper execution and cleanup are unconfirmed")]
    Unconfirmed,
}

#[derive(Clone, Debug, Default)]
pub struct CapturedOutput {
    pub bytes: Vec<u8>,
    pub truncated: bool,
    pub read_failed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopReason {
    Cancelled,
    TimedOut,
    Completed,
    HelperLost,
}

#[derive(Clone, Debug)]
pub struct Snapshot {
    pub fact: ExecutionFact,
    pub stop_reason: Option<StopReason>,
    /// True only after the outer job is empty and all pipe workers have ended.
    pub resources_reclaimed: bool,
    pub stdout: CapturedOutput,
    pub stderr: CapturedOutput,
}

enum Control {
    Event(Event),
    Invalid,
    Closed,
}

pub struct Execution {
    job: ExecutionJob,
    process: OwnedHandle,
    observer: Option<Observer>,
    fact: ExecutionFact,
    control: mpsc::Receiver<Control>,
    workers: Vec<JoinHandle<()>>,
    stdout: Arc<Mutex<CapturedOutput>>,
    stderr: Arc<Mutex<CapturedOutput>>,
    stop_reason: Option<StopReason>,
    reclaimed: bool,
}

fn drain(mut reader: File, limit: usize, output: Arc<Mutex<CapturedOutput>>) {
    let mut buffer = [0; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => {
                let mut captured = output.lock().unwrap();
                let keep = count.min(limit.saturating_sub(captured.bytes.len()));
                captured.bytes.extend_from_slice(&buffer[..keep]);
                captured.truncated |= keep < count;
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                output.lock().unwrap().read_failed = true;
                return;
            }
        }
    }
}

impl Execution {
    pub fn start(
        helper: &Path,
        request: &ExecutionRequest,
        output_limit: usize,
    ) -> Result<Self, StartError> {
        request.validate().map_err(|_| StartError::InvalidRequest)?;
        let bytes = serde_json::to_vec(request).map_err(|_| StartError::InvalidRequest)?;
        if bytes.len() > MAX_REQUEST_BYTES {
            return Err(StartError::InvalidRequest);
        }
        if !helper.is_file() {
            return Err(StartError::HelperUnavailable);
        }
        let helper = launcher::spawn(helper).map_err(|error| match error {
            launcher::SpawnError::NotCreated(_) => StartError::NotStarted,
            launcher::SpawnError::Unconfirmed(_) => StartError::Unconfirmed,
        })?;
        let stdout = Arc::new(Mutex::new(CapturedOutput::default()));
        let stderr = Arc::new(Mutex::new(CapturedOutput::default()));
        let (tx, control) = mpsc::channel();
        let out = stdout.clone();
        let err = stderr.clone();
        let input_tx = tx.clone();
        let workers = vec![
            thread::spawn(move || drain(helper.stdout, output_limit, out)),
            thread::spawn(move || drain(helper.stderr, output_limit, err)),
            thread::spawn(move || {
                let mut input = helper.input;
                if input.write_all(&bytes).is_err() {
                    let _ = input_tx.send(Control::Invalid);
                }
            }),
            thread::spawn(move || {
                let mut pipe = helper.control;
                loop {
                    match protocol::read_event(&mut pipe) {
                        Ok(Some(event)) => {
                            if tx.send(Control::Event(event)).is_err() {
                                return;
                            }
                        }
                        Ok(None) => {
                            let _ = tx.send(Control::Closed);
                            return;
                        }
                        Err(_) => {
                            let _ = tx.send(Control::Invalid);
                            return;
                        }
                    }
                }
            }),
        ];
        Ok(Self {
            job: helper.job,
            process: helper.process,
            observer: Some(Observer::default()),
            fact: ExecutionFact::Unknown {
                started_observed: false,
            },
            control,
            workers,
            stdout,
            stderr,
            stop_reason: None,
            reclaimed: false,
        })
    }

    pub fn cancel(&mut self) -> io::Result<()> {
        self.stop(StopReason::Cancelled)
    }

    pub fn timeout(&mut self) -> io::Result<()> {
        self.stop(StopReason::TimedOut)
    }

    fn stop(&mut self, reason: StopReason) -> io::Result<()> {
        if self.reclaimed {
            return Ok(());
        }
        if self.stop_reason.is_none() {
            self.stop_reason = Some(reason);
        }
        self.job.terminate(u32::MAX)
    }

    fn drain_control(&mut self) -> io::Result<()> {
        while let Ok(control) = self.control.try_recv() {
            match control {
                Control::Event(event) => {
                    let valid = self
                        .observer
                        .as_mut()
                        .is_some_and(|o| o.accept(event).is_ok());
                    if !valid {
                        if !matches!(
                            self.stop_reason,
                            Some(StopReason::Cancelled | StopReason::TimedOut)
                        ) {
                            self.stop_reason = Some(StopReason::HelperLost);
                        }
                        self.stop(StopReason::HelperLost)?;
                    } else if matches!(
                        event,
                        Event::Exited(_) | Event::Rejected(_) | Event::LaunchFailedUnconfirmed
                    ) {
                        self.stop(StopReason::Completed)?;
                    }
                }
                Control::Invalid => {
                    if let Some(observer) = self.observer.as_mut() {
                        observer.invalidate();
                    }
                    if !matches!(
                        self.stop_reason,
                        Some(StopReason::Cancelled | StopReason::TimedOut)
                    ) {
                        self.stop_reason = Some(StopReason::HelperLost);
                    }
                    self.job.terminate(u32::MAX)?;
                }
                Control::Closed => {
                    self.job.terminate(u32::MAX)?;
                }
            }
        }
        Ok(())
    }

    /// Wait at most this observation budget, retaining the execution object and
    /// its job when reclamation is unconfirmed. This is not an execution timeout.
    pub fn observe(&mut self, budget: Duration) -> io::Result<Snapshot> {
        let start = Instant::now();
        loop {
            self.drain_control()?;
            // Helper exit requests cleanup, but terminal facts are classified only
            // after all channel events have arrived. Never race stderr or EOF.
            if unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } == WAIT_OBJECT_0 {
                self.job.terminate(u32::MAX)?;
            }
            if self.job.wait_empty(Duration::ZERO)? == DrainStatus::Empty
                && self.workers.iter().all(JoinHandle::is_finished)
            {
                self.drain_control()?;
                for worker in self.workers.drain(..) {
                    if worker.join().is_err()
                        && let Some(observer) = self.observer.as_mut()
                    {
                        observer.invalidate();
                    }
                }
                if let Some(observer) = self.observer.take() {
                    self.fact = observer.finish();
                    if self.stop_reason.is_none() {
                        self.stop_reason = Some(StopReason::HelperLost);
                    }
                }
                self.reclaimed = true;
            }
            if self.reclaimed || start.elapsed() >= budget {
                return Ok(Snapshot {
                    fact: self.observer.as_ref().map_or(self.fact, Observer::snapshot),
                    stop_reason: self.stop_reason,
                    resources_reclaimed: self.reclaimed,
                    stdout: self.stdout.lock().unwrap().clone(),
                    stderr: self.stderr.lock().unwrap().clone(),
                });
            }
            thread::sleep(Duration::from_millis(5).min(budget.saturating_sub(start.elapsed())));
        }
    }
}
