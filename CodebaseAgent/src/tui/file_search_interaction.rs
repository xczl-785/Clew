//! File completion is host UI work; it never fabricates model calls or reads file bodies.
use super::*;
use codebase_agent::ToolExecutionRuntime;
use codebase_agent::file_search::{FileIndex, FileMatch, FileSearchSource};
use file_popup::FilePopupStatus;
use tokio::sync::oneshot;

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
pub(super) struct FileSearchUi {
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
    pub(super) fn new(source: Option<Source>) -> Self {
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

    async fn quiesce(&mut self) {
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

    fn service(&mut self, popup: &mut file_popup::FilePopup, allow_scan: bool) -> bool {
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
                    let _ = sender.send(index.search(&worker_query, 8));
                });
                self.matching = Some(Matching { query, receiver });
                popup.set_status(FilePopupStatus::Searching);
                changed = true;
            }
        } else if self.scan.is_none() {
            if !allow_scan || self.source.as_ref().unwrap().1.snapshot().running != 0 {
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

    fn ui(text: &str) -> TuiState {
        let mut ui = TuiState::new(super::super::tests::metadata());
        ui.delivery.steering_enabled = true;
        ui.input = text.to_owned().into();
        ui
    }

    fn select(ui: &mut TuiState, path: &str) {
        ui.sync_file_popup();
        let query = ui.file_popup.query().unwrap().to_owned();
        ui.file_popup.set_results(
            &query,
            vec![FileMatch {
                path: path.into(),
                is_directory: false,
                indices: vec![0],
            }],
            FilePopupStatus::Ready,
        );
    }

    #[test]
    fn ignored_files_toggle_discards_candidates_without_editing_or_submitting() {
        let mut ui = ui("inspect @sr");
        select(&mut ui, "src/main.rs");
        assert!(ui.file_popup.selected().is_some());
        assert!(matches!(
            ui.handle_key(KeyEvent::new(KeyCode::F(9), KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(ui.file_popup.selected().is_none());
        assert_eq!(ui.input.expanded_text(), "inspect @sr");
        assert!(ui.delivery.pending_inputs.queued().is_empty());
    }

    #[test]
    fn completion_confirms_before_submit_queue_or_steer_and_keeps_plain_text() {
        for running in [false, true] {
            let mut ui = ui("inspect @sr");
            ui.running = running;
            select(&mut ui, "src/中文 file.rs");
            assert!(matches!(
                ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                UiAction::Continue
            ));
            assert_eq!(ui.input.expanded_text(), "inspect \"src/中文 file.rs\" ");
            assert!(ui.delivery.pending_inputs.queued().is_empty());
            let action = ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
            let UiAction::Submit(text) = action else {
                panic!("expected plain submission");
            };
            assert_eq!(text, "inspect \"src/中文 file.rs\" ");
            ui.restore_submitted_draft(text);
            assert_eq!(ui.input.expanded_text(), "inspect \"src/中文 file.rs\" ");
            assert!(ui.input.skill_selections().is_empty());
        }
        let mut ui = ui("inspect @sr");
        ui.running = true;
        select(&mut ui, "src/main.rs");
        ui.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert!(ui.delivery.pending_inputs.queued().is_empty());
        ui.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(
            ui.delivery.pending_inputs.queued()[0].content(),
            "inspect src/main.rs "
        );
    }

    #[test]
    fn escape_dismisses_before_turn_cancellation_and_no_match_enter_submits() {
        let mut ui = ui("inspect @missing");
        ui.running = true;
        assert!(!ui.escape_cancels_turn());
        ui.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!ui.activity.cancellation_requested);
        assert!(ui.escape_cancels_turn());
        ui.input = "inspect @missing2".to_owned().into();
        assert!(
            matches!(ui.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)), UiAction::Submit(text) if text == "inspect @missing2")
        );
    }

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

impl TuiState {
    pub(super) fn sync_file_popup(&mut self) {
        let mut protected = self.input.mention_ranges();
        protected.extend(self.input.paste_ranges());
        self.file_popup
            .update(&self.input.text, self.input.cursor_byte, &protected);
    }

    pub(super) fn service_file_search(&mut self) -> bool {
        self.sync_file_popup();
        self.file_search
            .service(&mut self.file_popup, !self.running)
    }

    pub(super) async fn quiesce_file_search(&mut self) {
        self.file_search.quiesce().await;
    }

    pub(super) fn handle_file_popup_key(&mut self, key: KeyEvent) -> Option<UiAction> {
        if self.running && !self.delivery.steering_enabled && key.code != KeyCode::Esc {
            return None;
        }
        self.sync_file_popup();
        if !self.file_popup.is_open() {
            return None;
        }
        match key.code {
            KeyCode::Up if key.modifiers.is_empty() => self.file_popup.previous(),
            KeyCode::Down if key.modifiers.is_empty() => self.file_popup.next(),
            KeyCode::Char('p') if key.modifiers == KeyModifiers::CONTROL => {
                self.file_popup.previous()
            }
            KeyCode::Char('n') if key.modifiers == KeyModifiers::CONTROL => self.file_popup.next(),
            KeyCode::F(9) if key.modifiers.is_empty() => {
                self.file_popup.toggle_ignored();
                self.file_search
                    .service(&mut self.file_popup, !self.running);
            }
            KeyCode::Esc => self.file_popup.dismiss(),
            KeyCode::Tab | KeyCode::Enter if key.modifiers.is_empty() => {
                if let Some((range, path)) = self.file_popup.selected() {
                    self.input.insert_file_path(range, &path);
                    self.sync_file_popup();
                } else if key.code == KeyCode::Enter {
                    self.file_popup.dismiss();
                    return None;
                }
            }
            _ => return None,
        }
        Some(UiAction::Continue)
    }
}
