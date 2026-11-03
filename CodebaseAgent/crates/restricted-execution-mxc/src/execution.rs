//! Host-owned execution. A timed observation never transfers or drops ownership.

use crate::job::{DrainStatus, ExecutionJob};
use crate::{
    launcher,
    protocol::{self, Event, ExecutionFact, Observer},
    request::ExecutionRequest,
};
use std::collections::VecDeque;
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
const INCREMENTAL_OUTPUT_BYTES: usize = 64 * 1024;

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

/// Half-open byte interval omitted before the returned incremental output.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputGap {
    pub start_offset: u64,
    pub end_offset: u64,
}

/// Raw bytes from one stream. Offsets are absolute from the stream's start.
/// The next read continues at end_offset unless newer output overflows the ring.
#[derive(Clone, Debug, Default)]
pub struct OutputChunk {
    pub bytes: Vec<u8>,
    pub start_offset: u64,
    pub end_offset: u64,
    /// Total bytes captured at this observation, including any retained tail.
    pub available_end_offset: u64,
    pub dropped: Option<OutputGap>,
    pub read_failed: bool,
}

#[derive(Clone, Debug, Default)]
pub struct IncrementalOutput {
    pub stdout: OutputChunk,
    pub stderr: OutputChunk,
}

#[derive(Default)]
struct OutputCapture {
    head: CapturedOutput,
    pending: VecDeque<u8>,
    produced: u64,
    consumed: u64,
}

impl OutputCapture {
    fn append(&mut self, bytes: &[u8], head_limit: usize) {
        let keep = bytes
            .len()
            .min(head_limit.saturating_sub(self.head.bytes.len()));
        self.head.bytes.extend_from_slice(&bytes[..keep]);
        self.head.truncated |= keep < bytes.len();
        self.produced += bytes.len() as u64;
        if bytes.len() >= INCREMENTAL_OUTPUT_BYTES {
            self.pending.clear();
            self.pending
                .extend(&bytes[bytes.len() - INCREMENTAL_OUTPUT_BYTES..]);
        } else {
            let discard = self
                .pending
                .len()
                .saturating_add(bytes.len())
                .saturating_sub(INCREMENTAL_OUTPUT_BYTES);
            self.pending.drain(..discard);
            self.pending.extend(bytes);
        }
    }

    fn take_output(&mut self, maximum_bytes: usize) -> OutputChunk {
        let start_offset = self.produced - self.pending.len() as u64;
        let count = maximum_bytes.min(self.pending.len());
        let bytes = self.pending.drain(..count).collect();
        let end_offset = start_offset + count as u64;
        let dropped = (self.consumed < start_offset).then_some(OutputGap {
            start_offset: self.consumed,
            end_offset: start_offset,
        });
        self.consumed = end_offset;
        OutputChunk {
            bytes,
            start_offset,
            end_offset,
            available_end_offset: self.produced,
            dropped,
            read_failed: self.head.read_failed,
        }
    }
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
    stdout: Arc<Mutex<OutputCapture>>,
    stderr: Arc<Mutex<OutputCapture>>,
    stop_reason: Option<StopReason>,
    reclaimed: bool,
}

fn drain(mut reader: impl Read, limit: usize, output: Arc<Mutex<OutputCapture>>) {
    let mut buffer = [0; 8192];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => return,
            Ok(count) => {
                output.lock().unwrap().append(&buffer[..count], limit);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                output.lock().unwrap().head.read_failed = true;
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
        let stdout = Arc::new(Mutex::new(OutputCapture::default()));
        let stderr = Arc::new(Mutex::new(OutputCapture::default()));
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

    /// Consume at most maximum_bytes from each stream's 64 KiB ring. Retains
    /// unread bytes, including after reclamation. This does not wait or alter
    /// process ownership; the command owner uses observe to wait for progress.
    /// Decoding bytes and handling split UTF-8 characters belong to the caller.
    pub fn take_output(&mut self, maximum_bytes: usize) -> IncrementalOutput {
        IncrementalOutput {
            stdout: self.stdout.lock().unwrap().take_output(maximum_bytes),
            stderr: self.stderr.lock().unwrap().take_output(maximum_bytes),
        }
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
                    stdout: self.stdout.lock().unwrap().head.clone(),
                    stderr: self.stderr.lock().unwrap().head.clone(),
                });
            }
            thread::sleep(Duration::from_millis(5).min(budget.saturating_sub(start.elapsed())));
        }
    }
}

#[cfg(test)]
mod output_tests {
    use super::*;

    #[test]
    fn incremental_capture_consumes_new_bytes_without_changing_legacy_head() {
        let mut capture = OutputCapture::default();
        capture.append(b"first", 4);
        let first = capture.take_output(usize::MAX);
        assert_eq!(first.bytes, b"first");
        assert_eq!((first.start_offset, first.end_offset), (0, 5));
        assert!(first.dropped.is_none());
        assert!(!first.read_failed);
        capture.append(b"second", 4);
        let second = capture.take_output(usize::MAX);
        assert_eq!(second.bytes, b"second");
        assert_eq!((second.start_offset, second.end_offset), (5, 11));
        assert!(second.dropped.is_none());
        let empty = capture.take_output(usize::MAX);
        assert!(empty.bytes.is_empty());
        assert_eq!((empty.start_offset, empty.end_offset), (11, 11));
        assert!(empty.dropped.is_none());
        assert_eq!(capture.head.bytes, b"firs");
        assert!(capture.head.truncated);
    }

