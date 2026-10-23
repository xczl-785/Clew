//! Bounded, asynchronous native plain-text clipboard writes.

use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyError {
    Busy,
    Unavailable,
    Unsupported,
}

type Backend = Box<dyn FnMut(String) -> Result<(), CopyError> + Send>;
type Completion = (u64, Result<(), CopyError>);

struct Connection {
    requests: SyncSender<(u64, String)>,
    completions: Receiver<Completion>,
}

/// One lazy, persistent worker and at most one request, including an unpolled
/// completion. Dropping the channels detaches a blocked OS call; never join it
/// from the UI thread. No clipboard access occurs until an explicit request.
pub(super) struct ClipboardWorker {
    backend: Option<Backend>,
    connection: Option<Connection>,
    pending: Option<u64>,
    next_id: u64,
    unavailable: CopyError,
}

impl Default for ClipboardWorker {
    fn default() -> Self {
        #[cfg(windows)]
        {
            let mut clipboard = None;
            Self::with_backend(move |text| {
                if clipboard.is_none() {
                    clipboard = Some(arboard::Clipboard::new().map_err(native_error)?);
                }
                clipboard
                    .as_mut()
                    .unwrap()
                    .set_text(text)
                    .map_err(native_error)
            })
        }
        #[cfg(not(windows))]
        {
            Self {
                backend: None,
                connection: None,
                pending: None,
                next_id: 0,
                unavailable: CopyError::Unsupported,
            }
        }
    }
}

#[cfg(windows)]
fn native_error(error: arboard::Error) -> CopyError {
    match error {
        arboard::Error::ClipboardOccupied => CopyError::Busy,
        arboard::Error::ClipboardNotSupported => CopyError::Unsupported,
        _ => CopyError::Unavailable,
    }
}

impl ClipboardWorker {
    pub(super) fn with_backend(
        backend: impl FnMut(String) -> Result<(), CopyError> + Send + 'static,
    ) -> Self {
        Self {
            backend: Some(Box::new(backend)),
            connection: None,
            pending: None,
            next_id: 0,
            unavailable: CopyError::Unavailable,
        }
    }

    fn start(&mut self) -> Result<(), CopyError> {
        if self.connection.is_some() {
            return Ok(());
        }
        let mut backend = self.backend.take().ok_or(self.unavailable)?;
        let (requests, incoming) = mpsc::sync_channel(1);
        let (outgoing, completions) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("clipboard".into())
            .spawn(move || {
                while let Ok((id, text)) = incoming.recv() {
                    let result = backend(text);
                    if outgoing.send((id, result)).is_err() {
                        break;
                    }
                }
            })
            .map_err(|_| CopyError::Unavailable)?;
        self.connection = Some(Connection {
            requests,
            completions,
        });
        Ok(())
    }

    pub(super) fn request(&mut self, text: String) -> Result<u64, CopyError> {
        if self.is_pending() {
            return Err(CopyError::Busy);
        }
        self.start()?;
        let id = self.next_id.checked_add(1).ok_or(CopyError::Unavailable)?;
        match self
            .connection
            .as_ref()
            .unwrap()
            .requests
            .try_send((id, text))
        {
            Ok(()) => {
                self.next_id = id;
                self.pending = Some(id);
                Ok(id)
            }
            Err(TrySendError::Full(_)) => Err(CopyError::Busy),
            Err(TrySendError::Disconnected(_)) => Err(CopyError::Unavailable),
        }
    }

    pub(super) fn poll(&mut self) -> Option<Completion> {
        let id = self.pending?;
        match self.connection.as_ref()?.completions.try_recv() {
            Ok(completion) => {
                self.pending = None;
                Some(completion)
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.pending = None;
                Some((id, Err(CopyError::Unavailable)))
            }
        }
    }

    pub(super) fn is_pending(&self) -> bool {
        self.pending.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex, mpsc};
    use std::time::{Duration, Instant};

