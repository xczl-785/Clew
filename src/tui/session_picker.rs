//! Session search, rename, delete confirmation and list interaction.
//! Persistence and conversation switching remain with the parent coordinator.

use super::{
    InputEditor, SessionListItem, UiAction, centered_rect, theme, truncate_columns,
    wrap_conversation,
};
use codebase_agent::i18n::{LocaleSnapshot, Text, messages};
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph},
};
use std::path::PathBuf;
use unicode_width::UnicodeWidthStr;

pub(super) enum SessionAction {
    Continue,
    Close,
    Ui(UiAction),
}

pub(super) struct SessionRename {
    pub(super) path: PathBuf,
    pub(super) editor: InputEditor,
}

pub(super) struct SessionPopup {
    pub(super) items: Vec<SessionListItem>,
    pub(super) selected: usize,
    pub(super) delete_armed: bool,
    pub(super) area: Rect,
    pub(super) offset: usize,
    pub(super) query: InputEditor,
    pub(super) rename: Option<SessionRename>,
    pub(super) filtered: Vec<usize>,
    pub(super) feedback: Option<Text>,
    pub(super) list_error: Option<Text>,
    pub(super) feedback_scroll: u16,
    pub(super) feedback_max_scroll: u16,
}

impl SessionPopup {
    pub(super) fn selected_item(&self) -> Option<&SessionListItem> {
        self.filtered
            .get(self.selected)
            .and_then(|index| self.items.get(*index))
    }
    pub(super) fn filter(&mut self, preferred: Option<&std::path::Path>, fallback: usize) {
        let query = self.query.text.to_lowercase();
        self.filtered = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| {
                item.label.to_lowercase().contains(&query) || item.search_text.contains(&query)
            })
            .map(|(index, _)| index)
            .collect();
        self.selected = self
            .filtered
            .iter()
            .position(|index| Some(self.items[*index].path.as_path()) == preferred)
            .unwrap_or(fallback.min(self.filtered.len().saturating_sub(1)));
        self.offset = 0;
        self.area = Rect::default();
    }
}

impl SessionPopup {
    pub(super) fn new(items: Vec<SessionListItem>) -> Self {
        Self {
            selected: items.iter().position(|item| item.current).unwrap_or(0),
            filtered: (0..items.len()).collect(),
            feedback: None,
            list_error: None,
            feedback_scroll: 0,
            feedback_max_scroll: 0,
            items,
            query: InputEditor::default(),
            rename: None,
            delete_armed: false,
            area: Rect::default(),
            offset: 0,
        }
    }

    pub(super) fn refresh(&mut self, items: Vec<SessionListItem>) {
        let path = self.selected_item().map(|item| item.path.clone());
        let selected = self.selected;
        self.items = items;
        self.list_error = None;
        self.delete_armed = false;
        self.filter(path.as_deref(), selected);
    }

    pub(super) fn paste(&mut self, text: &str) {
        if let Some(rename) = &mut self.rename {
            rename
                .editor
                .insert(&text.split_whitespace().collect::<Vec<_>>().join(" "));
        } else if !self.delete_armed {
            self.query
                .insert(&text.split_whitespace().collect::<Vec<_>>().join(" "));
            self.filter(None, 0);
            self.feedback = None;
        }
    }

