//! Mutually exclusive model selection and provider configuration overlays.
use crate::model_management::{Command, Effect, ManagementError, ModelChoice, View};
use codebase_agent::i18n::{LocaleSnapshot, messages};
use crossterm::event::{KeyEvent, MouseEvent};
pub(super) enum Action {
    Continue,
    Close,
    Exit,
    Select(ModelChoice),
    Command(Command),
}
enum Page {
    Selector(super::model_selector::Selector),
    Provider {
        configuration: super::provider_configuration::Configuration,
        files: Option<super::config_files::Files>,
    },
}
pub(super) struct ManagementState {
    pub view: View,
    page: Page,
    close_pending: bool,
}
impl ManagementState {
    pub fn configuration(view: View) -> Self {
        Self {
            page: Page::Provider {
                configuration: super::provider_configuration::Configuration::new(view.clone()),
                files: None,
            },
            view,
            close_pending: false,
        }
    }
    pub fn selection(view: View) -> Self {
        Self {
            page: Page::Selector(super::model_selector::Selector::new(view.clone())),
            view,
            close_pending: false,
        }
    }
    pub fn selection_failed(
        &mut self,
        choice: ModelChoice,
        message: crate::model_runtime::ModelSelectionError,
    ) {
        if let Page::Selector(selector) = &mut self.page {
            selector.failed(choice, message);
        }
    }
    pub fn take_close(&mut self) -> bool {
        std::mem::take(&mut self.close_pending)
    }
    pub fn receive(&mut self, view: View, result: Result<Effect, ManagementError>) {
        self.view = view;
        match &mut self.page {
            Page::Selector(selector) => selector.receive(self.view.clone(), &result),
            Page::Provider {
                configuration,
                files,
            } => {
                if let Some(files) = files {
                    configuration.refresh(self.view.clone());
                    files.receive(&result);
                } else {
                    configuration.receive(self.view.clone(), &result);
                    self.close_pending = configuration.finished(&result);
                }
            }
        }
    }
    pub fn refresh(&mut self, view: View) {
        self.view = view;
        match &mut self.page {
            Page::Selector(selector) => selector.refresh(self.view.clone()),
            Page::Provider { configuration, .. } => configuration.refresh(self.view.clone()),
        }
    }
    pub fn search_focused(&self) -> bool {
        match &self.page {
            Page::Selector(selector) => selector.search_focused(),
            Page::Provider {
                configuration,
                files,
            } => files.is_none() && configuration.search_focused(),
        }
    }
    pub fn paste(&mut self, text: &str) {
        match &mut self.page {
            Page::Selector(selector) => selector.paste(text),
            Page::Provider {
                configuration,
                files: None,
            } => configuration.paste(text),
            _ => {}
        }
    }
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> Action {
        match &mut self.page {
            Page::Selector(selector) => selector_action(selector.mouse(mouse)),
            Page::Provider {
                configuration,
                files,
            } => {
                if let Some(files) = files {
                    files.mouse(mouse);
                    Action::Continue
                } else {
                    provider_action(configuration.mouse(mouse))
                }
            }
        }
    }
    pub fn handle_key(&mut self, key: KeyEvent) -> Action {
        match &mut self.page {
            Page::Selector(selector) => selector_action(selector.key(key)),
            Page::Provider {
                configuration,
                files,
            } => {
                if let Some(page) = files {
                    match page.key(key) {
                        super::config_files::Action::Back => {
                            *files = None;
                            Action::Continue
                        }
                        super::config_files::Action::Continue => Action::Continue,
                        super::config_files::Action::Exit => {
                            *files = None;
                            provider_action(configuration.key(key))
                        }
                        super::config_files::Action::Command(command) => Action::Command(command),
                    }
                } else {
                    match configuration.key(key) {
                        super::provider_configuration::Action::Files => {
                            *files = Some(super::config_files::Files::new());
                            Action::Continue
                        }
                        action => provider_action(action),
                    }
                }
            }
        }
    }
    #[cfg(test)]
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
        self.draw_localized(frame, &LocaleSnapshot::new("zh-Hans").unwrap());
    }
    pub fn draw_localized(&mut self, frame: &mut ratatui::Frame<'_>, locale: &LocaleSnapshot) {
        match &mut self.page {
            Page::Selector(selector) => {
                let (title, width, height) = selector.presentation_localized(locale);
                let area = super::modal::area(frame.area(), width, height);
                let inner = super::modal::panel(frame, area, &title);
                selector.draw_localized(frame, inner, locale);
            }
            Page::Provider {
                configuration,
                files,
            } => {
                if let Some(files) = files {
                    files.draw_localized(frame, &self.view, locale);
                } else {
                    let (title, width, height) = configuration.presentation_localized(locale);
                    let area = super::modal::area(frame.area(), width, height);
                    let inner = super::modal::panel(frame, area, &title);
                    configuration.draw_localized(frame, inner, locale);
                }
            }
        }
    }
}
fn selector_action(action: super::model_selector::Action) -> Action {
    match action {
        super::model_selector::Action::Continue => Action::Continue,
        super::model_selector::Action::Close => Action::Close,
        super::model_selector::Action::Exit => Action::Exit,
        super::model_selector::Action::Use(choice) => Action::Select(choice),
        super::model_selector::Action::Command(command) => Action::Command(command),
    }
}
fn provider_action(action: super::provider_configuration::Action) -> Action {
    match action {
        super::provider_configuration::Action::Continue
        | super::provider_configuration::Action::Files => Action::Continue,
        super::provider_configuration::Action::Done => Action::Close,
        super::provider_configuration::Action::Exit => Action::Exit,
        super::provider_configuration::Action::Command(command) => Action::Command(command),
    }
}

