//! Same private memory store as the Agent/Desktop; only user gestures promote.
use super::*;
use std::path::Path;

use clew::project_memory::{MemoryRequest, MemoryStore, MemoryView};
use ratatui::widgets::Paragraph;
use serde_json::Value;

pub(super) struct Panel {
    store: MemoryStore,
    view: MemoryView,
    selected: usize,
    name: String,
    editor: Option<InputEditor>,
    version: Option<String>,
    preview: Option<Value>,
    notice: Text,
    scroll: u16,
    width: usize,
}
impl Panel {
    pub fn new(store: MemoryStore) -> Result<Self, &'static str> {
        let view = store.view()?;
        Ok(Self {
            store,
            view,
            selected: 0,
            name: String::new(),
            editor: None,
            version: None,
            preview: None,
            notice: Text::default(),
            scroll: 0,
            width: 70,
        })
    }
    fn load(&mut self, name: String) -> Result<(), &'static str> {
        let mut offset = 0;
        let mut text = String::new();
        let mut version = None;
        loop {
            let result = self.store.execute(
                MemoryRequest::Read {
                    name: name.clone(),
                    offset,
                },
                false,
            )?;
            let next_version = result["version"].as_str().map(str::to_owned);
            if version.is_some() && version != next_version {
                return Err("memory_version_conflict");
            }
            version = next_version;
            text.push_str(result["content"].as_str().unwrap_or(""));
            match result["nextOffset"].as_u64() {
                Some(next) => offset = next as usize,
                None => break,
            }
        }
        self.name = name;
        self.editor = Some(text.into());
        self.version = version;
        self.scroll = 0;
        Ok(())
    }
    fn run(&mut self, key: KeyEvent) -> Result<bool, &'static str> {
        if let Some(preview) = self.preview.as_ref() {
            match key.code {
                KeyCode::Esc => {
                    self.preview = None;
                    self.scroll = 0;
                }
                KeyCode::Char('y') => {
                    self.store.execute(
                        MemoryRequest::ConfirmPromote {
                            name: self.name.clone(),
                            version: preview["version"].as_str().unwrap().into(),
                        },
                        false,
                    )?;
                    self.preview = None;
                    self.notice = messages::memory_promoted().into();
                    self.scroll = 0;
                }
                KeyCode::Down | KeyCode::PageDown => self.scroll = self.scroll.saturating_add(5),
                KeyCode::Up | KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(5),
                _ => {}
            }
            return Ok(false);
        }
        if self.editor.is_some() {
            if key.modifiers.contains(KeyModifiers::CONTROL) {
                match key.code {
                    KeyCode::Char('s') => {
                        let content = self.editor.as_ref().unwrap().expanded_text();
                        let receipt = self.store.execute(
                            MemoryRequest::Write {
                                name: self.name.clone(),
                                content,
                                version: self.version.clone(),
                            },
                            false,
                        )?;
                        self.view = self.store.view()?;
                        self.load(self.name.clone())?;
                        self.notice = if receipt["indexWarning"].is_string() {
                            messages::memory_saved_index_warning().into()
                        } else {
                            messages::memory_saved().into()
                        };
                    }
                    KeyCode::Char('d') => {
                        let receipt = self.store.execute(
                            MemoryRequest::Delete {
                                name: self.name.clone(),
                                version: self.version.clone().ok_or("memory_not_found")?,
                            },
                            false,
                        )?;
                        self.view = self.store.view()?;
                        self.editor = None;
                        self.notice = if receipt["indexWarning"].is_string() {
                            messages::memory_deleted_index_warning().into()
                        } else {
                            messages::memory_deleted().into()
                        };
                    }
                    KeyCode::Char('p') => {
                        self.preview = Some(self.store.execute(
                            MemoryRequest::PreviewPromote {
                                name: self.name.clone(),
                            },
                            false,
                        )?);
                        self.scroll = 0;
                    }
                    _ => {}
                }
            } else {
                match key.code {
                    KeyCode::Esc => {
                        self.editor = None;
                        self.scroll = 0;
                    }
                    KeyCode::Char(c) => self.editor.as_mut().unwrap().insert(&c.to_string()),
                    KeyCode::Enter => self.editor.as_mut().unwrap().insert("\n"),
                    other => self.editor.as_mut().unwrap().edit_key(other, self.width),
                }
            }
            return Ok(false);
        }
        match key.code {
            KeyCode::Esc => return Ok(true),
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(self.view.files.len().saturating_sub(1))
            }
            KeyCode::Enter => {
                if let Some(file) = self.view.files.get(self.selected) {
                    self.load(file.name.clone())?;
                }
            }
            KeyCode::Char('i') => self.load("MEMORY.md".into())?,
            KeyCode::Char('a') => {
                self.store.execute(
                    MemoryRequest::SetEnabled {
                        enabled: !self.view.enabled,
                    },
                    false,
                )?;
                self.view = self.store.view()?;
            }
            KeyCode::Char('r') => self.view = self.store.view()?,
            _ => {}
        }
        Ok(false)
    }
    pub fn key(&mut self, key: KeyEvent) -> bool {
        match self.run(key) {
            Ok(close) => close,
            Err(error) => {
                self.notice = error.into();
                false
            }
        }
    }
    pub fn paste(&mut self, text: &str) {
        if self.preview.is_none()
            && let Some(editor) = self.editor.as_mut()
        {
            editor.insert(text);
        }
    }
    pub fn draw(&mut self, frame: &mut ratatui::Frame<'_>, locale: &LocaleSnapshot) {
        modal::dim(frame);
        let area = modal::area(frame.area(), 100, 32);
        let inner = modal::panel(
            frame,
            area,
            &format!("{} /memory", locale.format(&messages::memory_command())),
        );
        self.width = inner.width as usize;
        let (help, body) = if let Some(preview) = &self.preview {
            (
                locale.format(&messages::memory_preview_help()),
                format!(
                    "{}\n\n{}",
                    preview["target"].as_str().unwrap_or(""),
                    preview["content"].as_str().unwrap_or("")
                ),
            )
        } else if let Some(editor) = &self.editor {
            let rows = editor.rows(self.width.max(1));
            let (row, _) = editor.position(&rows);
            let available = inner.height.saturating_sub(5) as usize;
            if row < self.scroll as usize {
                self.scroll = row as u16;
            } else if row >= self.scroll as usize + available {
                self.scroll = row.saturating_sub(available.saturating_sub(1)) as u16;
            }
            (
                format!(
                    "{} · {}",
                    self.name,
                    locale.format(&messages::memory_edit_help())
                ),
                editor.expanded_text(),
            )
        } else {
            let mut lines = vec![
                format!(
                    "{} · {}",
                    locale.format(&if self.view.enabled {
                        messages::memory_enabled()
                    } else {
                        messages::memory_disabled()
                    }),
                    locale.format(&messages::memory_list_help())
                ),
                self.view.directory.clone(),
                locale.format(&messages::memory_boundary()),
            ];
            if self.view.index_needs_cleanup {
                lines.push(locale.format(&messages::memory_cleanup()));
            }
            lines.extend(self.view.notices.clone());
            self.selected = self.selected.min(self.view.files.len().saturating_sub(1));
            let header_rows = lines
                .iter()
                .map(|line| {
                    unicode_width::UnicodeWidthStr::width(line.as_str())
                        .div_ceil(self.width.max(1))
                        .max(1)
                })
                .sum::<usize>();
            let selected_row = header_rows + self.selected;
            let visible = inner.height.saturating_sub(4) as usize;
            if selected_row < self.scroll as usize {
                self.scroll = selected_row as u16;
            } else if selected_row >= self.scroll as usize + visible {
                self.scroll = selected_row.saturating_sub(visible.saturating_sub(1)) as u16;
            }
            for (i, file) in self.view.files.iter().enumerate() {
                lines.push(format!(
                    "{} {} ({} bytes)",
                    if i == self.selected { "▶" } else { " " },
                    file.name,
                    file.bytes
                ));
            }
            (locale.format(&messages::memory_help()), lines.join("\n"))
        };
        frame.render_widget(
            Paragraph::new(help),
            Rect::new(inner.x, inner.y, inner.width, 2),
        );
        let body_area = Rect::new(
            inner.x,
            inner.y + 2,
            inner.width,
            inner.height.saturating_sub(4),
        );
        frame.render_widget(
            Paragraph::new(body)
                .wrap(ratatui::widgets::Wrap { trim: false })
                .scroll((self.scroll, 0)),
            body_area,
        );
        frame.render_widget(
            Paragraph::new(locale.text(&self.notice)),
            Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1),
        );
        if self.preview.is_none()
            && let Some(editor) = &self.editor
        {
            let rows = editor.rows(self.width.max(1));
            let (row, col) = editor.position(&rows);
            let y = body_area.y + (row as u16).saturating_sub(self.scroll);
            if y < body_area.bottom() {
                frame.set_cursor_position((body_area.x + col as u16, y));
            }
        }
    }
}
impl TuiState {
    pub(super) fn open_memory(&mut self, managed: Option<&ManagedTuiContext>) {
        let result = (|| {
            let context = managed.ok_or("memory_unavailable")?;
            let root = context
                .catalog
                .workspace_dir()
                .parent()
                .and_then(Path::parent)
                .ok_or("memory_unavailable")?;
            let store = MemoryStore::new(
                &clew::local_data_root::LocalDataRoot::new(root),
                context.catalog.repository().root(),
            )?;
            Panel::new(store)
        })();
        match result {
            Ok(panel) => self.memory_panel = Some(panel),
            Err(error) => self.notify_local(LocalNotice::UrgentError(Text::from(error.to_owned()))),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn memory_panel_user_path_edit_toggle_preview_confirm_and_cancel() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let store = MemoryStore::new(
            &clew::local_data_root::LocalDataRoot::new(tmp.path().join("app")),
            &repo,
        )
        .unwrap();
        let mut panel = Panel::new(store.clone()).unwrap();
        let key = |c| KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE);
        assert!(!panel.key(key('i')));
        panel.paste("Run tests serially");
        panel.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        assert!(store.context().contains("serially"));
        panel.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        assert!(panel.preview.is_some());
        assert!(!repo.join("AGENTS.md").exists());
        panel.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        assert!(panel.preview.is_none());
        assert!(!repo.join("AGENTS.md").exists());
        panel.key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::CONTROL));
        panel.key(key('y'));
        assert!(repo.join("AGENTS.md").exists());
        panel.key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
        panel.key(key('a'));
        assert!(!store.enabled().unwrap());
        let backend = ratatui::backend::TestBackend::new(100, 32);
        let mut terminal = ratatui::Terminal::new(backend).unwrap();
        terminal
            .draw(|frame| panel.draw(frame, &LocaleSnapshot::new("en").unwrap()))
            .unwrap();
        let screen = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .map(|c| c.symbol())
            .collect::<String>();
        assert!(screen.contains("MEMORY.md"));
    }
}

