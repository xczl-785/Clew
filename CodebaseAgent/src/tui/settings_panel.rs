//! Application settings UI; each setting delegates persistence to its owning service.
use super::*;
use codebase_agent::i18n::Message;

pub(super) struct SettingsPanel {
    pub language_page: bool,
    selected: usize,
    menu_selected: usize,
    permission_default: Option<codebase_agent::approvals::ApprovalMode>,
    permission_panel: Option<permission_approval::PermissionModePanel>,
    feedback: Option<Message>,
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
            menu_selected: 0,
            permission_default: None,
            permission_panel: None,
            feedback: None,
            error: None,
            rows: Vec::new(),
            error_scroll: 0,
        }
    }
    pub fn with_permission_default(
        mut self,
        mode: Option<codebase_agent::approvals::ApprovalMode>,
    ) -> Self {
        self.permission_default = mode;
        self
    }

    pub fn permission_saved(
        &mut self,
        mode: codebase_agent::approvals::ApprovalMode,
        result: Result<(), Text>,
        locale: &LocaleSnapshot,
    ) {
        self.permission_panel = None;
        self.error_scroll = 0;
        match result {
            Ok(()) => {
                self.permission_default = Some(mode);
                self.error = None;
                self.feedback = Some(messages::settings_permission_saved(
                    permission_approval::mode_label(mode),
                ));
            }
            Err(error) => {
                self.feedback = None;
                self.error = Some(messages::settings_save_failed(locale.text(&error)));
            }
        }
    }

    pub fn handle_key(&mut self, key: KeyEvent) -> Option<UiAction> {
        if let Some(panel) = self.permission_panel.as_mut() {
            return Some(match panel.handle_key(key) {
                permission_approval::PermissionModeAction::Continue => UiAction::Continue,
                permission_approval::PermissionModeAction::Close => {
                    self.permission_panel = None;
                    UiAction::Continue
                }
                permission_approval::PermissionModeAction::Select(mode) => {
                    UiAction::ChangeGlobalPermission(mode)
                }
            });
        }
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
        } else if !self.language_page {
            match key.code {
                KeyCode::Up => self.menu_selected = self.menu_selected.saturating_sub(1),
                KeyCode::Down => self.menu_selected = (self.menu_selected + 1).min(1),
                KeyCode::Enter if self.menu_selected == 0 => {
                    self.language_page = true;
                    self.error = None;
                    self.feedback = None;
                }
                KeyCode::Enter => {
                    self.feedback = None;
                    self.error = None;
                    if let Some(mode) = self.permission_default {
                        self.permission_panel = Some(
                            permission_approval::PermissionModePanel::for_global_default(mode),
                        );
                    } else {
                        self.error = Some(messages::permission_mode_unavailable());
                    }
                }
                _ => {}
            }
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
        if self.permission_panel.is_some() {
            return UiAction::Continue;
        }
        if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
            if let Some((_, index)) = self.rows.iter().find(|(area, _)| {
                area.contains(ratatui::layout::Position::new(mouse.column, mouse.row))
            }) {
                if self.language_page {
                    self.selected = *index;
                } else {
                    self.menu_selected = *index;
                }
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
    if let Some(permission_panel) = panel.permission_panel.as_mut() {
        permission_panel.draw(frame, locale);
        return;
    }
    modal::dim(frame);
    let screen = frame.area();
    let width = screen.width.saturating_sub(2).min(76);
    let padding = if panel.language_page {
        width.saturating_sub(10).min(4) / 2
    } else {
        0
    };
    let content_width = width.saturating_sub(2 + padding * 2);
    let error_lines = panel
        .error
        .as_ref()
        .or(panel.feedback.as_ref())
        .map(|error| wrap_conversation(&locale.format(error), content_width))
        .unwrap_or_default();
    let option_count = (codebase_agent::i18n::locales().len() + 1).min(u16::MAX as usize) as u16;
    let desired_error = error_lines.len().min(3) as u16;
    let desired_height = if panel.language_page {
        option_count.saturating_add(7 + desired_error)
    } else {
        16
    };
    let height = screen.height.saturating_sub(2).min(desired_height);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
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
        .padding(Padding::horizontal(padding))
        .style(Style::default().bg(theme::PANEL).fg(theme::TEXT));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    panel.rows.clear();
    let help_height = u16::from(inner.height > 0);
    let (info_height, body_height, error_height, info_gap, footer_gap) = if panel.language_page {
        // Reserve an actionable option, feedback and help before spending rows on
        // metadata or decoration. A scrolled list keeps the selected option visible.
        let minimum_error = u16::from(desired_error > 0 && inner.height >= 3);
        let body_height =
            option_count.min(inner.height.saturating_sub(help_height + minimum_error));
        let remaining = inner
            .height
            .saturating_sub(help_height + minimum_error + body_height);
        let info_height = if remaining >= 2 { 2 } else { 0 };
        let remaining = remaining - info_height;
        let error_height =
            minimum_error + desired_error.saturating_sub(minimum_error).min(remaining);
        let remaining = remaining - (error_height - minimum_error);
        let info_gap = u16::from(info_height > 0 && remaining > 0);
        let footer_gap = u16::from(remaining > info_gap);
        (info_height, body_height, error_height, info_gap, footer_gap)
    } else {
        let info_height = if inner.height >= 10 { 2 } else { 0 };
        let error_height = if panel.error.is_some() || panel.feedback.is_some() {
            inner
                .height
                .saturating_sub(info_height + help_height + 1)
                .min(3)
        } else {
            0
        };
        (
            info_height,
            inner
                .height
                .saturating_sub(info_height + help_height + error_height),
            error_height,
            0,
            0,
        )
    };
    let body = Rect::new(
        inner.x,
        inner.y + info_height + info_gap,
        inner.width,
        body_height,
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
    } else if body.height > 0 && body.width > 0 {
        let items = [
            messages::settings_language_title(),
            messages::settings_permission_title(),
        ]
        .iter()
        .map(|message| ListItem::new(locale.format(message)))
        .collect::<Vec<_>>();
        let mut selected = ListState::default().with_selected(Some(panel.menu_selected));
        frame.render_stateful_widget(
            List::new(items)
                .highlight_symbol("› ")
                .highlight_style(Style::default().fg(theme::ACCENT)),
            body,
            &mut selected,
        );
        for index in selected.offset()..2 {
            let row = body.y + (index - selected.offset()) as u16;
            if row >= body.bottom() {
                break;
            }
            panel
                .rows
                .push((Rect::new(body.x, row, body.width, 1), index));
        }
    }
    if panel.error.is_some() || panel.feedback.is_some() {
        let max_scroll = error_lines.len().saturating_sub(usize::from(error_height));
        panel.error_scroll = panel
            .error_scroll
            .min(max_scroll.min(u16::MAX as usize) as u16);
        frame.render_widget(
            Paragraph::new(error_lines.join("\n"))
                .scroll((panel.error_scroll, 0))
                .style(Style::default().fg(if panel.error.is_some() {
                    theme::ERROR
                } else {
                    theme::ACCENT
                })),
            Rect::new(
                inner.x,
                body.bottom() + footer_gap,
                inner.width,
                error_height,
            ),
        );
    }
    let help = if inner.width >= 60 {
        locale.format(&messages::settings_help())
    } else if panel.language_page && inner.width < 7 {
        "Esc".into()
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

    #[test]
    fn settings_second_entry_does_not_open_language_page() {
        let mut panel = SettingsPanel::new(false, "auto")
            .with_permission_default(Some(codebase_agent::approvals::ApprovalMode::Ask));
        panel.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
        panel.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(
            !panel.language_page,
            "the second entry is global permissions"
        );
        assert!(panel.permission_panel.is_some());
        assert!(matches!(
            panel.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            Some(UiAction::ChangeGlobalPermission(
                codebase_agent::approvals::ApprovalMode::Ask
            ))
        ));
    }

    #[test]
    fn global_permission_panel_allows_auto_and_requires_full_confirmation_in_each_language() {
        use codebase_agent::approvals::ApprovalMode;
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let mut state = TuiState::new(super::super::tests::metadata());
            state.locale = LocaleSnapshot::new(language).unwrap();
            let mut panel =
                SettingsPanel::new(false, "auto").with_permission_default(Some(ApprovalMode::Ask));
            for code in [KeyCode::Down, KeyCode::Enter, KeyCode::Down] {
                panel.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
            }
            assert!(matches!(
                panel.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                Some(UiAction::ChangeGlobalPermission(ApprovalMode::Auto))
            ));
            panel.handle_key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE));
            assert!(matches!(
                panel.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                Some(UiAction::Continue)
            ));
            state.app_settings = Some(panel);
            let mut terminal = Terminal::new(TestBackend::new(80, 28)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let text = screen_text(&terminal);
            assert!(text.contains(&state.locale.format(&messages::settings_permission_title())));
            let panel = state.app_settings.as_mut().unwrap();
            assert!(matches!(
                panel.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE)),
                Some(UiAction::Continue)
            ));
            assert!(matches!(
                panel.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                Some(UiAction::Continue)
            ));
            assert!(matches!(
                panel.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
                Some(UiAction::ChangeGlobalPermission(ApprovalMode::FullAccess))
            ));
        }
    }

    #[test]
    fn returning_from_language_keeps_global_entry_clickable_in_short_windows() {
        use codebase_agent::approvals::ApprovalMode;
        for (width, height) in [(40, 12), (80, 28)] {
            let mut state = TuiState::new(super::super::tests::metadata());
            let mut panel =
                SettingsPanel::new(true, "auto").with_permission_default(Some(ApprovalMode::Ask));
            panel.handle_key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE));
            state.app_settings = Some(panel);
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            let panel = state.app_settings.as_mut().unwrap();
            let area = panel.rows.iter().find(|(_, index)| *index == 1).unwrap().0;
            panel.handle_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Left),
                column: area.x,
                row: area.y,
                modifiers: KeyModifiers::NONE,
            });
            assert!(panel.permission_panel.is_some());
            terminal.draw(|frame| draw(frame, &mut state)).unwrap();
            assert!(
                screen_text(&terminal)
                    .contains(&state.locale.format(&messages::settings_permission_title()))
            );
        }
    }

    fn screen_text(terminal: &Terminal<TestBackend>) -> String {
        let buffer = terminal.backend().buffer();
        let mut text = String::new();
        for y in buffer.area.y..buffer.area.bottom() {
            let mut x = buffer.area.x;
            while x < buffer.area.right() {
                let symbol = buffer[(x, y)].symbol();
                text.push_str(symbol);
                x += UnicodeWidthStr::width(symbol).max(1) as u16;
            }
            text.push('\n');
        }
        text
    }

    #[test]
    fn language_panel_sizes_to_content_and_clicks_only_visible_options() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            for (width, height) in [(100, 32), (40, 24)] {
                let mut state = TuiState::new(super::super::tests::metadata());
                state.locale = LocaleSnapshot::new(language).unwrap();
                state.app_settings = Some(SettingsPanel::new(true, "auto"));
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let text = screen_text(&terminal);
                assert!(text.contains(&state.locale.format(&messages::settings_current(language))));
                assert!(
                    text.contains(&state.locale.format(&messages::settings_source(
                        state.locale.format(&state.language_source.message()),
                    )))
                );
                let panel = state.app_settings.as_mut().unwrap();
                assert_eq!(panel.rows.len(), 4);
                let left = (width - width.saturating_sub(2).min(76)) / 2 + 3;
                let top = (height - 11) / 2;
                assert_eq!(
                    panel.rows[0].0,
                    Rect::new(left, top + 4, width.saturating_sub(2).min(76) - 6, 1)
                );
                assert_eq!(panel.rows[3].0.y, top + 7);
                for gap in [top + 3, top + 8] {
                    assert_eq!(terminal.backend().buffer()[(left, gap)].symbol(), " ");
                    assert!(matches!(
                        panel.handle_mouse(MouseEvent {
                            kind: MouseEventKind::Down(MouseButton::Left),
                            column: left,
                            row: gap,
                            modifiers: KeyModifiers::NONE,
                        }),
                        UiAction::Continue
                    ));
                }
                let (area, index) = panel.rows[3];
                let action = panel.handle_mouse(MouseEvent {
                    kind: MouseEventKind::Down(MouseButton::Left),
                    column: area.x,
                    row: area.y,
                    modifiers: KeyModifiers::NONE,
                });
                assert!(matches!(action, UiAction::ChangeLanguage(id)
                    if id == codebase_agent::i18n::locales()[index - 1].id));
            }
        }
    }

    #[test]
    fn language_panel_keeps_selection_and_scrollable_errors_in_low_windows() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            for (width, height, visible_errors) in
                [(12, 9, 1), (40, 9, 1), (40, 12, 1), (100, 24, 3)]
            {
                let mut state = TuiState::new(super::super::tests::metadata());
                state.locale = LocaleSnapshot::new(language).unwrap();
                state.input = "draft remains".to_owned().into();
                let mut panel = SettingsPanel::new(true, "auto");
                panel.selected = 3;
                panel.error = Some(messages::settings_save_failed(format!(
                    "{} END",
                    "detail ".repeat(50)
                )));
                state.app_settings = Some(panel);
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let panel = state.app_settings.as_mut().unwrap();
                assert!(panel.rows.iter().any(|(_, index)| *index == 3));
                assert!(
                    panel
                        .rows
                        .iter()
                        .all(|(area, _)| area.height == 1 && area.bottom() < height)
                );
                for _ in 0..1000 {
                    panel.handle_key(KeyEvent::new(KeyCode::PageDown, KeyModifiers::NONE));
                }
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let panel = state.app_settings.as_ref().unwrap();
                let panel_width = width.saturating_sub(2).min(76);
                let padding = panel_width.saturating_sub(10).min(4) / 2;
                let content_width = panel_width - 2 - padding * 2;
                let error_lines = wrap_conversation(
                    &state.locale.format(panel.error.as_ref().unwrap()),
                    content_width,
                );
                assert_eq!(
                    usize::from(panel.error_scroll),
                    error_lines.len() - visible_errors
                );
                let panel_height = height.saturating_sub(2).min(14);
                let last_error_row = (height - panel_height) / 2 + panel_height - 3;
                let left = (width - panel_width) / 2 + 1 + padding;
                for (index, expected) in error_lines.iter().rev().take(visible_errors).enumerate() {
                    let actual = (left..left + content_width)
                        .map(|x| {
                            terminal.backend().buffer()[(x, last_error_row - index as u16)].symbol()
                        })
                        .collect::<String>();
                    assert_eq!(
                        actual.trim_end(),
                        expected.trim_end(),
                        "{language} {width}x{height} error tail"
                    );
                }
                assert_eq!(panel.selected, 3);
                let selected_area = panel.rows.iter().find(|(_, index)| *index == 3).unwrap().0;
                let mut selected_text = String::new();
                let mut x = selected_area.x;
                while x < selected_area.right() {
                    let symbol = terminal.backend().buffer()[(x, selected_area.y)].symbol();
                    selected_text.push_str(symbol);
                    x += UnicodeWidthStr::width(symbol).max(1) as u16;
                }
                let name = &codebase_agent::i18n::locales()[2].name;
                let visible_name = name.chars().take(2).collect::<String>();
                assert!(!visible_name.is_empty());
                assert!(
                    selected_text.contains(&visible_name),
                    "{language} {width}x{height}: {selected_text}"
                );
                assert!(panel.error_scroll > 0);
                assert_eq!(state.input.text, "draft remains");
                assert!(screen_text(&terminal).contains("Esc"));
            }
        }
    }

    #[tokio::test]
    async fn rapid_settings_escape_is_ordered_and_never_cancels_the_active_turn() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.running = true;
        state.input = "/settings".to_owned().into();
        let cancellation = TurnCancellation::new();
        let active = Arc::new(Mutex::new(Some(cancellation.clone())));
        let (sender, source) = unbounded();
        let mut reader = EventReader::from_stream(source, active);
        for code in [KeyCode::Enter, KeyCode::Esc] {
            sender
                .unbounded_send(Ok(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))))
                .unwrap();
        }
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(matches!(state.handle_event(event), UiAction::Continue));
        assert!(state.app_settings.is_some());
        reader.acknowledge(state.escape_cancels_turn());
        let event = reader.events.next().await.unwrap().unwrap();
        assert!(!cancellation.is_cancelled());
        state.handle_event(event);
        reader.acknowledge(state.escape_cancels_turn());
        assert!(state.app_settings.is_none());
        assert!(state.input.text.is_empty());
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