/// Independent conditions remain structured until the terminal projects its locale.
pub(super) fn configuration_details_message(view: &View) -> Option<codebase_agent::i18n::Text> {
    use codebase_agent::i18n::Text;
    let mut issues = Vec::new();
    if let Some(error) = &view.session_error {
        issues.push(messages::panel_session_recovery(error).into());
    }
    if view.current_invalid {
        issues.push(messages::panel_model_removed().into());
    }
    if let Some(error) = &view.file_error {
        issues.push(messages::panel_config_rejected(error).into());
    }
    if view
        .rows
        .iter()
        .any(|row| row.current && row.pending_update)
    {
        issues.push(messages::panel_config_pending().into());
    }
    if view.restart_required {
        issues.push(messages::panel_tools_restart().into());
    }
    if let Some(notice) = &view.memory_notice {
        issues.push(notice.clone());
    }
    (!issues.is_empty()).then_some(Text::Lines(issues))
}

#[cfg(test)]
pub(super) fn configuration_details(view: &View) -> Option<String> {
    configuration_details_localized(view, &LocaleSnapshot::new("zh-Hans").unwrap())
}
pub(super) fn configuration_details_localized(
    view: &View,
    locale: &LocaleSnapshot,
) -> Option<String> {
    configuration_details_message(view).map(|message| locale.text(&message))
}
#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::{KeyCode, KeyModifiers, MouseEventKind};
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    fn view() -> View {
        let path = std::env::temp_dir().join(crate::new_runtime_id("overlay-lifecycle"));
        std::fs::write(&path, include_str!("../../config.example.json")).unwrap();
        let store = crate::config_store::ConfigStore::new(&path, None).unwrap();
        let snapshot = store.load().unwrap();
        let view = crate::model_management::ModelManagement::new(store, snapshot).view();
        std::fs::remove_file(path).unwrap();
        view
    }
    fn text(state: &mut ManagementState) -> String {
        let mut terminal =
            ratatui::Terminal::new(ratatui::backend::TestBackend::new(120, 40)).unwrap();
        terminal.draw(|frame| state.draw(frame)).unwrap();
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in 0..buffer.area.height {
            let mut x = 0;
            while x < buffer.area.width {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += unicode_width::UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            text.push('\n');
        }
        text
    }
    #[test]
    fn overlay_shortcuts_and_provider_esc_do_not_cross_into_selection() {
        let mut selector = ManagementState::selection(view());
        assert!(matches!(
            selector.handle_key(key(KeyCode::F(2))),
            Action::Continue
        ));
        assert!(matches!(selector.page, Page::Selector(_)));
        let mut provider = ManagementState::configuration(view());
        assert!(matches!(
            provider.handle_key(key(KeyCode::F(3))),
            Action::Continue
        ));
        assert!(matches!(
            provider.handle_key(key(KeyCode::Esc)),
            Action::Close
        ));
        assert!(matches!(provider.page, Page::Provider { .. }));
    }
    #[test]
    fn file_repair_returns_to_the_same_draft_and_exit_checks_unsaved_input() {
        let mut state = ManagementState::configuration(view());
        state.paste("custom");
        state.handle_key(key(KeyCode::Enter));
        state.paste("UnsavedProvider");
        state.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        assert!(!state.search_focused());
        state.paste("must-not-edit-parent");
        state.handle_key(key(KeyCode::Esc));
        assert!(text(&mut state).contains("UnsavedProvider"));
        assert!(!text(&mut state).contains("must-not-edit-parent"));
        state.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            Action::Continue
        ));
        assert!(text(&mut state).contains("再次Ctrl+Q"));
        assert!(text(&mut state).contains("UnsavedProvider"));
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Char('q'), KeyModifiers::CONTROL)),
            Action::Exit
        ));
    }
    #[test]
    fn file_repair_confirmation_and_mouse_preserve_parent_and_cancel_before_return() {
        let mut state = ManagementState::configuration(view());
        state.handle_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::CONTROL));
        assert!(matches!(
            state.handle_key(key(KeyCode::Char('r'))),
            Action::Command(Command::Reload)
        ));
        state.handle_key(key(KeyCode::Char('n')));
        assert!(text(&mut state).contains("确认新建空配置"));
        assert!(matches!(
            state.handle_mouse(MouseEvent {
                kind: MouseEventKind::ScrollDown,
                column: 0,
                row: 0,
                modifiers: KeyModifiers::NONE
            }),
            Action::Continue
        ));
        assert!(matches!(
            state.handle_key(key(KeyCode::Esc)),
            Action::Continue
        ));
        assert!(matches!(state.page, Page::Provider { files: Some(_), .. }));
        assert!(matches!(
            state.handle_key(key(KeyCode::Esc)),
            Action::Continue
        ));
        assert!(matches!(state.page, Page::Provider { files: None, .. }));
        assert!(matches!(state.handle_key(key(KeyCode::Esc)), Action::Close));
    }
}
