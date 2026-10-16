//! File repair subpage; the parent retains the provider draft.
use super::theme;
use crate::model_management::{Command, Effect, ManagementError, ManagementErrorKind, View};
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
    status: String,
}
impl Files {
    pub fn new() -> Self {
        Self {
            confirmation: None,
            scroll: 0,
            area: Rect::default(),
            status: String::new(),
        }
    }
    pub fn receive(&mut self, result: &Result<Effect, ManagementError>) {
        self.status = match result {
            Err(error) if error.kind() == ManagementErrorKind::VersionConflict => {
                format!("{error}；r重新加载后复核")
            }
            Err(error) => error.to_string(),
            Ok(Effect::Opened) => "已打开文件；保存后r重新加载".to_owned(),
            Ok(_) => "配置已加载；当前工作模型保持不变".to_owned(),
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
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, view: &View) {
        let area = super::modal::area(frame.area(), 94, 20);
        let inner = super::modal::panel(
            frame,
            area,
            if self.confirmation.is_some() {
                "确认操作"
            } else {
                "配置文件"
            },
        );
        let footer_height = inner.height.min(2);
        let body = Rect::new(
            inner.x,
            inner.y,
            inner.width,
            inner.height.saturating_sub(footer_height),
        );
        self.area = body;
        let text = match &self.confirmation {
            Some(Confirmation::Restore) => {
                "确认恢复上一次有效备份？本次文件更改保留为备份/坏文件，当前模型实例不会自动变化。"
                    .to_owned()
            }
            Some(Confirmation::Empty) => {
                "确认新建空配置？会清空服务、模型、默认和工具设置；原文件有备份，坏文件另行保留。"
                    .to_owned()
            }
            None => format!(
                "{}\n\n唯一配置文件：\n{}\n\n{}\n{}\n\no打开系统编辑器（保存后r重载）\nr重新加载 · b恢复备份\nn明确新建空配置 · Esc返回\n↑↓/PgUp/PgDn滚动",
                self.status,
                view.path.display(),
                super::model_management::configuration_details(view)
                    .as_deref()
                    .unwrap_or("文件结构已接受"),
                view.write_error
                    .as_deref()
                    .unwrap_or("应用可写；绑定仓库写入禁止")
            ),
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
            "Enter确认 · Esc取消"
        } else {
            "o打开 · r重载 · b恢复 · n新建 · Esc返回"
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
            message: "配置版本变化".to_owned(),
        }));
        assert!(files.status.contains("r重新加载"));
        assert!(!files.status.contains("Ctrl+R"));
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
