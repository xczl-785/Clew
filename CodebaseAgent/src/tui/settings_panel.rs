//! Application settings UI. Model configuration and research tasks remain independent.
use super::*;
use codebase_agent::i18n::Message;

pub(super) struct SettingsPanel {
    pub language_page: bool,
    selected: usize,
    pub error: Option<Message>,
    rows: Vec<(Rect, usize)>,
    error_scroll: u16,
}
impl SettingsPanel {
    pub fn new(direct: bool, preference: &str) -> Self {
        let selected = codebase_agent::i18n::locales()
            .iter()
            .position(|locale| locale.id == preference)
            .map_or(0, |index| index + 1);
        Self {
            language_page: direct,
            selected,
            error: None,
            rows: Vec::new(),
            error_scroll: 0,
        }
    }
    pub fn handle_key(&mut self, key: KeyEvent) -> Option<UiAction> {
        if self.error.is_some() && matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            self.error_scroll = if key.code == KeyCode::PageUp {
                self.error_scroll.saturating_sub(1)
            } else {
                self.error_scroll.saturating_add(1)
            };
        } else if key.code == KeyCode::Esc {
            if self.language_page {
                self.language_page = false;
            } else {
                return None;
            }
        } else if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('r') {
            return Some(UiAction::ReloadLanguage);
        } else if !self.language_page && key.code == KeyCode::Enter {
            self.language_page = true;
        } else if self.language_page {
            let count = codebase_agent::i18n::locales().len() + 1;
            match key.code {
                KeyCode::Up => self.selected = self.selected.saturating_sub(1),
                KeyCode::Down => self.selected = (self.selected + 1).min(count - 1),
                KeyCode::Enter => {
                    return Some(UiAction::ChangeLanguage(if self.selected == 0 {
                        "auto".to_owned()
                    } else {
                        codebase_agent::i18n::locales()[self.selected - 1]
                            .id
                            .clone()
                    }));
                }
                _ => {}
            }
        }
        Some(UiAction::Continue)
    }
    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> UiAction {
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            if let Some((_, index)) = self.rows.iter().find(|(area, _)| {
                area.contains(ratatui::layout::Position::new(mouse.column, mouse.row))
            }) {
                self.selected = *index;
                return self
                    .handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE))
                    .unwrap_or(UiAction::Continue);
            }
        }
        UiAction::Continue
    }
}

