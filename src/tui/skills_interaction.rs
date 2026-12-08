//! Local discovery controls. Selection is an input intent, never proof of a body read.
use super::*;
use codebase_agent::ToolExecutionRuntime;
use codebase_agent::skills::{SkillError, SkillRefreshOutcome, SkillSelection};
use std::{future::Future, pin::Pin};

type RefreshFuture = Pin<Box<dyn Future<Output = Result<SkillRefreshOutcome, SkillError>> + Send>>;

struct RefreshJob {
    cancellation: TurnCancellation,
    future: RefreshFuture,
    revision: u64,
    manual: bool,
}

impl Drop for RefreshJob {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

#[derive(Default)]
pub(super) struct SkillsRefreshUi {
    runtime: Option<ToolExecutionRuntime>,
    job: Option<RefreshJob>,
    force_requested: bool,
    attempted_revision: Option<u64>,
    catalog_revision: Option<u64>,
    view_ready: bool,
    view_unverified: bool,
}

enum SkillsCommandFailure {
    Validation(Text),
    Operation(Text),
}
impl From<Text> for SkillsCommandFailure {
    fn from(text: Text) -> Self {
        Self::Validation(text)
    }
}

impl TuiState {
    pub(super) fn bind_skill_refresh(&mut self, runtime: ToolExecutionRuntime) {
        // Reconstructed Sessions must never receive feedback from an old owner.
        self.skill_refresh = SkillsRefreshUi {
            runtime: Some(runtime),
            ..SkillsRefreshUi::default()
        };
    }

    pub(super) fn cancel_skill_refresh(&mut self) {
        if let Some(job) = self.skill_refresh.job.take() {
            self.skill_refresh.force_requested |= job.manual;
        }
    }

    pub(super) fn skill_initialization_pending(&self) -> bool {
        // A blank-page submission is checked again against the newly constructed
        // Agent's own Session. Keep automatic delivery queued until its first scan
        // completes; an incomplete/failed scan still reaches normal preflight.
        self.skill_refresh.job.is_some()
            && self
                .skills
                .as_ref()
                .is_some_and(|session| session.catalog().is_none())
    }

    fn skill_refresh_feedback(&mut self, text: Text, error: bool) {
        if self.skill_management_open {
            self.skill_management_feedback = Some(text);
        } else {
            self.notify_local(if error {
                LocalNotice::UrgentError(text)
            } else {
                LocalNotice::Notice(text)
            });
        }
    }

    pub(super) fn service_skill_refresh(&mut self) -> bool {
        let Some(session) = self.skills.clone() else {
            return false;
        };
        let Some(runtime) = self.skill_refresh.runtime.clone() else {
            return false;
        };
        let mut changed = false;
        if self.running {
            // Agent owns refresh admission at active Step boundaries. The runtime
            // continues supervising any cancelled worker until its actual exit.
            self.cancel_skill_refresh();
        } else if let Some(job) = &mut self.skill_refresh.job {
            if let Some(result) = job.future.as_mut().now_or_never() {
                let job = self.skill_refresh.job.take().unwrap();
                self.skill_refresh.attempted_revision = Some(job.revision);
                match result {
                    Ok(SkillRefreshOutcome::Installed | SkillRefreshOutcome::Unchanged) => {
                        if job.manual {
                            self.skill_refresh_feedback(messages::skills_refreshed().into(), false);
                        }
                    }
                    Ok(SkillRefreshOutcome::Incomplete) => {
                        self.skill_refresh.attempted_revision = Some(session.discovery_revision());
                        if job.manual || self.skill_management_open {
                            self.skill_refresh_feedback(
                                messages::skills_refresh_incomplete().into(),
                                false,
                            );
                        }
                    }
                    Ok(SkillRefreshOutcome::Deferred | SkillRefreshOutcome::Superseded) => {
                        self.skill_refresh.attempted_revision = None;
                        self.skill_refresh.force_requested |= job.manual;
                    }
                    Err(error) => {
                        self.skill_refresh.attempted_revision = Some(session.discovery_revision());
                        self.skill_refresh_feedback(
                            messages::skills_refresh_failed(error.to_string()).into(),
                            true,
                        );
                    }
                }
                changed = true;
            }
        }

        let catalog_revision = session.catalog_revision();
        if self.skill_refresh.catalog_revision != Some(catalog_revision) {
            self.skill_refresh.catalog_revision = Some(catalog_revision);
            if self.skill_management_open {
                if let Some(catalog) = session.display_catalog() {
                    self.skill_list = catalog.entries().to_vec();
                    self.skill_management_selection = self
                        .skill_management_selection
                        .min(self.skill_list.len().saturating_sub(1));
                }
            }
            self.sync_skill_popup();
            if self.skill_refresh.view_unverified {
                self.skill_refresh.attempted_revision = Some(session.discovery_revision());
                if std::mem::take(&mut self.skill_refresh.force_requested) {
                    self.skill_refresh_feedback(
                        messages::skills_refresh_incomplete().into(),
                        false,
                    );
                }
            }
            changed = true;
        }

        if self.skill_refresh.force_requested && !session.needs_refresh() {
            // An active Agent may have accepted the explicitly requested refresh.
            self.skill_refresh.force_requested = false;
            self.skill_refresh_feedback(messages::skills_refreshed().into(), false);
            changed = true;
        }
        let revision = session.discovery_revision();
        if !self.running
            && self.skill_refresh.job.is_none()
            && session.needs_refresh()
            && self.skill_refresh.attempted_revision != Some(revision)
            && runtime.snapshot().admitted == 0
        {
            let manual = std::mem::take(&mut self.skill_refresh.force_requested);
            let cancellation = TurnCancellation::new();
            let worker_cancellation = cancellation.clone();
            self.skill_refresh.job = Some(RefreshJob {
                cancellation,
                future: Box::pin(async move {
                    session
                        .refresh(&runtime, "skills-ui", &worker_cancellation, manual)
                        .await
                }),
                revision,
                manual,
            });
            if manual {
                self.skill_refresh_feedback(messages::skills_refreshing().into(), false);
            }
            changed = true;
        }
        changed
    }