    pub(super) fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.delete_armed || self.rename.is_some() {
            return;
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => self.move_selection(-1),
            MouseEventKind::ScrollDown => self.move_selection(1),
            MouseEventKind::Down(MouseButton::Left)
                if self.area.contains((mouse.column, mouse.row).into()) =>
            {
                let index = self.offset + usize::from(mouse.row - self.area.y) / 2;
                if index < self.filtered.len() {
                    self.selected = index;
                    self.feedback = None;
                }
            }
            _ => {}
        }
    }
    pub(super) fn move_selection(&mut self, direction: i8) {
        let popup = self;
        if direction < 0 {
            popup.selected = popup.selected.saturating_sub(1);
        } else if !popup.filtered.is_empty() {
            popup.selected = (popup.selected + 1).min(popup.filtered.len() - 1);
        }
        popup.delete_armed = false;
        popup.feedback = None;
        popup.feedback_scroll = 0;
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent, running: bool) -> SessionAction {
        let popup = self;
        if key.code == KeyCode::PageUp {
            popup.feedback_scroll = popup.feedback_scroll.saturating_sub(1);
            return SessionAction::Continue;
        }
        if key.code == KeyCode::PageDown {
            popup.feedback_scroll = popup
                .feedback_scroll
                .saturating_add(1)
                .min(popup.feedback_max_scroll);
            return SessionAction::Continue;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL)
            && key.code == KeyCode::Char('l')
            && popup.rename.is_none()
            && !popup.delete_armed
        {
            return SessionAction::Ui(UiAction::OpenSessions);
        }
        if let Some(rename) = &mut popup.rename {
            match key.code {
                KeyCode::Esc => {
                    popup.rename = None;
                    popup.feedback = None;
                }
                KeyCode::Enter => {
                    return SessionAction::Ui(UiAction::RenameConversation {
                        path: rename.path.clone(),
                        title: rename.editor.text.clone(),
                    });
                }
                KeyCode::Char(ch)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    rename.editor.insert(&ch.to_string())
                }
                KeyCode::Backspace
                | KeyCode::Delete
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Home
                | KeyCode::End => {
                    rename.editor.edit_key(key.code, usize::MAX);
                }
                _ => {}
            }
            return SessionAction::Continue;
        }
        if !popup.delete_armed
            && matches!(key.code, KeyCode::Char('r' | 'R'))
            && key.modifiers.contains(KeyModifiers::CONTROL)
        {
            if let Some(item) = popup.selected_item() {
                popup.rename = Some(SessionRename {
                    path: item.path.clone(),
                    editor: item.label.clone().into(),
                });
                popup.feedback = None;
            }
            return SessionAction::Continue;
        }
        let delete = matches!(key.code, KeyCode::Char('d' | 'D'))
            && key.modifiers.contains(KeyModifiers::CONTROL);
        if popup.delete_armed && !delete && key.code != KeyCode::Esc {
            return SessionAction::Continue;
        }
        if delete {
            let Some(item) = popup.selected_item() else {
                return SessionAction::Continue;
            };
            if item.current && running {
                popup.feedback = Some(messages::session_delete_running().into());
                popup.delete_armed = false;
            } else if popup.delete_armed {
                let path = item.path.clone();
                popup.delete_armed = false;
                return SessionAction::Ui(UiAction::DeleteConversation(path));
            } else {
                popup.feedback = None;
                popup.delete_armed = true;
            }
            return SessionAction::Continue;
        }
        match key.code {
            KeyCode::Esc if popup.delete_armed => {
                popup.delete_armed = false;
                popup.feedback = None;
            }
            KeyCode::Esc if !popup.query.text.is_empty() => {
                popup.query.clear();
                popup.filter(None, 0);
                popup.feedback = None;
            }
            KeyCode::Esc => {
                return SessionAction::Close;
            }
            KeyCode::Up => popup.move_selection(-1),
            KeyCode::Down => popup.move_selection(1),
            KeyCode::Enter => {
                let Some(item) = popup.selected_item() else {
                    return SessionAction::Continue;
                };
                if item.current {
                    return SessionAction::Close;
                } else if !item.available {
                    popup.feedback = Some(messages::session_unrecoverable().into());
                } else {
                    return SessionAction::Ui(UiAction::SwitchConversation(item.path.clone()));
                }
            }
            KeyCode::Char(ch)
                if !key
                    .modifiers
                    .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
            {
                popup.query.insert(&ch.to_string());
                popup.filter(None, 0);
                popup.feedback = None;
            }
            KeyCode::Backspace
            | KeyCode::Delete
            | KeyCode::Left
            | KeyCode::Right
            | KeyCode::Home
            | KeyCode::End => {
                let before = popup.query.text.clone();
                popup.query.edit_key(key.code, usize::MAX);
                if popup.query.text != before {
                    popup.filter(None, 0);
                }
                popup.feedback = None;
            }
            _ => {}
        }
        SessionAction::Continue
    }
}

