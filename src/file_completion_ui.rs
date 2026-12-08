//! Shared presentation-only file completion. TUI and Desktop share one bounded
//! worker implementation; policy, I/O and admission remain owned by FileSearchSource and the tool runtime.
use codebase_agent::file_search::{FileIndex, FileMatch, FileSearchSource};
use codebase_agent::{ToolExecutionRuntime, TurnCancellation};
use std::{sync::Arc, time::Duration};
use tokio::sync::oneshot;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum FilePopupStatus {
    #[default]
    Empty,
    Searching,
    Ready,
    Limited,
    Restricted,
    Deferred,
    Failed,
}

pub(crate) trait FileResults {
    fn query(&self) -> Option<&str>;
    fn includes_ignored(&self) -> bool;
    fn rank(index: &FileIndex, query: &str) -> Vec<FileMatch> {
        index.search(query, 8)
    }
    fn set_status(&mut self, status: FilePopupStatus);
    fn set_results(&mut self, query: &str, rows: Vec<FileMatch>, status: FilePopupStatus);
}
type Source = (FileSearchSource, ToolExecutionRuntime);
const SEARCH_OWNER: &str = "file-completion";
enum ScanFailure {
    Busy,
    Failed,
}
type ScanResult = Result<FileIndex, ScanFailure>;

struct Scan {
    cancellation: TurnCancellation,
    receiver: oneshot::Receiver<ScanResult>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

struct Matching {
    query: String,
    receiver: oneshot::Receiver<Vec<FileMatch>>,
}

#[derive(Default)]
pub(crate) struct FileSearchUi {
    source: Option<Source>,
    index: Option<Arc<FileIndex>>,
    scan: Option<Scan>,
    matching: Option<Matching>,
    query: Option<String>,
    matched: Option<String>,
    failed: bool,
    include_ignored: bool,
}

impl FileSearchUi {
    pub(crate) fn new(source: Option<Source>) -> Self {
        Self {
            source,
            ..Self::default()
        }
    }

    fn exclusive(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|(_, runtime)| runtime.has_exclusive_work())
    }

