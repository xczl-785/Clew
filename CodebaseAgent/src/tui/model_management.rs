//! Mutually exclusive model selection and provider configuration overlays.
use crate::model_management::{Command, Effect, ManagementError, ModelChoice, View};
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
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>) {
        match &mut self.page {
            Page::Selector(selector) => {
                let (title, width, height) = selector.presentation();
                let area = super::modal::area(frame.area(), width, height);
                let inner = super::modal::panel(frame, area, title);
                selector.draw(frame, inner);
            }
            Page::Provider {
                configuration,
                files,
            } => {
                if let Some(files) = files {
                    files.draw(frame, &self.view);
                } else {
                    let (title, width, height) = configuration.presentation();
                    let area = super::modal::area(frame.area(), width, height);
                    let inner = super::modal::panel(frame, area, title);
                    configuration.draw(frame, inner);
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

/// Read-only configuration conditions, kept separate from local operation results.
pub(super) fn configuration_details(view: &View) -> Option<String> {
    let mut issues = Vec::new();
    if let Some(error) = &view.session_error {
        issues.push(format!(
            "会话恢复失败：{error}；/sessions 重新打开或 /new 新建"
        ));
    }
    if view.current_invalid {
        issues.push("当前模型配置已移除；F4 选择或修复后才能发送新问题".to_owned());
    }
    if let Some(error) = &view.file_error {
        issues.push(format!("配置文件未接受；旧设置保留：{error}"));
    }
    if view
        .rows
        .iter()
        .any(|row| row.current && row.pending_update)
    {
        issues.push("配置更新待应用；当前运行保持原快照，空闲后 F4 选择当前模型并确认".to_owned());
    }
    if view.restart_required {
        issues.push("工具调度设置已修改；重启后生效，当前执行域保持".to_owned());
    }
    if let Some(notice) = &view.memory_notice {
        issues.push(notice.clone());
    }
    (!issues.is_empty()).then(|| issues.join("\n"))
}