pub(super) fn draw_localized(
    frame: &mut ratatui::Frame<'_>,
    popup: &mut SessionPopup,
    locale: &LocaleSnapshot,
) {
    let area = centered_rect(80, 75, frame.area());
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL))
        .border_style(Style::default().fg(theme::LINE))
        .title(if popup.delete_armed {
            locale.format(&messages::session_title_delete())
        } else if popup.rename.is_some() {
            locale.format(&messages::session_title_rename())
        } else {
            locale.format(&messages::session_title())
        })
        .title_bottom(session_help(popup, area.width, locale));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let feedback = [popup.feedback.as_ref(), popup.list_error.as_ref()]
        .into_iter()
        .flatten()
        .map(|text| locale.text(text))
        .collect::<Vec<_>>()
        .join("\n");
    let feedback_lines = if feedback.is_empty() {
        Vec::new()
    } else {
        wrap_conversation(&feedback, inner.width)
    };
    let feedback_height = (feedback_lines.len() as u16).min(inner.height.saturating_sub(3).min(4));
    let feedback_area = Rect::new(
        inner.x,
        inner.bottom().saturating_sub(feedback_height),
        inner.width,
        feedback_height,
    );
    popup.feedback_max_scroll = feedback_lines
        .len()
        .saturating_sub(feedback_height as usize)
        .min(u16::MAX as usize) as u16;
    popup.feedback_scroll = popup.feedback_scroll.min(popup.feedback_max_scroll);
    frame.render_widget(
        Paragraph::new(feedback_lines.join("\n"))
            .style(Style::default().fg(theme::ERROR))
            .scroll((popup.feedback_scroll, 0)),
        feedback_area,
    );
    if popup.feedback_max_scroll > 0 && inner.height > feedback_height {
        frame.render_widget(
            Paragraph::new(locale.format(&messages::session_feedback_help()))
                .style(Style::default().fg(theme::MUTED)),
            Rect::new(inner.x, feedback_area.y.saturating_sub(1), inner.width, 1),
        );
    }
    popup.area = Rect::new(
        inner.x,
        inner.y.saturating_add(2),
        inner.width,
        inner
            .height
            .saturating_sub(2 + feedback_height + u16::from(popup.feedback_max_scroll > 0)),
    );
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    // Keep the editable cursor visible while horizontally scrolling a single line.
    let search_area = Rect::new(inner.x, inner.y, inner.width, 1);
    let (prefix, editor) = match &popup.rename {
        Some(rename) => (
            locale.format(&messages::session_title_prefix()),
            &rename.editor,
        ),
        None => (
            locale.format(&messages::session_search_prefix()),
            &popup.query,
        ),
    };
    let available = usize::from(inner.width).saturating_sub(prefix.width());
    let mut start = 0;
    while start < editor.cursor_byte
        && editor.text[start..editor.cursor_byte].width() >= available.max(1)
    {
        start += editor.text[start..].chars().next().unwrap().len_utf8();
    }
    let visible = truncate_columns(&editor.text[start..], available as u16);
    frame.render_widget(Paragraph::new(format!("{prefix}{visible}")), search_area);
    if !popup.delete_armed && available > 0 {
        let x = inner.x + (prefix.width() + editor.text[start..editor.cursor_byte].width()) as u16;
        frame.set_cursor_position((x.min(inner.right().saturating_sub(1)), inner.y));
    }
    if popup.area.height == 0 {
        return;
    }
    let items = popup
        .filtered
        .iter()
        .map(|index| {
            let item = &popup.items[*index];
            let suffix = if item.current {
                locale.format(&messages::session_current_prefix())
            } else if !item.available {
                locale.format(&messages::session_unrecoverable_prefix())
            } else {
                String::new()
            };
            let color = if item.current {
                theme::ACCENT
            } else if !item.available {
                theme::ERROR
            } else {
                theme::TEXT
            };
            ListItem::new(vec![
                Line::styled(
                    truncate_columns(&item.title(locale), inner.width.saturating_sub(2)),
                    Style::default().fg(color),
                ),
                Line::styled(
                    truncate_columns(
                        &format!("{suffix}{}", locale.text(&item.detail)),
                        inner.width.saturating_sub(2),
                    ),
                    Style::default().fg(theme::MUTED),
                ),
            ])
        })
        .collect::<Vec<_>>();
    let mut list_state =
        ListState::default().with_selected((!popup.filtered.is_empty()).then_some(popup.selected));
    frame.render_stateful_widget(
        List::new(items).highlight_symbol("> ").highlight_style(
            Style::default()
                .bg(theme::SELECTED)
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        popup.area,
        &mut list_state,
    );
    popup.offset = list_state.offset();
    if popup.filtered.is_empty() {
        frame.render_widget(
            Paragraph::new(if popup.items.is_empty() {
                locale.format(&messages::session_empty())
            } else {
                locale.format(&messages::session_no_match())
            })
            .style(Style::default().fg(theme::MUTED)),
            popup.area,
        );
    }
}

fn session_help(popup: &SessionPopup, width: u16, locale: &LocaleSnapshot) -> String {
    let candidates = if popup.delete_armed {
        vec![
            locale.format(&messages::session_help_delete()),
            "Ctrl+D · Esc".to_owned(),
        ]
    } else if popup.rename.is_some() {
        vec![
            locale.format(&messages::session_help_rename()),
            "Enter · Esc".to_owned(),
        ]
    } else {
        vec![
            locale.format(&messages::session_help_full()),
            locale.format(&messages::session_help_short()),
            "Enter · Ctrl+R · Ctrl+D · Esc".to_owned(),
            "Enter · Esc".to_owned(),
        ]
    };
    candidates
        .into_iter()
        .find(|text| text.width() <= usize::from(width.saturating_sub(2)))
        .unwrap_or_default()
}

#[cfg(test)]
mod localization_tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    #[test]
    fn locale_switch_updates_feedback_and_keeps_search_draft() {
        let mut popup = SessionPopup::new(Vec::new());
        popup.query = "raw draft 中文".to_owned().into();
        popup.feedback = Some(messages::session_delete_running().into());
        for (language, expected) in [
            ("en", "Conversations"),
            ("zh-Hans", "会话"),
            ("zh-Hant", "對話"),
        ] {
            let mut terminal = Terminal::new(TestBackend::new(100, 28)).unwrap();
            terminal
                .draw(|frame| {
                    draw_localized(frame, &mut popup, &LocaleSnapshot::new(language).unwrap())
                })
                .unwrap();
            let text = terminal
                .backend()
                .buffer()
                .content
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            let compact = text.split_whitespace().collect::<String>();
            assert!(compact.contains(expected));
            assert_eq!(popup.query.text, "raw draft 中文");
        }
    }
}
