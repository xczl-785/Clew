//! Bounded, asynchronous native clipboard reads and plain-text writes.

use clew::user_image::{ImageError, PreparedUserImage};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CopyError {
    Busy,
    Unavailable,
    Unsupported,
    Image(ImageError),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ClipboardContent {
    Text(String),
    Image(PreparedUserImage),
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Operation {
    Write(String),
    Read,
}

type Backend = Box<dyn FnMut(Operation) -> Result<Option<ClipboardContent>, CopyError> + Send>;
type Completion = (u64, Result<Option<ClipboardContent>, CopyError>);

struct Connection {
    requests: SyncSender<(u64, Operation)>,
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
        #[cfg(any(windows, target_os = "macos"))]
        {
            let mut clipboard = None;
            Self::with_content_backend(move |operation| {
                native_operation(operation, |operation| {
                    if clipboard.is_none() {
                        clipboard = Some(arboard::Clipboard::new().map_err(native_error)?);
                    }
                    let clipboard = clipboard.as_mut().unwrap();
                    match operation {
                        Operation::Write(text) => clipboard
                            .set_text(text)
                            .map(|()| None)
                            .map_err(native_error),
                        Operation::Read => {
                            native_read_content(clipboard.get_text(), || clipboard.get_image())
                        }
                    }
                })
            })
        }
        #[cfg(not(any(windows, target_os = "macos")))]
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

#[cfg(any(windows, target_os = "macos"))]
fn native_operation(
    operation: Operation,
    access: impl FnOnce(Operation) -> Result<Option<ClipboardContent>, CopyError>,
) -> Result<Option<ClipboardContent>, CopyError> {
    // Paste support does not add a native copy action on macOS. Reject before
    // constructing a clipboard, even if an input path requests a write.
    #[cfg(target_os = "macos")]
    if matches!(&operation, Operation::Write(_)) {
        return Err(CopyError::Unsupported);
    }
    access(operation)
}

#[cfg(any(windows, target_os = "macos"))]
fn native_error(error: arboard::Error) -> CopyError {
    match error {
        arboard::Error::ClipboardOccupied => CopyError::Busy,
        arboard::Error::ClipboardNotSupported => CopyError::Unsupported,
        _ => CopyError::Unavailable,
    }
}

/// A real text payload always wins, including whitespace. Only an empty or absent
/// text format allows an image read. Transport/clipboard failures are not empties.
#[cfg(any(windows, target_os = "macos"))]
fn native_read_content(
    text: Result<String, arboard::Error>,
    read_image: impl FnOnce() -> Result<arboard::ImageData<'static>, arboard::Error>,
) -> Result<Option<ClipboardContent>, CopyError> {
    match text {
        Ok(text) if !text.is_empty() => return Ok(Some(ClipboardContent::Text(text))),
        Ok(_) | Err(arboard::Error::ContentNotAvailable) => {}
        Err(error) => return Err(native_error(error)),
    }
    match read_image() {
        Ok(image) => {
            PreparedUserImage::prepare_rgba(image.width, image.height, image.bytes.into_owned())
                .map(|prepared| Some(ClipboardContent::Image(prepared)))
                .map_err(CopyError::Image)
        }
        Err(arboard::Error::ContentNotAvailable) => Ok(None),
        Err(arboard::Error::ConversionFailure) => Err(CopyError::Image(ImageError::InvalidImage)),
        Err(error) => Err(native_error(error)),
    }
}

impl ClipboardWorker {
    #[cfg(test)]
    pub(super) fn with_backend(
        mut backend: impl FnMut(String) -> Result<(), CopyError> + Send + 'static,
    ) -> Self {
        Self::with_operations_backend(move |operation| match operation {
            Operation::Write(text) => backend(text).map(|()| None),
            Operation::Read => Err(CopyError::Unsupported),
        })
    }

    #[cfg(test)]
    pub(super) fn with_operations_backend(
        mut backend: impl FnMut(Operation) -> Result<Option<String>, CopyError> + Send + 'static,
    ) -> Self {
        Self::with_content_backend(move |operation| {
            backend(operation).map(|text| text.map(ClipboardContent::Text))
        })
    }

    #[cfg(any(test, windows, target_os = "macos"))]
    pub(super) fn with_content_backend(
        backend: impl FnMut(Operation) -> Result<Option<ClipboardContent>, CopyError> + Send + 'static,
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
                while let Ok((id, operation)) = incoming.recv() {
                    let result = backend(operation);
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
        self.request_operation(Operation::Write(text))
    }

    pub(super) fn request_read(&mut self) -> Result<u64, CopyError> {
        self.request_operation(Operation::Read)
    }

    fn request_operation(&mut self, operation: Operation) -> Result<u64, CopyError> {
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
            .try_send((id, operation))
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

    fn completion(worker: &mut ClipboardWorker) -> Completion {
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
        assert_eq!(completion(&mut worker), (id, Ok(None)));
        assert!(!worker.is_pending());
        assert!(worker.poll().is_none());
    }

    #[test]
    fn reads_and_writes_share_one_worker_and_pending_slot() {
        let (started, observed) = mpsc::sync_channel(1);
        let (release, gate) = mpsc::sync_channel(1);
        let mut stored = String::new();
        let mut worker = ClipboardWorker::with_operations_backend(move |operation| {
            started.send(std::thread::current().id()).unwrap();
            gate.recv().unwrap();
            match operation {
                Operation::Write(text) => {
                    stored = text;
                    Ok(None)
                }
                Operation::Read => Ok(Some(stored.clone())),
            }
        });
        let written = worker.request("??\nplain text".into()).unwrap();
        let thread = observed.recv_timeout(Duration::from_secs(2)).unwrap();
        assert_eq!(worker.request_read(), Err(CopyError::Busy));
        release.send(()).unwrap();
        assert_eq!(completion(&mut worker), (written, Ok(None)));
        let read = worker.request_read().unwrap();
        assert!(read > written);
        assert_eq!(
            observed.recv_timeout(Duration::from_secs(2)).unwrap(),
            thread
        );
        assert_eq!(worker.request("cannot queue".into()), Err(CopyError::Busy));
        assert_eq!(worker.request_read(), Err(CopyError::Busy));
        release.send(()).unwrap();
        assert_eq!(
            completion(&mut worker),
            (
                read,
                Ok(Some(ClipboardContent::Text("??\nplain text".into())))
            )
        );
    }

    #[test]
    fn read_failure_and_empty_text_are_distinct() {
        let mut calls = 0;
        let mut worker = ClipboardWorker::with_operations_backend(move |operation| {
            assert_eq!(operation, Operation::Read);
            calls += 1;
            if calls == 1 {
                Err(CopyError::Unavailable)
            } else {
                Ok(Some(String::new()))
            }
        });
        let first = worker.request_read().unwrap();
        assert_eq!(
            completion(&mut worker),
            (first, Err(CopyError::Unavailable))
        );
        let second = worker.request_read().unwrap();
        assert_eq!(
            completion(&mut worker),
            (second, Ok(Some(ClipboardContent::Text(String::new()))))
        );
    }

    #[test]
    fn image_backend_completes_through_the_same_pending_slot() {
        let prepared = PreparedUserImage::prepare_rgba(1, 1, vec![17, 44, 91, 128]).unwrap();
        let expected = prepared.clone();
        let mut worker = ClipboardWorker::with_content_backend(move |operation| {
            assert_eq!(operation, Operation::Read);
            Ok(Some(ClipboardContent::Image(prepared.clone())))
        });
        let id = worker.request_read().unwrap();
        assert_eq!(worker.request_read(), Err(CopyError::Busy));
        assert_eq!(
            completion(&mut worker),
            (id, Ok(Some(ClipboardContent::Image(expected))))
        );
        assert!(!worker.is_pending());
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

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn native_paste_prefers_nonempty_text_and_classifies_image_results() {
        use arboard::{Error, ImageData};
        let make_image = || ImageData {
            width: 1,
            height: 1,
            bytes: vec![17, 44, 91, 128].into(),
        };
        assert_eq!(
            native_read_content(Ok(" \n".into()), || panic!("must not read image")),
            Ok(Some(ClipboardContent::Text(" \n".into())))
        );
        for no_text in [Ok(String::new()), Err(Error::ContentNotAvailable)] {
            let Ok(Some(ClipboardContent::Image(prepared))) =
                native_read_content(no_text, || Ok(make_image()))
            else {
                panic!("image-only paste must produce a prepared image");
            };
            assert_eq!(prepared.reference().mime, "image/png");
            assert_eq!(prepared.reference().width, 1);
        }
        assert_eq!(
            native_read_content(Err(Error::ContentNotAvailable), || Err(
                Error::ContentNotAvailable
            )),
            Ok(None),
        );
        assert_eq!(
            native_read_content(Err(Error::ContentNotAvailable), || Err(
                Error::ConversionFailure
            )),
            Err(CopyError::Image(ImageError::InvalidImage)),
        );
        assert_eq!(
            native_read_content(Err(Error::ContentNotAvailable), || Ok(ImageData {
                width: 8193,
                ..make_image()
            })),
            Err(CopyError::Image(ImageError::Dimensions)),
        );
        assert_eq!(
            native_read_content(Err(Error::ClipboardOccupied), || panic!(
                "busy is not empty text"
            )),
            Err(CopyError::Busy),
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn native_mac_worker_remains_read_only() {
        assert_eq!(
            native_operation(Operation::Write("untouched clipboard".into()), |_| {
                panic!("native clipboard must not be opened for a Mac copy")
            }),
            Err(CopyError::Unsupported),
        );
        assert_eq!(native_operation(Operation::Read, |_| Ok(None)), Ok(None));
    }

    #[cfg(any(windows, target_os = "macos"))]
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

    #[cfg(not(any(windows, target_os = "macos")))]
    #[test]
    fn other_platforms_report_unsupported_without_starting_a_worker() {
        let mut worker = ClipboardWorker::default();
        assert_eq!(worker.request("text".into()), Err(CopyError::Unsupported));
        assert_eq!(worker.request_read(), Err(CopyError::Unsupported));
        assert!(!worker.is_pending());
        assert!(worker.poll().is_none());
    }
}