    pub(crate) async fn quiesce(&mut self) {
        if let Some(mut scan) = self.scan.take() {
            scan.cancellation.cancel();
            let _ = (&mut scan.receiver).await;
        }
        if let Some((_, runtime)) = &self.source {
            while runtime.has_running_thread(SEARCH_OWNER) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    pub(crate) fn service<T: FileResults>(&mut self, popup: &mut T, allow_scan: bool) -> bool {
        let query = popup.query().map(str::to_owned);
        let mode_changed = popup.includes_ignored() != self.include_ignored;
        let mut changed = query != self.query || mode_changed;
        if mode_changed {
            if let Some(scan) = &self.scan {
                scan.cancellation.cancel();
            }
            self.include_ignored = popup.includes_ignored();
            self.index = None;
            self.matching = None;
        }
        if changed {
            if query.is_none() {
                if let Some(scan) = &self.scan {
                    scan.cancellation.cancel();
                }
                self.matching = None;
            } else if self.query.is_none() && allow_scan && !self.exclusive() {
                // A fresh completion refreshes the filesystem. Cached paths remain
                // usable during Exclusive work without starting filesystem reads.
                self.index = None;
            }
            self.query = query;
            self.matched = None;
            self.failed = false;
        }
        let Some(query) = self.query.clone() else {
            return changed;
        };
        if query.chars().count() > codebase_agent::file_search::MAXIMUM_QUERY_CHARACTERS {
            popup.set_status(FilePopupStatus::Limited);
            return changed;
        }
        if self.source.is_none() {
            popup.set_status(FilePopupStatus::Restricted);
            return changed;
        }
        if let Some(scan) = &mut self.scan {
            match scan.receiver.try_recv() {
                Ok(_) | Err(oneshot::error::TryRecvError::Closed)
                    if scan.cancellation.is_cancelled() =>
                {
                    self.scan = None;
                    changed = true;
                }
                Ok(Ok(index)) => {
                    self.index = Some(Arc::new(index));
                    self.scan = None;
                    changed = true;
                }
                Ok(Err(ScanFailure::Busy)) => {
                    self.scan = None;
                    changed = true;
                }
                Ok(Err(ScanFailure::Failed)) | Err(oneshot::error::TryRecvError::Closed) => {
                    self.scan = None;
                    self.failed = true;
                    changed = true;
                }
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
        }
        if let Some(matching) = &mut self.matching {
            match matching.receiver.try_recv() {
                Ok(rows) => {
                    if matching.query == query {
                        let index = self.index.as_ref().expect("matching owns an index");
                        let status = if index.truncated
                            || index.ignore_rules_incomplete
                            || index.skipped_entries > 0
                        {
                            FilePopupStatus::Limited
                        } else {
                            FilePopupStatus::Ready
                        };
                        popup.set_results(&query, rows, status);
                        self.matched = Some(query.clone());
                        changed = true;
                    }
                    self.matching = None;
                }
                Err(oneshot::error::TryRecvError::Closed) => {
                    self.matching = None;
                    self.failed = true;
                    changed = true;
                }
                Err(oneshot::error::TryRecvError::Empty) => {}
            }
        }
        if self.failed {
            popup.set_status(FilePopupStatus::Failed);
        } else if let Some(index) = &self.index {
            if self.matching.is_none() && self.matched.as_deref() != Some(&query) {
                let index = index.clone();
                let worker_query = query.clone();
                let (sender, receiver) = oneshot::channel();
                tokio::task::spawn_blocking(move || {
                    let _ = sender.send(T::rank(&index, &worker_query));
                });
                self.matching = Some(Matching { query, receiver });
                popup.set_status(FilePopupStatus::Searching);
                changed = true;
            }
        } else if self.scan.is_none() {
            if !allow_scan || self.source.as_ref().unwrap().1.snapshot().admitted != 0 {
                popup.set_status(FilePopupStatus::Deferred);
            } else {
                let (source, runtime) = self.source.as_ref().unwrap().clone();
                let include_ignored = self.include_ignored;
                let cancellation = TurnCancellation::new();
                let worker_cancellation = cancellation.clone();
                let (sender, receiver) = oneshot::channel();
                tokio::spawn(async move {
                    let result = runtime
                        .run_host_job(SEARCH_OWNER, &worker_cancellation, move |token| {
                            source.scan_with_ignored(token, include_ignored)
                        })
                        .await;
                    let result = match result {
                        Ok(Ok(index)) => Ok(index),
                        Err(error) => {
                            let code =
                                serde_json::from_str::<serde_json::Value>(error.content()).ok();
                            match code
                                .as_ref()
                                .and_then(|value| value["error"]["code"].as_str())
                            {
                                Some("ToolExecutionConflict" | "ToolExecutionCapacityExceeded") => {
                                    Err(ScanFailure::Busy)
                                }
                                _ => Err(ScanFailure::Failed),
                            }
                        }
                        _ => Err(ScanFailure::Failed),
                    };
                    let _ = sender.send(result);
                });
                self.scan = Some(Scan {
                    cancellation,
                    receiver,
                });
                popup.set_status(FilePopupStatus::Searching);
                changed = true;
            }
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::file_popup;
    use std::{path::PathBuf, time::Instant};
    struct Fixture(PathBuf);
    impl Fixture {
        fn new() -> Self {
            let path = std::env::temp_dir().join(crate::new_runtime_id("file-ui"));
            std::fs::create_dir_all(path.join("src")).unwrap();
            std::fs::write(path.join("src/main.rs"), "body not loaded").unwrap();
            Self(path)
        }
        fn source(&self) -> FileSearchSource {
            let binding = codebase_agent::RepositoryBinding::new(&self.0).unwrap();
            let permissions = codebase_agent::permissions::PermissionSettings::default()
                .resolve(binding.root(), &[])
                .unwrap();
            FileSearchSource::new(binding, permissions).unwrap()
        }
    }
    impl Drop for Fixture {
        fn drop(&mut self) {
            std::fs::remove_dir_all(&self.0).unwrap();
        }
    }

    #[tokio::test]
    async fn supervised_scan_matches_latest_query_and_running_turn_uses_cache() {
        let fixture = Fixture::new();
        let runtime = ToolExecutionRuntime::new(1);
        let mut search = FileSearchUi::new(Some((fixture.source(), runtime.clone())));
        let mut popup = file_popup::FilePopup::default();
        popup.update("@sr", 3, &[]);
        search.service(&mut popup, true);
        popup.update("@main", 5, &[]);
        assert!(popup.selected().is_none());
        tokio::time::timeout(Duration::from_secs(5), async {
            while popup.selected().is_none() {
                search.service(&mut popup, true);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(popup.selected().unwrap().1, "src/main.rs");
        search.quiesce().await;
        popup.update("", 0, &[]);
        search.service(&mut popup, false);
        std::fs::remove_file(fixture.0.join("src/main.rs")).unwrap();
        popup.update("@main", 5, &[]);
        tokio::time::timeout(Duration::from_secs(5), async {
            while popup.selected().is_none() {
                search.service(&mut popup, false);
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(popup.selected().unwrap().1, "src/main.rs");
        assert!(!runtime.has_running_thread(SEARCH_OWNER));
        // A new view/permission snapshot starts without the old workspace cache.
        let mut replaced = FileSearchUi::new(None);
        replaced.service(&mut popup, true);
        assert!(popup.selected().is_none());
    }

    #[tokio::test]
    async fn mode_toggle_rebuilds_index_and_reopening_does_not_reuse_included_paths() {
        let fixture = Fixture::new();
        std::fs::create_dir_all(fixture.0.join("build")).unwrap();
        std::fs::write(fixture.0.join(".gitignore"), "build/\n").unwrap();
        std::fs::write(fixture.0.join("build/error.log"), "not loaded").unwrap();
        let runtime = ToolExecutionRuntime::new(1);
        let mut search = FileSearchUi::new(Some((fixture.source(), runtime.clone())));
        let mut popup = file_popup::FilePopup::default();
        popup.update("@error", 6, &[]);
        async fn finish(search: &mut FileSearchUi, popup: &mut file_popup::FilePopup) {
            tokio::time::timeout(Duration::from_secs(5), async {
                while search.matched.as_deref() != popup.query() {
                    search.service(popup, true);
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            })
            .await
            .unwrap();
        }
        finish(&mut search, &mut popup).await;
        assert!(popup.selected().is_none());
        popup.toggle_ignored();
        search.service(&mut popup, false);
        assert!(search.scan.is_none());
        assert!(search.index.is_none());
        assert!(!runtime.has_running_thread(SEARCH_OWNER));
        finish(&mut search, &mut popup).await;
        assert_eq!(popup.selected().unwrap().1, "build/error.log");
        popup.dismiss();
        search.service(&mut popup, true);
        popup.update("", 0, &[]);
        popup.update("@error", 6, &[]);
        finish(&mut search, &mut popup).await;
        assert!(!popup.includes_ignored());
        assert!(popup.selected().is_none());
        search.quiesce().await;
    }

    #[tokio::test]
    async fn mode_toggle_rejects_old_scan_and_matching_results_for_the_same_query() {
        let fixture = Fixture::new();
        let runtime = ToolExecutionRuntime::new(1);
        let mut search = FileSearchUi::new(Some((fixture.source(), runtime)));
        let mut popup = file_popup::FilePopup::default();
        popup.update("@main", 5, &[]);
        search.query = Some("main".into());
        let (scan_sender, scan_receiver) = oneshot::channel();
        let cancellation = TurnCancellation::new();
        search.scan = Some(Scan {
            cancellation: cancellation.clone(),
            receiver: scan_receiver,
        });
        let (matching_sender, matching_receiver) = oneshot::channel();
        search.matching = Some(Matching {
            query: "main".into(),
            receiver: matching_receiver,
        });
        popup.toggle_ignored();
        search.service(&mut popup, false);
        assert!(cancellation.is_cancelled());
        assert!(
            matching_sender
                .send(vec![FileMatch {
                    path: "old.rs".into(),
                    is_directory: false,
                    indices: vec![]
                }])
                .is_err()
        );
        scan_sender
            .send(Ok(fixture.source().scan(&TurnCancellation::new()).unwrap()))
            .ok()
            .unwrap();
        search.service(&mut popup, false);
        assert!(search.index.is_none());
        assert!(search.scan.is_none());
        assert!(popup.selected().is_none());
    }

    #[tokio::test]
    async fn running_turn_defers_new_scan_and_quiesce_waits_for_real_worker_exit() {
        let fixture = Fixture::new();
        let runtime = ToolExecutionRuntime::new(1);
        let mut search = FileSearchUi::new(Some((fixture.source(), runtime.clone())));
        let mut popup = file_popup::FilePopup::default();
        popup.update("@main", 5, &[]);
        search.service(&mut popup, false);
        assert!(search.scan.is_none());
        let cancellation = TurnCancellation::new();
        let worker_token = cancellation.clone();
        let worker_runtime = runtime.clone();
        let (entered, entered_rx) = oneshot::channel();
        let (sender, receiver) = oneshot::channel();
        tokio::spawn(async move {
            let _ = worker_runtime
                .run_host_job(SEARCH_OWNER, &worker_token, move |token| {
                    entered.send(()).unwrap();
                    while !token.is_cancelled() {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    std::thread::sleep(Duration::from_millis(40));
                })
                .await;
            let _ = sender.send(Err(ScanFailure::Failed));
        });
        entered_rx.await.unwrap();
        search.scan = Some(Scan {
            cancellation,
            receiver,
        });
        let started = Instant::now();
        search.quiesce().await;
        assert!(started.elapsed() >= Duration::from_millis(35));
        assert!(!runtime.has_running_thread(SEARCH_OWNER));
    }
}