    pub(super) fn sync_skill_popup(&mut self) {
        let catalog = self
            .skills
            .as_ref()
            .and_then(|session| session.display_catalog());
        self.skill_refresh.view_ready = catalog.is_some();
        self.skill_refresh.view_unverified = self
            .skills
            .as_ref()
            .and_then(|session| session.catalog())
            .is_some_and(|catalog| !catalog.is_complete());
        let entries = catalog
            .map(|catalog| catalog.entries().to_vec())
            .unwrap_or_default();
        let mut protected_ranges = self.input.mention_ranges();
        protected_ranges.extend(self.input.paste_ranges());
        self.skill_popup.update(
            &self.input.text,
            self.input.cursor_byte,
            &protected_ranges,
            entries,
        );
    }

    pub(super) fn skill_popup_title_text(&self) -> Text {
        if self.skill_refresh.view_unverified {
            messages::skills_popup_unverified().into()
        } else {
            messages::skills_popup_title().into()
        }
    }

    pub(super) fn skill_popup_empty_text(&self) -> Text {
        if !self.skill_refresh.view_ready {
            messages::skills_not_ready().into()
        } else {
            messages::skills_popup_empty().into()
        }
    }

    pub(super) fn handle_skill_popup_key(&mut self, key: KeyEvent) -> Option<UiAction> {
        if self.skill_management_open {
            let count = self.skill_list.len();
            return match key.code {
                KeyCode::Esc => {
                    self.skill_management_open = false;
                    Some(UiAction::Continue)
                }
                KeyCode::Up => {
                    self.skill_management_selection = self
                        .skill_management_selection
                        .checked_sub(1)
                        .unwrap_or(count.saturating_sub(1));
                    Some(UiAction::Continue)
                }
                KeyCode::Down => {
                    self.skill_management_selection =
                        (self.skill_management_selection + 1) % count.max(1);
                    Some(UiAction::Continue)
                }
                KeyCode::Enter if count > 0 => Some(UiAction::Skills(format!(
                    "/skills choose {}",
                    self.skill_management_selection + 1
                ))),
                KeyCode::Char(' ') if count > 0 => {
                    let enabled = self.skill_list[self.skill_management_selection].enabled;
                    Some(UiAction::Skills(format!(
                        "/skills {} {}",
                        if enabled { "disable" } else { "enable" },
                        self.skill_management_selection + 1
                    )))
                }
                KeyCode::Char('r' | 'R') => Some(UiAction::Skills("/skills refresh".into())),
                _ => Some(UiAction::Continue),
            };
        }
        if self.running && !self.delivery.steering_enabled && key.code != KeyCode::Esc {
            return None;
        }
        self.sync_skill_popup();
        if !self.skill_popup.is_open() {
            return None;
        }
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('g') {
            return Some(UiAction::Skills("/skills manage".into()));
        }
        match key.code {
            KeyCode::Up if key.modifiers.is_empty() => self.skill_popup.previous(),
            KeyCode::Down if key.modifiers.is_empty() => self.skill_popup.next(),
            KeyCode::Char('p') if key.modifiers == KeyModifiers::CONTROL => {
                self.skill_popup.previous()
            }
            KeyCode::Char('n') if key.modifiers == KeyModifiers::CONTROL => self.skill_popup.next(),
            KeyCode::Esc => self.skill_popup.dismiss(),
            KeyCode::Tab | KeyCode::Enter if key.modifiers.is_empty() => {
                if let Some((range, selection)) = self.skill_popup.selected() {
                    self.input.insert_skill(range, selection);
                    self.input.insert(" ");
                    self.sync_skill_popup();
                }
            }
            _ => return None,
        }
        Some(UiAction::Continue)
    }