#[cfg(test)]
mod index_warning_tests {
    use super::*;
    #[test]
    fn committed_topic_save_and_delete_show_partial_index_result() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        std::fs::create_dir(&repo).unwrap();
        let store = MemoryStore::new(
            &clew::local_data_root::LocalDataRoot::new(tmp.path().join("app")),
            &repo,
        )
        .unwrap();
        store
            .execute(
                MemoryRequest::Write {
                    name: "topic.md".into(),
                    content: "existing".into(),
                    version: None,
                },
                false,
            )
            .unwrap();
        std::fs::write(store.directory().join("MEMORY.md"), [255]).unwrap();
        let mut panel = Panel::new(store.clone()).unwrap();
        panel.load("topic.md".into()).unwrap();
        panel.paste("new");
        panel.key(KeyEvent::new(KeyCode::Char('s'), KeyModifiers::CONTROL));
        let locale = LocaleSnapshot::new("en").unwrap();
        assert_eq!(
            locale.text(&panel.notice),
            locale.format(&messages::memory_saved_index_warning())
        );
        assert!(
            std::fs::read_to_string(store.directory().join("topic.md"))
                .unwrap()
                .contains("new")
        );
        panel.key(KeyEvent::new(KeyCode::Char('d'), KeyModifiers::CONTROL));
        assert_eq!(
            locale.text(&panel.notice),
            locale.format(&messages::memory_deleted_index_warning())
        );
        assert!(!store.directory().join("topic.md").exists());
    }
}