    fn completion(worker: &mut ClipboardWorker) -> (u64, Result<(), CopyError>) {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if let Some(result) = worker.poll() {
                return result;
            }
            assert!(Instant::now() < deadline, "worker did not complete");
            std::thread::yield_now();
        }
    }

    #[test]
    fn blocked_backend_rejects_extra_requests_and_keeps_completion_identity() {
        let (started, observed) = mpsc::sync_channel(1);
        let (release, gate) = mpsc::sync_channel(1);
        let mut worker = ClipboardWorker::with_backend(move |text| {
            started.send(text).unwrap();
            gate.recv().unwrap();
            Ok(())
        });
        assert!(!worker.is_pending());
        let id = worker.request("first".into()).unwrap();
        assert_eq!(
            observed.recv_timeout(Duration::from_secs(2)).unwrap(),
            "first"
        );
        assert!(worker.is_pending());
        assert_eq!(
            worker.request("must not queue".into()),
            Err(CopyError::Busy)
        );
        assert!(worker.poll().is_none());
        release.send(()).unwrap();
        assert_eq!(completion(&mut worker), (id, Ok(())));
        assert!(!worker.is_pending());
        assert!(worker.poll().is_none());
    }

    #[test]
    fn failures_are_reported_and_later_requests_reuse_one_thread() {
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = calls.clone();
        let mut worker = ClipboardWorker::with_backend(move |text| {
            observed
                .lock()
                .unwrap()
                .push((std::thread::current().id(), text));
            Err(CopyError::Unavailable)
        });
        let first = worker.request("one".into()).unwrap();
        assert_eq!(
            completion(&mut worker),
            (first, Err(CopyError::Unavailable))
        );
        let second = worker.request("two".into()).unwrap();
        assert!(second > first);
        assert_eq!(
            completion(&mut worker),
            (second, Err(CopyError::Unavailable))
        );
        let calls = calls.lock().unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, calls[1].0);
        assert_eq!(calls[0].1, "one");
        assert_eq!(calls[1].1, "two");
    }

    #[test]
    fn disconnected_worker_reports_pending_failure_once_without_restart() {
        let (requests, incoming) = mpsc::sync_channel(1);
        let (outgoing, completions) = mpsc::sync_channel(1);
        drop(incoming);
        drop(outgoing);
        let mut worker = ClipboardWorker {
            backend: None,
            connection: Some(Connection {
                requests,
                completions,
            }),
            pending: Some(7),
            next_id: 7,
            unavailable: CopyError::Unavailable,
        };
        assert_eq!(worker.poll(), Some((7, Err(CopyError::Unavailable))));
        assert!(!worker.is_pending());
        assert!(worker.poll().is_none());
        assert_eq!(worker.request("later".into()), Err(CopyError::Unavailable));
    }

    #[cfg(windows)]
    #[test]
    fn native_errors_remain_typed_without_exposing_os_messages() {
        assert_eq!(
            native_error(arboard::Error::ClipboardOccupied),
            CopyError::Busy
        );
        assert_eq!(
            native_error(arboard::Error::ClipboardNotSupported),
            CopyError::Unsupported
        );
        assert_eq!(
            native_error(arboard::Error::ConversionFailure),
            CopyError::Unavailable
        );
    }

    #[test]
    fn dropping_worker_does_not_wait_for_a_blocked_os_call() {
        let (started, observed) = mpsc::sync_channel(1);
        let (release, gate) = mpsc::sync_channel(1);
        let (dropped, backend_dropped) = mpsc::sync_channel(1);
        struct DropSignal(mpsc::SyncSender<()>);
        impl Drop for DropSignal {
            fn drop(&mut self) {
                let _ = self.0.send(());
            }
        }
        let signal = DropSignal(dropped);
        let mut worker = ClipboardWorker::with_backend(move |_| {
            let _keep_alive = &signal;
            started.send(()).unwrap();
            gate.recv().unwrap();
            Ok(())
        });
        worker.request("pending".into()).unwrap();
        observed.recv_timeout(Duration::from_secs(2)).unwrap();
        let (done, finished) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            drop(worker);
            done.send(()).unwrap();
        });
        let did_drop = finished.recv_timeout(Duration::from_secs(2));
        // Always release the injected call, including a failing assertion path.
        release.send(()).unwrap();
        assert!(did_drop.is_ok(), "UI teardown waited for the clipboard");
        backend_dropped
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
    }

    #[cfg(not(windows))]
    #[test]
    fn other_platforms_report_unsupported_without_starting_a_worker() {
        let mut worker = ClipboardWorker::default();
        assert_eq!(worker.request("text".into()), Err(CopyError::Unsupported));
        assert!(!worker.is_pending());
        assert!(worker.poll().is_none());
    }
}