    pub(super) fn preflight_skills(
        &self,
        content: &str,
        attached: &[SkillSelection],
    ) -> Result<Vec<SkillSelection>, Text> {
        let Some(session) = &self.skills else {
            return Ok(attached.to_vec());
        };
        let mut choices = attached.to_vec();
        choices.extend(self.input.skill_selections());
        choices.extend(self.submitted_skill_choices.clone());
        session
            .select_input(content, &choices)
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }

    pub(super) fn skills_command(&mut self, command: &str, managed: Option<&ManagedTuiContext>) {
        self.finish_paste_burst();
        self.skill_management_feedback = None;
        let result = self.apply_skills_command(command, managed);
        match result {
            Ok(text) => {
                if command == "/skills refresh" && self.skill_management_open {
                    self.skill_management_feedback = Some(text);
                } else if command != "/skills" && command != "/skills manage" {
                    self.notify_local(LocalNotice::Notice(text));
                }
            }
            Err(SkillsCommandFailure::Operation(error)) if !self.skill_management_open => {
                self.notify_local(LocalNotice::UrgentError(error));
            }
            Err(
                SkillsCommandFailure::Validation(error) | SkillsCommandFailure::Operation(error),
            ) if self.skill_management_open => {
                self.skill_management_feedback = Some(error);
            }
            Err(
                SkillsCommandFailure::Validation(error) | SkillsCommandFailure::Operation(error),
            ) => {
                if self.input.text.is_empty() {
                    self.input = command.to_owned().into();
                }
                self.report_input_feedback(ComposerFeedback::Submission(error));
            }
        }
    }

