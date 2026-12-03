//! One-shot failures below the real BufWriter. All successful I/O uses a real file.
use std::cell::Cell;
use std::fs::File;
use std::io::{self, Write};

#[derive(Clone, Copy, Debug)]
pub(crate) enum IoFault {
    WriteAfterBytes(usize),
    Flush,
    Sync,
}

#[derive(Debug)]
pub(super) struct FaultFile {
    file: File,
    fault: Cell<Option<IoFault>>,
}

impl FaultFile {
    pub(super) fn new(file: File) -> Self {
        Self {
            file,
            fault: Cell::new(None),
        }
    }

    pub(super) fn inject(&self, fault: IoFault) {
        self.fault.set(Some(fault));
    }

    pub(super) fn sync_data(&self) -> io::Result<()> {
        if matches!(self.fault.get(), Some(IoFault::Sync)) {
            self.fault.set(None);
            return Err(io::Error::other("injected sync failure"));
        }
        self.file.sync_data()
    }
}

impl Write for FaultFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if let Some(IoFault::WriteAfterBytes(remaining)) = self.fault.get() {
            if remaining == 0 {
                self.fault.set(None);
                return Err(io::Error::other("injected write failure"));
            }
            let written = self.file.write(&bytes[..bytes.len().min(remaining)])?;
            self.fault
                .set(Some(IoFault::WriteAfterBytes(remaining - written)));
            return Ok(written);
        }
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        if matches!(self.fault.get(), Some(IoFault::Flush)) {
            self.fault.set(None);
            return Err(io::Error::other("injected flush failure"));
        }
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::RepositoryBinding;
    use crate::thread_store::{JsonlThreadStore, ThreadEvent, ThreadStoreError};
    use std::fs;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            static NEXT: AtomicU64 = AtomicU64::new(0);
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let root = std::env::temp_dir().join(format!(
                "thread-io-fault-{}-{stamp}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(root.join("repo")).unwrap();
            Self(root)
        }
        fn store(&self) -> JsonlThreadStore {
            let repo = RepositoryBinding::new(self.0.join("repo")).unwrap();
            let mut store =
                JsonlThreadStore::create(self.0.join("thread.jsonl"), "fault-thread", &repo)
                    .unwrap();
            store
                .append(
                    "session",
                    1,
                    None,
                    ThreadEvent::TurnStarted {
                        task_kind: crate::TaskKind::Regular,
                        sampled_model_context: None,
                    },
                )
                .unwrap();
            store
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn user(content: String) -> ThreadEvent {
        ThreadEvent::UserMessageSubmitted {
            input_id: "input".to_owned(),
            content,
        }
    }

    #[test]
    fn partial_write_failure_does_not_retry_buffered_bytes_on_drop() {
        let fixture = Fixture::new();
        let mut store = fixture.store();
        let path = store.path().to_path_buf();
        let prefix = fs::read(&path).unwrap();
        store.inject_io_failure(0, IoFault::WriteAfterBytes(23));
        assert_eq!(
            store.append("session", 1, None, user("question".to_owned())),
            Err(ThreadStoreError::Io(io::ErrorKind::Other))
        );
        let failed_bytes = fs::read(&path).unwrap();
        assert_eq!(failed_bytes.len(), prefix.len() + 23);
        drop(store);
        assert_eq!(
            fs::read(&path).unwrap(),
            failed_bytes,
            "dropping a failed writer must not retry the buffered suffix"
        );
    }

    #[test]
    fn partial_write_during_serialization_remains_an_io_error() {
        let fixture = Fixture::new();
        let mut store = fixture.store();
        store.inject_io_failure(0, IoFault::WriteAfterBytes(23));
        assert_eq!(
            store.append("session", 1, None, user("x".repeat(32 * 1024))),
            Err(ThreadStoreError::Io(io::ErrorKind::Other))
        );
    }

    #[test]
    fn failed_writer_rejects_later_appends_without_changing_disk() {
        for fault in [IoFault::WriteAfterBytes(23), IoFault::Flush, IoFault::Sync] {
            let fixture = Fixture::new();
            let mut store = fixture.store();
            let path = store.path().to_path_buf();
            store.inject_io_failure(0, fault);
            assert!(
                store
                    .append("session", 1, None, user("question".to_owned()))
                    .is_err()
            );
            let failed_bytes = fs::read(&path).unwrap();
            assert!(
                store
                    .append("session", 1, None, ThreadEvent::TurnCancelled)
                    .is_err(),
                "{fault:?}"
            );
            assert_eq!(fs::read(&path).unwrap(), failed_bytes, "{fault:?}");
        }
    }
}