    #[test]
    fn bounded_capture_reports_exact_lost_interval_and_can_continue_after_consumption() {
        let mut capture = OutputCapture::default();
        capture.append(b"old", 2);
        capture.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES + 7], 2);
        assert_eq!(capture.pending.len(), INCREMENTAL_OUTPUT_BYTES);
        let chunk = capture.take_output(usize::MAX);
        assert_eq!(chunk.bytes, vec![b'x'; INCREMENTAL_OUTPUT_BYTES]);
        assert_eq!(chunk.start_offset, 10);
        assert_eq!(chunk.end_offset, INCREMENTAL_OUTPUT_BYTES as u64 + 10);
        assert_eq!(
            chunk.dropped,
            Some(OutputGap {
                start_offset: 0,
                end_offset: 10
            })
        );
        assert!(capture.pending.is_empty());
        capture.append(b"tail", 2);
        let tail = capture.take_output(usize::MAX);
        assert_eq!(tail.bytes, b"tail");
        assert_eq!(tail.start_offset, chunk.end_offset);
        assert_eq!(tail.end_offset, chunk.end_offset + 4);
        assert!(tail.dropped.is_none());
    }

    #[test]
    fn overflow_after_a_read_reports_only_new_loss_and_preserves_raw_byte_boundaries() {
        let mut capture = OutputCapture::default();
        capture.append(b"seen", 16);
        capture.take_output(usize::MAX);
        capture.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES - 1], 16);
        capture.append("中".as_bytes(), 16);
        let chunk = capture.take_output(usize::MAX);
        assert_eq!(chunk.start_offset, 6);
        assert_eq!(chunk.end_offset, INCREMENTAL_OUTPUT_BYTES as u64 + 6);
        assert_eq!(
            chunk.dropped,
            Some(OutputGap {
                start_offset: 4,
                end_offset: 6
            })
        );
        assert!(chunk.bytes.ends_with("中".as_bytes()));
        capture.append(&[0xe4], 16);
        capture.head.read_failed = true;
        let chunk = capture.take_output(usize::MAX);
        assert_eq!(chunk.bytes, [0xe4]);
        assert!(chunk.read_failed);
    }

    #[test]
    fn limited_reads_retain_unread_tail_and_report_new_overflow_from_last_delivery() {
        let mut capture = OutputCapture::default();
        capture.append(b"abcdef", 2);
        let first = capture.take_output(2);
        assert_eq!(first.bytes, b"ab");
        assert_eq!(
            (
                first.start_offset,
                first.end_offset,
                first.available_end_offset
            ),
            (0, 2, 6)
        );
        let second = capture.take_output(2);
        assert_eq!(second.bytes, b"cd");
        assert_eq!(
            (
                second.start_offset,
                second.end_offset,
                second.available_end_offset
            ),
            (2, 4, 6)
        );
        assert!(second.dropped.is_none());
        capture.append(&vec![b'x'; INCREMENTAL_OUTPUT_BYTES], 2);
        let third = capture.take_output(2);
        assert_eq!(third.bytes, b"xx");
        assert_eq!(
            third.dropped,
            Some(OutputGap {
                start_offset: 4,
                end_offset: 6
            })
        );
        assert_eq!((third.start_offset, third.end_offset), (6, 8));
        assert_eq!(
            third.available_end_offset,
            INCREMENTAL_OUTPUT_BYTES as u64 + 6
        );
        let fourth = capture.take_output(2);
        assert_eq!((fourth.start_offset, fourth.end_offset), (8, 10));
        assert!(fourth.dropped.is_none());
        assert_eq!(capture.pending.len(), INCREMENTAL_OUTPUT_BYTES - 4);
    }

    #[test]
    fn pipe_drain_preserves_legacy_head_and_incremental_output_after_read_failure() {
        struct BrokenReader(bool);
        impl Read for BrokenReader {
            fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
                if std::mem::replace(&mut self.0, true) {
                    return Err(io::Error::other("injected pipe failure"));
                }
                buffer[..6].copy_from_slice(b"abcdef");
                Ok(6)
            }
        }
        let output = Arc::new(Mutex::new(OutputCapture::default()));
        drain(BrokenReader(false), 2, output.clone());
        let mut capture = output.lock().unwrap();
        assert_eq!(capture.head.bytes, b"ab");
        assert!(capture.head.truncated);
        assert!(capture.head.read_failed);
        let first = capture.take_output(3);
        assert_eq!(first.bytes, b"abc");
        assert!(first.read_failed);
        let last = capture.take_output(3);
        assert_eq!(last.bytes, b"def");
        assert_eq!(last.end_offset, last.available_end_offset);
        assert!(last.read_failed);
        assert!(capture.take_output(3).bytes.is_empty());
    }
}
