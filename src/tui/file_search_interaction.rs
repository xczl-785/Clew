//! Terminal keyboard and rendering glue for the shared file completion presenter.
use super::*;
pub(super) use crate::file_completion_ui::FileSearchUi;
#[cfg(test)]
use codebase_agent::file_search::FileMatch;
#[cfg(test)]
use file_popup::FilePopupStatus;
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
