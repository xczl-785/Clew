//! File repair subpage; the parent retains the provider draft.
use super::theme;
use crate::model_management::{Command, Effect, ManagementError, ManagementErrorKind, View};
use codebase_agent::i18n::{LocaleSnapshot, Text, messages};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use ratatui::{layout::Rect, style::Style, widgets::Paragraph};
pub(super) enum Action {
    Continue,
    Back,
    Exit,
    Command(Command),
}
enum Confirmation {
    Restore,
    Empty,
}
pub(super) struct Files {
    confirmation: Option<Confirmation>,
    scroll: u16,
    area: Rect,
    status: Text,
}
impl Files {
    pub fn new() -> Self {
        Self {
            confirmation: None,
            scroll: 0,
            area: Rect::default(),
            status: Text::default(),
        }
    }
    pub fn receive(&mut self, result: &Result<Effect, ManagementError>) {
        self.status = match result {
            Err(error) if error.kind() == ManagementErrorKind::VersionConflict => {
                messages::panel_file_conflict(error.message()).into()
            }
            Err(error) => error.message(),
            Ok(Effect::Opened) => messages::panel_file_opened().into(),
            Ok(_) => messages::panel_file_loaded().into(),
        };
        self.scroll = 0;
    }
    pub fn key(&mut self, key: KeyEvent) -> Action {
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && matches!(key.code, KeyCode::Char('q') | KeyCode::Char('c'))
        {
            return Action::Exit;
        }
        if matches!(key.code, KeyCode::Down | KeyCode::PageDown) {
            self.scroll = self.scroll.saturating_add(1);
            return Action::Continue;
        }
        if matches!(key.code, KeyCode::Up | KeyCode::PageUp) {
            self.scroll = self.scroll.saturating_sub(1);
            return Action::Continue;
        }
        if let Some(confirmation) = self.confirmation.take() {
            return match key.code {
                KeyCode::Enter | KeyCode::Char('y') => Action::Command(match confirmation {
                    Confirmation::Restore => Command::Restore,
                    Confirmation::Empty => Command::CreateEmpty,
                }),
                KeyCode::Esc | KeyCode::Char('n') => Action::Continue,
                _ => {
                    self.confirmation = Some(confirmation);
                    Action::Continue
                }
            };
        }
        match key.code {
            KeyCode::Esc => return Action::Back,
            KeyCode::Char('o') => return Action::Command(Command::OpenConfig),
            KeyCode::Char('r') => return Action::Command(Command::Reload),
            KeyCode::Char('b') => {
                self.confirmation = Some(Confirmation::Restore);
                self.scroll = 0;
            }
            KeyCode::Char('n') => {
                self.confirmation = Some(Confirmation::Empty);
                self.scroll = 0;
            }
            _ => {}
        }
        Action::Continue
    }
    pub fn mouse(&mut self, mouse: MouseEvent) {
        if self.area.contains((mouse.column, mouse.row).into()) {
            match mouse.kind {
                MouseEventKind::ScrollDown => self.scroll = self.scroll.saturating_add(1),
                MouseEventKind::ScrollUp => self.scroll = self.scroll.saturating_sub(1),
                _ => {}
            }
        }
    }
    pub fn draw_localized(
        &mut self,
        frame: &mut ratatui::Frame<'_>,
        view: &View,
        locale: &LocaleSnapshot,
    ) {
        let area = super::modal::area(frame.area(), 94, 20);
        let title = locale.format(&if self.confirmation.is_some() {
            messages::panel_confirm()
        } else {
            messages::panel_files()
        });
        let inner = super::modal::panel(frame, area, &title);
        let footer_height = inner.height.min(2);
        let body = Rect::new(
            inner.x,
            inner.y,
            inner.width,
            inner.height.saturating_sub(footer_height),
        );
        self.area = body;
        let text = match &self.confirmation {
            Some(Confirmation::Restore) => locale.format(&messages::panel_file_restore_confirm()),
            Some(Confirmation::Empty) => locale.format(&messages::panel_file_empty_confirm()),
            None => locale.format(&messages::panel_file_body(
                super::model_management::configuration_details_localized(view, locale)
                    .unwrap_or_else(|| locale.format(&messages::panel_file_accepted())),
                view.path.display().to_string(),
                view.write_error
                    .clone()
                    .unwrap_or_else(|| messages::panel_file_writable().into()),
                &self.status,
            )),
        };
        let lines = super::wrap_conversation(&text, body.width);
        self.scroll = self.scroll.min(
            lines
                .len()
                .saturating_sub(usize::from(body.height))
                .min(usize::from(u16::MAX)) as u16,
        );
        frame.render_widget(
            Paragraph::new(lines.join("\n"))
                .style(Style::default().fg(theme::TEXT))
                .scroll((self.scroll, 0)),
            body,
        );
        let hint = if self.confirmation.is_some() {
            locale.format(&messages::panel_confirm_hint())
        } else {
            locale.format(&messages::panel_file_hint())
        };
        frame.render_widget(
            Paragraph::new(hint).style(Style::default().fg(theme::TEXT)),
            Rect::new(inner.x, body.bottom(), inner.width, footer_height),
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }
    #[test]
    fn file_conflict_uses_file_reload_and_keeps_destructive_confirmation() {
        let mut files = Files::new();
        files.key(key(KeyCode::Char('b')));
        files.receive(&Err(ManagementError::Failure {
            kind: ManagementErrorKind::VersionConflict,
            message: "配置版本变化".into(),
        }));
        assert!(
            LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&files.status)
                .contains("r重新加载")
        );
        assert!(
            !LocaleSnapshot::new("zh-Hans")
                .unwrap()
                .text(&files.status)
                .contains("Ctrl+R")
        );
        assert!(matches!(files.confirmation, Some(Confirmation::Restore)));
        files.key(key(KeyCode::Esc));
        assert!(matches!(
            files.key(key(KeyCode::Char('r'))),
            Action::Command(Command::Reload)
        ));
    }
    #[test]
    fn destructive_file_commands_require_confirmation_and_esc_only_cancels() {
        let mut files = Files::new();
        assert!(matches!(
            files.key(key(KeyCode::Char('o'))),
            Action::Command(Command::OpenConfig)
        ));
        assert!(matches!(
            files.key(key(KeyCode::Char('b'))),
            Action::Continue
        ));
        assert!(matches!(files.key(key(KeyCode::Esc)), Action::Continue));
        assert!(matches!(files.key(key(KeyCode::Enter)), Action::Continue));
        files.key(key(KeyCode::Char('b')));
        assert!(matches!(
            files.key(key(KeyCode::Enter)),
            Action::Command(Command::Restore)
        ));
        files.key(key(KeyCode::Char('n')));
        assert!(matches!(
            files.key(key(KeyCode::Enter)),
            Action::Command(Command::CreateEmpty)
        ));
        assert!(matches!(files.key(key(KeyCode::Esc)), Action::Back));
    }
}