pub(super) fn draw(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let locale = &state.locale;
    let panel = state.app_settings.as_mut().expect("settings open");
    modal::dim(frame);
    let screen = frame.area();
    let width = screen.width.saturating_sub(2).min(76);
    let height = screen.height.saturating_sub(2).min(16);
    let area = Rect::new(
        (screen.width - width) / 2,
        (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let title = if panel.language_page {
        locale.format(&messages::settings_language_title())
    } else {
        locale.format(&messages::settings_title())
    };
    let block = Block::default()
        .title(title)
        .borders(Borders::ALL)
        .style(Style::default().bg(theme::PANEL).fg(theme::TEXT));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    panel.rows.clear();
    let help_height = u16::from(inner.height > 0);
    let info_height = if inner.height >= 10 { 2 } else { 0 };
    let error_height = if panel.error.is_some() {
        inner
            .height
            .saturating_sub(info_height + help_height + 1)
            .min(3)
    } else {
        0
    };
    let body = Rect::new(
        inner.x,
        inner.y + info_height,
        inner.width,
        inner
            .height
            .saturating_sub(info_height + help_height + error_height),
    );
    if info_height > 0 {
        frame.render_widget(
            Paragraph::new(vec![
                Line::from(locale.format(&messages::settings_current(state.locale.id()))),
                Line::from(locale.format(&messages::settings_source(
                    locale.format(&state.language_source.message()),
                ))),
            ]),
            Rect::new(inner.x, inner.y, inner.width, info_height),
        );
    }
    let options = std::iter::once(("auto", locale.format(&messages::settings_follow_system())))
        .chain(
            codebase_agent::i18n::locales()
                .iter()
                .map(|value| (value.id.as_str(), value.name.clone())),
        )
        .collect::<Vec<_>>();
    if panel.language_page {
        let items = options
            .iter()
            .map(|(id, name)| {
                ListItem::new(format!(
                    "{} {}",
                    if *id == state.language_preference {
                        "●"
                    } else {
                        "○"
                    },
                    name
                ))
            })
            .collect::<Vec<_>>();
        let mut selected = ListState::default().with_selected(Some(panel.selected));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("> ")
                .highlight_style(Style::default().fg(theme::ACCENT)),
            body,
            &mut selected,
        );
        for index in selected.offset()..options.len() {
            let row = body.y + (index - selected.offset()) as u16;
            if row >= body.bottom() {
                break;
            }
            panel
                .rows
                .push((Rect::new(body.x, row, body.width, 1), index));
        }
    } else {
        panel
            .rows
            .push((Rect::new(body.x, body.y, body.width, 1), panel.selected));
        frame.render_widget(
            Paragraph::new(format!(
                "› {}",
                locale.format(&messages::settings_language_title())
            )),
            body,
        );
    }
    if let Some(error) = &panel.error {
        let wrapped = wrap_conversation(&locale.format(error), inner.width).join("\n");
        let max_scroll = wrapped
            .lines()
            .count()
            .saturating_sub(usize::from(error_height));
        panel.error_scroll = panel
            .error_scroll
            .min(max_scroll.min(u16::MAX as usize) as u16);
        frame.render_widget(
            Paragraph::new(wrapped)
                .scroll((panel.error_scroll, 0))
                .style(Style::default().fg(theme::ERROR))
                .wrap(ratatui::widgets::Wrap { trim: false }),
            Rect::new(inner.x, body.bottom(), inner.width, error_height),
        );
    }
    let help = if inner.width >= 60 {
        locale.format(&messages::settings_help())
    } else {
        "↵ / Esc".into()
    };
    frame.render_widget(
        Paragraph::new(help).style(Style::default().fg(theme::MUTED)),
        Rect::new(
            inner.x,
            inner.bottom().saturating_sub(help_height),
            inner.width,
            help_height,
        ),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::backend::TestBackend;
    #[tokio::test]
    async fn rapid_settings_escape_is_ordered_and_never_cancels_the_active_turn() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.running = true;
        state.input = "unchanged 草稿".to_owned().into();
        let cancellation = TurnCancellation::new();
        let active = Arc::new(Mutex::new(Some(cancellation.clone())));
        let (sender, source) = unbounded();
        let mut reader = EventReader::from_stream(source, active);
        for code in [KeyCode::F(8), KeyCode::Esc] {
            sender
                .unbounded_send(Ok(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))))
                .unwrap();
        }
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(matches!(state.handle_event(event), UiAction::Continue));
        assert!(state.app_settings.is_some());
        reader.acknowledge(state.app_settings.is_none());
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(!cancellation.is_cancelled());
        state.handle_event(event);
        reader.acknowledge(state.app_settings.is_none());
        assert!(state.app_settings.is_none());
        assert_eq!(state.input.text, "unchanged 草稿");
        assert!(!cancellation.is_cancelled());
        assert!(state.running);
        sender
            .unbounded_send(Ok(Event::Key(KeyEvent::new(
                KeyCode::Esc,
                KeyModifiers::NONE,
            ))))
            .unwrap();
        tokio::time::timeout(Duration::from_secs(1), async {
            while !cancellation.is_cancelled() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
    }
    #[test]
    fn settings_renders_all_autonyms_in_each_language_without_touching_content() {
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let mut state = TuiState::new(super::super::tests::metadata());
            state.locale = LocaleSnapshot::new(language).unwrap();
            state.app_settings = Some(SettingsPanel::new(true, "auto"));
            state
                .conversation
                .push("Agent\noriginal model content".into());
            let mut terminal = Terminal::new(TestBackend::new(90, 28)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let buffer = terminal.backend().buffer();
            let mut text = String::new();
            for y in 0..28 {
                let mut x = 0;
                while x < 90 {
                    let symbol = buffer[(x, y)].symbol();
                    text.push_str(symbol);
                    x += UnicodeWidthStr::width(symbol).max(1) as u16;
                }
            }
            for name in ["English", "简体中文", "繁體中文"] {
                assert!(text.contains(name), "{language}:{name}");
            }
            assert_eq!(
                state.conversation.messages.last().unwrap().source,
                "Agent\noriginal model content"
            );
        }
    }
}
