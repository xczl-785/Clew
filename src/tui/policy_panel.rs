//! Human-only policy management. Models cannot invoke this surface.
use super::{InputEditor, modal, theme};
use crate::application_host::ApprovalPort;
use clew::{
    execpolicy::{PolicyFile, PolicySnapshot, PolicyStore},
    i18n::{LocaleSnapshot, messages},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::{Frame, style::Style, widgets::Paragraph};

struct SourceEditor {
    file: Option<PolicyFile>,
    input: InputEditor,
    latest: Option<PolicyFile>,
    review_scroll: usize,
    width: usize,
}

pub(super) struct Panel {
    broker: Option<ApprovalPort>,
    store: Option<PolicyStore>,
    snapshot: Option<PolicySnapshot>,
    selected: usize,
    confirm: bool,
    error: Option<String>,
    scroll: usize,
    follow_selection: bool,
    editor: Option<SourceEditor>,
}
impl Panel {
    pub(super) fn new(broker: Option<ApprovalPort>, store: Option<PolicyStore>) -> Self {
        let mut panel = Self {
            broker,
            store,
            snapshot: None,
            selected: 0,
            confirm: false,
            error: None,
            scroll: 0,
            follow_selection: true,
            editor: None,
        };
        panel.refresh();
        panel
    }
    fn refresh(&mut self) {
        self.snapshot = self
            .broker
            .as_ref()
            .and_then(ApprovalPort::policy_snapshot)
            .or_else(|| self.store.as_ref().map(PolicyStore::snapshot));
        let len = self
            .snapshot
            .as_ref()
            .map_or(0, |snapshot| snapshot.rules.len() + snapshot.files.len());
        self.selected = self.selected.min(len.saturating_sub(1));
    }
    pub(super) fn handle_key(&mut self, key: KeyEvent) -> bool {
        if key.kind != KeyEventKind::Press {
            return false;
        }
        if self.editor.is_some() {
            self.editor_key(key);
            return false;
        }
        if self.confirm {
            self.confirm = false;
            if key.code == KeyCode::Enter {
                self.change(true);
            }
            return false;
        }
        match key.code {
            KeyCode::Esc => return true,
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.follow_selection = true;
            }
            KeyCode::Down => {
                let len = self
                    .snapshot
                    .as_ref()
                    .map_or(0, |snapshot| snapshot.rules.len() + snapshot.files.len());
                self.selected = (self.selected + 1).min(len.saturating_sub(1));
                self.follow_selection = true;
            }
            KeyCode::PageDown => {
                self.scroll = self.scroll.saturating_add(10);
                self.follow_selection = false;
            }
            KeyCode::PageUp => {
                self.scroll = self.scroll.saturating_sub(10);
                self.follow_selection = false;
            }
            KeyCode::Char(' ') => self.change(false),
            KeyCode::Char('d' | 'D') => {
                self.confirm = self
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| self.selected < s.rules.len())
            }
            KeyCode::Char('r' | 'R') => self.refresh(),
            KeyCode::Char('n' | 'N') => {
                self.error = None;
                self.editor = Some(SourceEditor {
                    file: None,
                    input: InputEditor::from("manual.rules".to_owned()),
                    latest: None,
                    review_scroll: 0,
                    width: 80,
                });
            }
            KeyCode::Char('e' | 'E') => {
                let name = self.snapshot.as_ref().and_then(|s| {
                    if let Some(rule) = s.rules.get(self.selected) {
                        std::path::Path::new(&rule.source)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .map(str::to_owned)
                    } else {
                        s.files
                            .get(self.selected.saturating_sub(s.rules.len()))
                            .cloned()
                    }
                });
                if let Some(name) = name {
                    self.open_source(&name);
                }
            }
            _ => {}
        }
        false
    }
    fn read_source(&self, name: &str) -> Result<PolicyFile, String> {
        if let Some(broker) = &self.broker {
            broker.read_policy_file(name)
        } else if let Some(store) = &self.store {
            store.read_file(name)
        } else {
            Err("policy_unavailable".into())
        }
    }

    fn open_source(&mut self, name: &str) {
        match self.read_source(name) {
            Ok(file) => {
                let input =
                    InputEditor::from(file.content.replace("\r\n", "\n").replace('\r', "\n"));
                self.editor = Some(SourceEditor {
                    file: Some(file),
                    input,
                    latest: None,
                    review_scroll: 0,
                    width: 80,
                });
                self.error = None;
            }
            Err(error) => self.error = Some(error),
        }
    }

    pub(super) fn paste(&mut self, text: &str) {
        if let Some(editor) = &mut self.editor {
            if editor.latest.is_none() {
                if editor.file.is_some() {
                    editor.input.insert_source(text);
                } else {
                    editor.input.insert(&text.replace(['\r', '\n'], ""));
                }
            }
        }
    }

    fn editor_key(&mut self, key: KeyEvent) {
        let Some(mut editor) = self.editor.take() else {
            return;
        };
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let mut keep = true;
        if editor.latest.is_some() {
            match key.code {
                KeyCode::Esc => editor.latest = None,
                KeyCode::Enter => {
                    editor.file = editor.latest.take();
                    self.error = None;
                }
                KeyCode::Down => editor.review_scroll = editor.review_scroll.saturating_add(1),
                KeyCode::Up => editor.review_scroll = editor.review_scroll.saturating_sub(1),
                KeyCode::PageDown => editor.review_scroll = editor.review_scroll.saturating_add(10),
                KeyCode::PageUp => editor.review_scroll = editor.review_scroll.saturating_sub(10),
                _ => {}
            }
        } else {
            match key.code {
                KeyCode::Esc => {
                    keep = false;
                    self.error = None;
                }
                KeyCode::Enter if editor.file.is_none() => {
                    let name = editor.input.text.clone();
                    self.open_source(&name);
                    if self.editor.is_some() {
                        return;
                    }
                }
                KeyCode::Char('s') if ctrl && editor.file.is_some() => {
                    let file = editor.file.as_ref().unwrap();
                    let result = if let Some(broker) = &self.broker {
                        broker.save_policy_file(&file.name, &file.revision, &editor.input.text)
                    } else if let Some(store) = &self.store {
                        store.save_file(&file.name, &file.revision, &editor.input.text)
                    } else {
                        Err("policy_unavailable".into())
                    };
                    self.error = result.err();
                    if self.error.is_none() {
                        self.refresh();
                        keep = false;
                    }
                }
                KeyCode::Char('r') if ctrl && editor.file.is_some() => {
                    let file = editor.file.as_ref().unwrap();
                    match self.read_source(&file.name) {
                        Ok(latest) => {
                            editor.latest = Some(latest);
                            editor.review_scroll = 0;
                        }
                        Err(error) => self.error = Some(error),
                    }
                }
                KeyCode::Char('a') if ctrl => {
                    editor.input.begin_selection(0, 1);
                    editor.input.extend_selection(editor.input.text.len());
                }
                KeyCode::Char(ch)
                    if !key
                        .modifiers
                        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT) =>
                {
                    editor.input.insert_source(&ch.to_string())
                }
                KeyCode::Enter if editor.file.is_some() => editor.input.insert_source("\n"),
                KeyCode::Tab if editor.file.is_some() => editor.input.insert_source("\t"),
                KeyCode::PageUp | KeyCode::PageDown => {
                    let direction = if key.code == KeyCode::PageUp {
                        KeyCode::Up
                    } else {
                        KeyCode::Down
                    };
                    for _ in 0..10 {
                        editor.input.edit_key(direction, editor.width);
                    }
                }
                _ => editor.input.edit_key(key.code, editor.width),
            }
        }
        if keep {
            self.editor = Some(editor);
        }
    }

    fn change(&mut self, remove: bool) {
        let Some(rule) = self
            .snapshot
            .as_ref()
            .and_then(|s| s.rules.get(self.selected))
        else {
            return;
        };
        let result = if let Some(broker) = &self.broker {
            if remove {
                broker.remove_rule(&rule.id)
            } else {
                broker.set_rule_enabled(&rule.id, !rule.enabled)
            }
        } else if let Some(store) = &self.store {
            if remove {
                store.remove(&rule.id)
            } else {
                store.set_enabled(&rule.id, !rule.enabled)
            }
        } else {
            Err("policy_unavailable".into())
        };
        self.error = result.err();
        self.refresh();
    }
    fn draw_editor(
        &mut self,
        frame: &mut Frame<'_>,
        inner: ratatui::layout::Rect,
        locale: &LocaleSnapshot,
    ) {
        let editor = self.editor.as_mut().unwrap();
        let header = if editor.latest.is_some() {
            messages::policy_editor_review()
        } else if editor.file.is_some() {
            messages::policy_editor_source()
        } else {
            messages::policy_editor_name()
        };
        let mut header = locale.format(&header);
        if let Some(file) = &editor.file {
            header.push_str("\n");
            header.push_str(&super::permission_approval::display_text(&file.name));
        }
        if let Some(error) = &self.error {
            header.push_str("\n");
            header.push_str(&super::permission_approval::display_text(error));
        }
        let header = super::wrap_conversation(&header, inner.width);
        let height = header
            .len()
            .min(usize::from(inner.height.saturating_sub(1))) as u16;
        frame.render_widget(
            Paragraph::new(header.join("\n")),
            ratatui::layout::Rect { height, ..inner },
        );
        let body = ratatui::layout::Rect {
            y: inner.y.saturating_add(height),
            height: inner.height.saturating_sub(height),
            ..inner
        };
        if body.width == 0 || body.height == 0 {
            return;
        }
        if let Some(latest) = &editor.latest {
            let lines = super::wrap_conversation(
                &super::permission_approval::display_text(&latest.content),
                body.width,
            );
            editor.review_scroll = editor
                .review_scroll
                .min(lines.len().saturating_sub(usize::from(body.height)));
            frame.render_widget(
                Paragraph::new(
                    lines
                        .into_iter()
                        .skip(editor.review_scroll)
                        .take(body.height as usize)
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
                body,
            );
            return;
        }
        editor.width = usize::from(body.width);
        let rows = editor.input.rows(editor.width);
        let (row, col) = editor.input.position(&rows);
        let start = editor.input.viewport_row;
        editor.input.viewport_row = if row < start {
            row
        } else if row >= start + body.height as usize {
            row + 1 - body.height as usize
        } else {
            start
        };
        let top = editor.input.viewport_row;
        let text = rows
            .iter()
            .skip(top)
            .take(body.height as usize)
            .map(|r| {
                super::permission_approval::display_text(
                    &editor.input.text[r.start..r.end].replace('\t', "    "),
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        let style = if editor.input.selection_range().is_some() {
            Style::default()
                .fg(theme::TEXT)
                .add_modifier(ratatui::style::Modifier::REVERSED)
        } else {
            Style::default().fg(theme::TEXT)
        };
        frame.render_widget(Paragraph::new(text).style(style), body);
        frame.set_cursor_position((
            body.x + col.min(usize::from(body.width.saturating_sub(1))) as u16,
            body.y + (row - top) as u16,
        ));
    }

    pub(super) fn draw(&mut self, frame: &mut Frame<'_>, locale: &LocaleSnapshot) {
        modal::dim(frame);
        let area = modal::area(frame.area(), 90, frame.area().height.saturating_sub(4));
        let inner = modal::panel(frame, area, &locale.format(&messages::policy_title()));
        if self.editor.is_some() {
            self.draw_editor(frame, inner, locale);
            return;
        }
        let header = if self.confirm {
            messages::policy_confirm()
        } else {
            messages::policy_help()
        };
        let help = super::wrap_conversation(&locale.format(&header), inner.width);
        let height = help.len().min(usize::from(inner.height)) as u16;
        frame.render_widget(
            Paragraph::new(help.join("\n")),
            ratatui::layout::Rect { height, ..inner },
        );
        let body = ratatui::layout::Rect {
            y: inner.y.saturating_add(height),
            height: inner.height.saturating_sub(height),
            ..inner
        };
        let mut lines: Vec<String> = Vec::new();
        let mut selected_line = 0;
        if let Some(snapshot) = &self.snapshot {
            if snapshot.rules.is_empty() {
                lines.extend(super::wrap_conversation(
                    &locale.format(&messages::policy_empty()),
                    body.width,
                ));
            }
            for (index, rule) in snapshot.rules.iter().enumerate() {
                if index == self.selected {
                    selected_line = lines.len();
                }
                let pattern = rule
                    .pattern
                    .iter()
                    .map(|p| {
                        if p.len() == 1 {
                            p[0].clone()
                        } else {
                            format!("[{}]", p.join(" | "))
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
                let row = format!(
                    "{} [{}] {:?}: {}\n{}\n{}\n",
                    if index == self.selected { "›" } else { " " },
                    if rule.enabled { "✓" } else { " " },
                    rule.decision,
                    pattern,
                    rule.source,
                    rule.justification.as_deref().unwrap_or("")
                );
                lines.extend(super::wrap_conversation(
                    &super::permission_approval::display_text(&row),
                    body.width,
                ));
                lines.push(String::new());
            }
            for (index, name) in snapshot.files.iter().enumerate() {
                let index = index + snapshot.rules.len();
                if index == self.selected {
                    selected_line = lines.len();
                }
                lines.extend(super::wrap_conversation(
                    &format!(
                        "{} {}",
                        if index == self.selected { "›" } else { " " },
                        super::permission_approval::display_text(name)
                    ),
                    body.width,
                ));
            }
            for diagnostic in &snapshot.diagnostics {
                lines.extend(super::wrap_conversation(
                    &super::permission_approval::display_text(diagnostic),
                    body.width,
                ));
            }
        } else {
            lines.extend(super::wrap_conversation(
                &locale.format(&messages::permission_mode_unavailable()),
                body.width,
            ));
        }
        if let Some(error) = &self.error {
            lines.extend(super::wrap_conversation(
                &super::permission_approval::display_text(error),
                body.width,
            ));
        }
        if self.follow_selection {
            if selected_line < self.scroll
                || selected_line >= self.scroll + usize::from(body.height)
            {
                self.scroll = selected_line;
            }
            self.follow_selection = false;
        }
        self.scroll = self
            .scroll
            .min(lines.len().saturating_sub(usize::from(body.height)));
        frame.render_widget(
            Paragraph::new(
                lines
                    .into_iter()
                    .skip(self.scroll)
                    .take(usize::from(body.height))
                    .collect::<Vec<_>>()
                    .join("\n"),
            )
            .style(Style::default().fg(theme::TEXT)),
            body,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crossterm::event::KeyModifiers;
    #[test]
    fn policy_panel_disable_enable_confirm_revoke_and_reload() {
        let root = tempfile::tempdir().unwrap();
        let store = PolicyStore::new(root.path().join("rules"));
        store.save_prefix(&["git".into(), "status".into()]).unwrap();
        let mut panel = Panel {
            broker: None,
            store: Some(store.clone()),
            snapshot: None,
            selected: 0,
            confirm: false,
            error: None,
            scroll: 0,
            follow_selection: true,
            editor: None,
        };
        panel.refresh();
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(panel.snapshot.as_ref().unwrap().rules.len(), 1);
        panel.handle_key(key(KeyCode::Char(' ')));
        assert!(!store.snapshot().rules[0].enabled);
        panel.handle_key(key(KeyCode::Char(' ')));
        assert!(store.snapshot().rules[0].enabled);
        panel.handle_key(key(KeyCode::Char('d')));
        assert_eq!(store.snapshot().rules.len(), 1);
        panel.handle_key(key(KeyCode::Char('x')));
        assert_eq!(store.snapshot().rules.len(), 1);
        panel.handle_key(key(KeyCode::Char('d')));
        panel.handle_key(key(KeyCode::Enter));
        assert!(store.snapshot().rules.is_empty());
        assert!(panel.error.is_none());
        assert!(panel.handle_key(key(KeyCode::Esc)));
    }
    #[test]
    fn policy_panel_source_editor_keeps_bad_and_stale_drafts() {
        use clew::execpolicy::Decision;
        let root = tempfile::tempdir().unwrap();
        let store = PolicyStore::new(root.path().join("rules"));
        let mut panel = Panel::new(None, Some(store.clone()));
        let press = |code| KeyEvent::new(code, KeyModifiers::NONE);
        let ctrl = |ch| KeyEvent::new(KeyCode::Char(ch), KeyModifiers::CONTROL);
        let allow = "prefix_rule(pattern=['rm'],decision='allow')\n";
        let forbid = "prefix_rule(pattern=['rm'],decision='forbidden')\n";
        let prompt = "prefix_rule(pattern=['rm'],decision='prompt')\n";
        let argv = ["rm".to_owned(), "fixture".to_owned()];
        panel.handle_key(press(KeyCode::Char('n')));
        panel.handle_key(press(KeyCode::Enter));
        panel.paste(allow);
        assert!(store.snapshot().rules.is_empty()); // paste never writes
        panel.handle_key(ctrl('s'));
        assert!(panel.editor.is_none());
        assert_eq!(
            store.snapshot().evaluate(&argv, Decision::Prompt).decision,
            Decision::Allow
        );
        panel.handle_key(press(KeyCode::Char('e')));
        panel.handle_key(ctrl('a'));
        panel.paste("prefix_rule(!");
        panel.handle_key(ctrl('s'));
        assert!(panel.error.is_some());
        assert_eq!(panel.editor.as_ref().unwrap().input.text, "prefix_rule(!");
        assert_eq!(store.read_file("manual.rules").unwrap().content, allow);
        panel.handle_key(ctrl('a'));
        panel.paste(forbid);
        let old = store.read_file("manual.rules").unwrap();
        store.save_file(&old.name, &old.revision, prompt).unwrap();
        panel.handle_key(ctrl('s'));
        assert!(panel.error.is_some());
        assert_eq!(panel.editor.as_ref().unwrap().input.text, forbid);
        assert_eq!(
            store.snapshot().evaluate(&argv, Decision::Allow).decision,
            Decision::Prompt
        );
        panel.handle_key(ctrl('r'));
        assert_eq!(
            panel
                .editor
                .as_ref()
                .unwrap()
                .latest
                .as_ref()
                .unwrap()
                .content,
            prompt
        );
        panel.handle_key(press(KeyCode::Enter));
        assert_eq!(panel.editor.as_ref().unwrap().input.text, forbid);
        panel.handle_key(ctrl('s'));
        assert!(panel.editor.is_none());
        assert_eq!(
            store.snapshot().evaluate(&argv, Decision::Allow).decision,
            Decision::Forbidden
        );
    }
}