    fn apply_skills_command(
        &mut self,
        command: &str,
        managed: Option<&ManagedTuiContext>,
    ) -> Result<Text, SkillsCommandFailure> {
        let session = self
            .skills
            .clone()
            .ok_or_else(|| Text::from(messages::skills_start_first()))?;
        let tokens: Vec<_> = command.split_whitespace().collect();
        if tokens == ["/skills", "refresh"] {
            session.request_refresh();
            self.skill_refresh.force_requested = true;
            self.skill_refresh.attempted_revision = None;
            return Ok(messages::skills_refresh().into());
        }
        if tokens == ["/skills", "clear"] {
            self.input.clear_skill_mentions();
            self.clear_submitted_draft();
            return Ok(messages::skills_cleared().into());
        }
        let catalog = session
            .display_catalog()
            .ok_or_else(|| Text::from(messages::skills_not_ready()))?;
        if tokens == ["/skills", "manage"] {
            self.skill_list = catalog.entries().to_vec();
            self.skill_management_selection = 0;
            self.skill_management_open = true;
            return Ok(messages::skills_help().into());
        }
        if tokens.len() == 1 {
            self.skill_list = catalog.entries().to_vec();
            self.input.insert("$");
            self.sync_skill_popup();
            return Ok(messages::skills_help().into());
        }
        if tokens.len() != 3 {
            return Err(SkillsCommandFailure::Validation(
                messages::skills_help().into(),
            ));
        }
        let entry = tokens[2]
            .parse::<usize>()
            .ok()
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| self.skill_list.get(index))
            .ok_or_else(|| Text::from(messages::skills_help()))?;
        let identity = entry.package.id().path().to_owned();
        match tokens[1] {
            "choose" => {
                let selection = SkillSelection::from_entry(entry);
                session
                    .validate_selections(std::slice::from_ref(&selection))
                    .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
                let name = entry.package.name().to_owned();
                let cursor = self.input.cursor_byte;
                let mut protected_ranges = self.input.mention_ranges();
                protected_ranges.extend(self.input.paste_ranges());
                let range = super::skill_popup::completion_token(
                    &self.input.text,
                    cursor,
                    &protected_ranges,
                )
                .map(|token| token.range)
                .unwrap_or(cursor..cursor);
                self.input.insert_skill(range, selection);
                self.input.insert(" ");
                self.skill_management_open = false;
                Ok(messages::skills_chosen(name).into())
            }
            "enable" | "disable" => {
                let enabled = tokens[1] == "enable";
                let controller = managed
                    .and_then(|context| context.model_management.as_ref())
                    .ok_or_else(|| {
                        SkillsCommandFailure::Operation(
                            messages::skills_config_unavailable().into(),
                        )
                    })?;
                controller
                    .lock()
                    .unwrap()
                    .set_skill_enabled(identity.clone(), enabled)
                    .map_err(SkillsCommandFailure::Operation)?;
                session.set_enabled(identity.clone(), enabled);
                for entry in &mut self.skill_list {
                    if entry.package.id().path() == identity {
                        entry.enabled = enabled;
                    }
                }
                Ok(messages::skills_policy_saved().into())
            }
            _ => Err(SkillsCommandFailure::Validation(
                messages::skills_help().into(),
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebase_agent::skills::SkillsSession;

    fn composer_fixture() -> (TuiState, std::path::PathBuf) {
        let root = std::env::temp_dir().join(crate::new_runtime_id("skill-composer"));
        std::fs::create_dir_all(root.join("method")).unwrap();
        std::fs::write(
            root.join("method/SKILL.md"),
            "---\nname: method\ndescription: Review a method\n---\nUse evidence.",
        )
        .unwrap();
        let session = SkillsSession::new(
            vec![codebase_agent::skills::SkillRoot {
                path: root.clone(),
                source: codebase_agent::skills::SkillSource::Extra,
            }],
            vec![],
            Default::default(),
        )
        .unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills = Some(session);
        (state, root)
    }

    #[test]
    fn uppercase_skill_is_selected_by_tab_with_its_canonical_name_and_identity() {
        let (mut state, root) = composer_fixture();
        state.input.insert("$HOME");
        assert!(
            state
                .handle_skill_popup_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE))
                .is_none()
        );
        assert_eq!(state.input.text, "$HOME");
        for query in ["$MeTh", "$MTD", "$METHOD"] {
            state.input = query.to_owned().into();
            assert!(
                matches!(
                    state.handle_skill_popup_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
                    Some(UiAction::Continue)
                ),
                "{query}"
            );
            assert_eq!(state.input.expanded_text(), "$method ");
            let choices = state.input.skill_selections();
            assert_eq!(choices.len(), 1);
            assert_eq!(choices[0].name, "method");
            assert_eq!(
                choices[0].id,
                root.join("method/SKILL.md").canonicalize().unwrap()
            );
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn fresh_session_keeps_automatic_submission_queued_until_catalog_is_ready() {
        let (mut state, root) = composer_fixture();
        let old = state.skills.as_ref().unwrap();
        state.skills = Some(SkillsSession::new(old.roots(), vec![], Default::default()).unwrap());
        state.bind_skill_refresh(codebase_agent::ToolExecutionRuntime::new(1));
        state.delivery.steering_enabled = true;
        state.delivery.queue_ready = true;
        let input = state
            .delivery
            .pending_inputs
            .create("$method".to_owned())
            .unwrap();
        state.delivery.scheduled_starts.push_back(input);
        state.service_skill_refresh();
        assert!(
            state.next_queued_start().is_none(),
            "fresh Agent must scan before repeating the blank-page preflight"
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.skill_refresh.job.is_some() {
                state.service_skill_refresh();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        let input = state.next_queued_start().expect("accepted input retained");
        assert_eq!(
            state.preflight_skills(input.content(), &[]).unwrap().len(),
            1
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn incomplete_first_scan_releases_delivery_and_preserves_the_preflight_error() {
        let root = std::env::temp_dir().join(crate::new_runtime_id("missing-skill-root"));
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills = Some(
            SkillsSession::new(
                vec![codebase_agent::skills::SkillRoot {
                    path: root,
                    source: codebase_agent::skills::SkillSource::Extra,
                }],
                vec![],
                Default::default(),
            )
            .unwrap(),
        );
        state.bind_skill_refresh(codebase_agent::ToolExecutionRuntime::new(1));
        state.service_skill_refresh();
        assert!(state.skill_initialization_pending());
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.skill_refresh.job.is_some() {
                state.service_skill_refresh();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert!(!state.skill_initialization_pending());
        assert_eq!(
            state
                .skills
                .as_ref()
                .unwrap()
                .select_input("$method", &[])
                .unwrap_err(),
            SkillError::IncompleteCatalog
        );
    }

    #[tokio::test]
    async fn refresh_polls_in_background_and_only_announces_an_accepted_result() {
        let (mut state, root) = composer_fixture();
        state.locale = LocaleSnapshot::new("en").unwrap();
        state.bind_skill_refresh(codebase_agent::ToolExecutionRuntime::new(1));
        state.skills_command("/skills manage", None);
        std::fs::create_dir_all(root.join("new")).unwrap();
        std::fs::write(
            root.join("new/SKILL.md"),
            "---\nname: added\ndescription: Added method\n---\nbody",
        )
        .unwrap();
        state.skills_command("/skills refresh", None);
        assert!(state.skill_refresh.force_requested);
        assert!(state.service_skill_refresh());
        assert!(state.skill_refresh.job.is_some());
        assert!(
            !state.skill_initialization_pending(),
            "an existing catalog remains usable during refresh"
        );
        state.input.insert("draft remains editable");
        assert_eq!(state.input.text, "draft remains editable");
        assert!(
            !state
                .locale
                .text(state.skill_management_feedback.as_ref().unwrap())
                .contains("completed")
        );
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.skill_refresh.job.is_some() {
                state.service_skill_refresh();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert_eq!(state.skill_list.len(), 2);
        assert!(
            state
                .locale
                .text(state.skill_management_feedback.as_ref().unwrap())
                .contains("completed")
        );
        for _ in 0..3 {
            assert!(!state.service_skill_refresh());
            assert!(state.skill_refresh.job.is_none());
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn running_turn_queues_refresh_without_starting_a_ui_scan() {
        let (mut state, root) = composer_fixture();
        let runtime = codebase_agent::ToolExecutionRuntime::new(1);
        state.bind_skill_refresh(runtime.clone());
        state.running = true;
        state.skills_command("/skills refresh", None);
        for _ in 0..3 {
            state.service_skill_refresh();
            assert!(state.skill_refresh.job.is_none());
        }
        let session = state.skills.as_ref().unwrap().clone();
        session
            .refresh(&runtime, "agent-test", &TurnCancellation::new(), false)
            .await
            .unwrap();
        state.service_skill_refresh();
        assert!(!state.skill_refresh.force_requested);
        assert!(state.skill_refresh.job.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn occupied_runtime_keeps_one_queued_refresh_without_repeated_attempts() {
        let (mut state, root) = composer_fixture();
        let runtime = codebase_agent::ToolExecutionRuntime::new(1);
        let worker_runtime = runtime.clone();
        let (entered, ready) = tokio::sync::oneshot::channel();
        let (release, wait) = std::sync::mpsc::channel();
        let worker = tokio::spawn(async move {
            worker_runtime
                .run_host_job("busy-test", &TurnCancellation::new(), move |_| {
                    let _ = entered.send(());
                    let _ = wait.recv();
                })
                .await
                .unwrap();
        });
        ready.await.unwrap();
        state.bind_skill_refresh(runtime);
        state.skills_command("/skills refresh", None);
        let revision = state.skills.as_ref().unwrap().discovery_revision();
        for _ in 0..20 {
            state.service_skill_refresh();
            assert!(state.skill_refresh.job.is_none());
            assert!(state.skill_refresh.force_requested);
            assert_eq!(
                state.skills.as_ref().unwrap().discovery_revision(),
                revision
            );
        }
        release.send(()).unwrap();
        worker.await.unwrap();
        state.service_skill_refresh();
        assert!(state.skill_refresh.job.is_some());
        state.cancel_skill_refresh();
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn rebinding_session_cancels_old_refresh_without_polling_its_result() {
        let (mut state, root) = composer_fixture();
        state.bind_skill_refresh(codebase_agent::ToolExecutionRuntime::new(1));
        state.skills_command("/skills refresh", None);
        state.service_skill_refresh();
        let token = state
            .skill_refresh
            .job
            .as_ref()
            .unwrap()
            .cancellation
            .clone();
        state.bind_skill_refresh(codebase_agent::ToolExecutionRuntime::new(1));
        assert!(token.is_cancelled());
        assert!(state.skill_refresh.job.is_none());
        assert!(!state.skill_refresh.force_requested);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn incomplete_refresh_waits_for_a_new_revision_or_explicit_force() {
        let (mut state, root) = composer_fixture();
        state.bind_skill_refresh(codebase_agent::ToolExecutionRuntime::new(1));
        state.skills_command("/skills manage", None);
        std::fs::remove_dir_all(&root).unwrap();
        state.skills_command("/skills refresh", None);
        state.service_skill_refresh();
        tokio::time::timeout(Duration::from_secs(5), async {
            while state.skill_refresh.job.is_some() {
                state.service_skill_refresh();
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap();
        assert!(state.skills.as_ref().unwrap().catalog().is_some());
        assert_eq!(state.skill_list.len(), 1);
        assert!(state.skill_refresh.view_unverified);
        for _ in 0..3 {
            state.service_skill_refresh();
            assert!(state.skill_refresh.job.is_none());
        }
        state.skills_command("/skills refresh", None);
        state.service_skill_refresh();
        assert!(state.skill_refresh.job.is_some());
    }

    #[test]
    fn missing_first_complete_view_is_not_presented_as_an_empty_catalog() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.locale = LocaleSnapshot::new("en").unwrap();
        state.skills = Some(SkillsSession::new(vec![], vec![], Default::default()).unwrap());
        state.input.insert("$");
        state.sync_skill_popup();
        assert!(state.skill_popup.is_open());
        assert!(
            state
                .locale
                .text(&state.skill_popup_empty_text())
                .contains("not ready")
        );
        assert!(state.skill_popup.selected().is_none());
    }

    #[tokio::test]
    async fn rapid_completion_escape_waits_for_foreground_ownership() {
        use futures::{StreamExt, channel::mpsc::unbounded};
        let (mut state, root) = composer_fixture();
        state.running = true;
        state.delivery.steering_enabled = true;
        let cancellation = TurnCancellation::new();
        let (sender, source) = unbounded();
        let mut reader =
            EventReader::from_stream(source, Arc::new(Mutex::new(Some(cancellation.clone()))));
        for code in [KeyCode::Char('$'), KeyCode::Esc, KeyCode::Esc] {
            sender
                .unbounded_send(Ok(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))))
                .unwrap();
        }
        let event = reader.events.next().await.unwrap().unwrap();
        state.handle_event(event);
        reader.acknowledge(state.escape_cancels_turn());
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(!cancellation.is_cancelled());
        state.handle_event(event);
        reader.acknowledge(state.escape_cancels_turn());
        let _ = reader.events.next().await.unwrap().unwrap();
        assert!(cancellation.is_cancelled());
        assert_eq!(state.input.text, "$");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn skills_escape_closes_foreground_before_cancelling_turn() {
        use futures::{StreamExt, channel::mpsc::unbounded};
        for management in [false, true] {
            let (mut state, root) = composer_fixture();
            state.running = true;
            state.delivery.steering_enabled = true;
            state.input.insert("$method");
            state.sync_skill_popup();
            if management {
                state.skills_command("/skills manage", None);
            }
            let cancellation = TurnCancellation::new();
            let active = Arc::new(Mutex::new(Some(cancellation.clone())));
            let (sender, source) = unbounded();
            let mut reader = EventReader::from_stream(source, active);
            reader.acknowledge(state.escape_cancels_turn());
            sender
                .unbounded_send(Ok(Event::Key(KeyEvent::new(
                    KeyCode::Esc,
                    KeyModifiers::NONE,
                ))))
                .unwrap();
            let event = reader.events.next().await.unwrap().unwrap();
            assert!(
                !cancellation.is_cancelled(),
                "closing the foreground must not cancel"
            );
            state.handle_event(event);
            assert_eq!(state.input.text, "$method");
            // Management can return to the still-open completion beneath it.
            if management {
                state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            }
            assert!(!state.skill_management_open);
            assert!(!state.skill_popup.is_open());
            reader.acknowledge(state.escape_cancels_turn());
            sender
                .unbounded_send(Ok(Event::Key(KeyEvent::new(
                    KeyCode::Esc,
                    KeyModifiers::NONE,
                ))))
                .unwrap();
            let _ = reader.events.next().await.unwrap().unwrap();
            assert!(cancellation.is_cancelled());
            std::fs::remove_dir_all(root).unwrap();
        }
    }

    #[test]
    fn local_notice_skills_success_and_operation_failure_leave_input_validation_separate() {
        let (mut state, root) = composer_fixture();
        state.skills_command("/skills", None);
        state.input.clear();
        state.skills_command("/skills clear", None);
        assert!(matches!(
            state.conversation.messages.last().unwrap().presentation,
            MessagePresentation::LocalNotice
        ));
        state.input.insert("keep draft");
        state.skills_command("/skills disable 1", None);
        assert_eq!(state.input.text, "keep draft");
        assert!(matches!(
            state.conversation.messages.last().unwrap().presentation,
            MessagePresentation::LocalError
        ));
        state.skills_command("/skills choose 999", None);
        assert!(matches!(
            state.conversation.messages.last().unwrap().presentation,
            MessagePresentation::LocalError
        ));
        state.skills_command("/skills manage", None);
        let before = state.conversation.messages.len();
        state.skills_command("/skills disable 1", None);
        assert!(state.skill_management_feedback.is_some());
        assert_eq!(state.conversation.messages.len(), before);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn completion_enter_inserts_then_submit_carries_identity_and_delete_removes_it() {
        let (mut state, root) = composer_fixture();
        state.input.insert("请使用 $met");
        let enter = KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE);
        assert!(matches!(state.handle_key(enter), UiAction::Continue));
        assert_eq!(state.input.text, "请使用 $method ");
        let choices = state.input.skill_selections();
        assert_eq!(choices.len(), 1);
        state.input.insert("分析");
        let UiAction::Submit(text) = state.handle_key(enter) else {
            panic!("second enter must submit")
        };
        assert_eq!(state.preflight_skills(&text, &[]).unwrap(), choices);
        state.restore_submitted_draft(text);
        state.input.cursor_byte = "请使用 $method".len();
        state.input.edit_key(KeyCode::Backspace, 80);
        assert_eq!(state.input.text, "请使用  分析");
        assert!(
            state
                .preflight_skills(&state.input.text, &[])
                .unwrap()
                .is_empty()
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn skills_entry_opens_composer_without_conversation_flood_and_escape_preserves_text() {
        let (mut state, root) = composer_fixture();
        let before = state.conversation.messages.len();
        state.skills_command("/skills", None);
        assert_eq!(state.conversation.messages.len(), before);
        assert_eq!(state.input.text, "$");
        assert!(state.skill_popup.is_open());
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        state.sync_skill_popup();
        assert!(!state.skill_popup.is_open());
        assert_eq!(state.input.text, "$");
        state.handle_key(KeyEvent::new(KeyCode::Char('m'), KeyModifiers::NONE));
        state.flush_paste_burst_if_due(
            std::time::Instant::now() + super::super::PasteBurst::recommended_flush_delay(),
        );
        state.sync_skill_popup();
        assert!(state.skill_popup.is_open());
        state.skills_command("/skills manage", None);
        assert!(state.skill_management_open);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn running_tab_accepts_skill_completion_without_queueing() {
        let (mut state, root) = composer_fixture();
        state.running = true;
        state.delivery.steering_enabled = true;
        state.input.insert("$met");
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(state.input.text, "$method ");
        assert_eq!(state.input.skill_selections().len(), 1);
        assert!(state.delivery.pending_inputs.queued().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn selected_file_disappearing_blocks_preflight_without_replacing_visible_reference() {
        let (mut state, root) = composer_fixture();
        state.input.insert("$met");
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        let selections = state.input.skill_selections();
        std::fs::remove_dir_all(&root).unwrap();
        let session = state.skills.as_ref().unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        assert!(state.preflight_skills(&state.input.text, &[]).is_err());
        assert_eq!(state.input.skill_selections(), selections);
        assert_eq!(state.input.text, "$method ");
    }

    #[test]
    fn composer_and_management_render_localized_content_at_small_sizes() {
        let (mut state, root) = composer_fixture();
        state.locale = LocaleSnapshot::new("zh-Hans").unwrap();
        state.input.insert("$met");
        for (width, height) in [(80, 24), (30, 10), (8, 4)] {
            let mut terminal =
                ratatui::Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| rendering::draw(frame, &mut state))
                .unwrap();
            if width == 80 {
                let text = terminal
                    .backend()
                    .buffer()
                    .content()
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                assert!(text.contains("$method"));
                assert!(text.contains("Enter/Tab"));
                assert!(!text.contains("??"));
            }
        }
        state.skills_command("/skills manage", None);
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| rendering::draw(frame, &mut state))
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(text.contains("method"));
        assert!(text.contains("Enter"));
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(30, 6)).unwrap();
        terminal
            .draw(|frame| rendering::draw(frame, &mut state))
            .unwrap();
        let text = terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect::<String>();
        assert!(text.contains("method"));
        let before = state.input.text.clone();
        state.handle_event(Event::Paste("must not enter covered draft".into()));
        assert_eq!(state.input.text, before);
        state.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(!state.skill_management_open);
        std::fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn local_skill_command_preserves_draft_when_session_is_unavailable() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills_command("/skills choose 1", None);
        assert_eq!(state.input.text, "/skills choose 1");
        assert!(!state.public_feedback().is_empty());
    }
    #[test]
    fn refresh_is_local_even_while_running() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.running = true;
        state.input = "/skills refresh".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Skills(_)
        ));
    }
    #[test]
    fn unknown_mention_preflight_returns_error_without_consuming_draft() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills = Some(SkillsSession::new(vec![], vec![], Default::default()).unwrap());
        let session = state.skills.as_ref().unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        state.input = "explain $missing".to_owned().into();
        assert!(state.preflight_skills(&state.input.text, &[]).is_err());
        assert_eq!(state.input.text, "explain $missing");
    }

    #[test]
    fn folded_paste_preflight_reads_body_and_ignores_label_tokens() {
        let (mut state, root) = composer_fixture();
        state.running = true;
        state.delivery.steering_enabled = true;
        state
            .input
            .insert_paste("first\nsecond\nuse $missing", |_, _| "summary".to_owned());
        let before = state.input.text.clone();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.delivery.pending_inputs.queued().is_empty());
        assert_eq!(state.input.text, before);
        state.input.clear();
        state
            .input
            .insert_paste("first\nsecond\nordinary text", |_, _| "$missing".to_owned());
        state.sync_skill_popup();
        state.handle_key(KeyEvent::new(KeyCode::Tab, KeyModifiers::NONE));
        assert_eq!(
            state.delivery.pending_inputs.queued()[0].content(),
            "first\nsecond\nordinary text"
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn selected_and_committed_method_bodies_have_distinct_localized_status() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let selected = locale.format(&messages::skills_chosen("method"));
        let loaded = locale.format(&messages::skills_loaded(1));
        assert!(selected.contains("selected for the next input"));
        assert!(selected.contains("will be validated and loaded"));
        assert!(loaded.contains("Loaded 1 Skill method bodies"));
        assert!(loaded.contains("task completion is separate"));
    }

    #[test]
    fn restoring_queued_and_rejected_drafts_keeps_explicit_skill_identity() {
        let mut state = TuiState::new(super::super::tests::metadata());
        let skill = SkillSelection {
            id: std::env::temp_dir().join("chosen/SKILL.md"),
            name: "chosen".into(),
            description: "method".into(),
            allow_implicit_invocation: false,
        };
        let input = state
            .delivery
            .pending_inputs
            .create("queued".into())
            .unwrap()
            .with_skills(vec![skill.clone()]);
        state.delivery.pending_inputs.enqueue_input(input);
        state.restore_queue_draft();
        assert!(state.input.text.contains("queued"));
        assert_eq!(state.input.skill_selections(), vec![skill.clone()]);
        state.input.clear();
        let input = state
            .delivery
            .pending_inputs
            .create("rejected".into())
            .unwrap()
            .with_skills(vec![skill.clone()]);
        state
            .delivery
            .pending_inputs
            .register_pending(input.clone(), 0);
        state.delivery.pending_inputs.reject(input.id(), "failed");
        state.recover_rejected_draft();
        assert_eq!(state.input.skill_selections(), vec![skill]);
        assert!(state.input.text.contains("rejected"));
    }

    #[test]
    fn selected_identity_is_bound_to_the_displayed_list_across_refresh() {
        let root = std::env::temp_dir().join(crate::new_runtime_id("skills-ui-test"));
        std::fs::create_dir_all(root.join("one")).unwrap();
        std::fs::write(
            root.join("one/SKILL.md"),
            "---\nname: method\ndescription: original\n---\nbody",
        )
        .unwrap();
        let session = SkillsSession::new(
            vec![codebase_agent::skills::SkillRoot {
                path: root.clone(),
                source: codebase_agent::skills::SkillSource::Extra,
            }],
            vec![],
            Default::default(),
        )
        .unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills = Some(session.clone());
        state.skills_command("/skills", None);
        std::fs::remove_dir_all(root.join("one")).unwrap();
        std::fs::create_dir_all(root.join("two")).unwrap();
        std::fs::write(
            root.join("two/SKILL.md"),
            "---\nname: method\ndescription: original\n---\nreplacement",
        )
        .unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        state.skills_command("/skills choose 1", None);
        assert!(state.submitted_skill_choices.is_empty());
        assert!(!state.public_feedback().is_empty());
        std::fs::remove_dir_all(root).unwrap();
    }
}
