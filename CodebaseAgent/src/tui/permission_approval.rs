//! Approval presentation owns selection, never the authority to execute an action.
use super::{modal, theme, wrap_conversation};
use codebase_agent::{
    approvals::{ApprovalBroker, ApprovalMode, ApprovalRequest, Decision},
    i18n::{LocaleSnapshot, Message, messages},
};
use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, MouseButton, MouseEvent, MouseEventKind};
use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::Line,
    widgets::Paragraph,
};

pub(super) struct PermissionApprovalPanel {
    broker: ApprovalBroker,
    requests: Vec<ApprovalRequest>,
    current: Option<u64>,
    selected: usize,
    scroll: usize,
    last_detail_height: usize,
    last_max_scroll: usize,
    error: Option<Message>,
    rows: Vec<(Rect, usize)>,
}

impl PermissionApprovalPanel {
    pub(super) fn new(broker: ApprovalBroker) -> Self {
        Self {
            broker,
            requests: Vec::new(),
            current: None,
            selected: 2,
            scroll: 0,
            last_detail_height: 1,
            last_max_scroll: 0,
            error: None,
            rows: Vec::new(),
        }
    }

    /// Refresh before routing input so an expired request cannot consume a response.
    pub(super) fn sync(&mut self) -> bool {
        let next = self.broker.pending();
        let changed = next != self.requests;
        self.requests = next;
        if !self
            .requests
            .iter()
            .any(|request| Some(request.request_id) == self.current)
        {
            self.current = self.requests.first().map(|request| request.request_id);
            self.reset_selection();
        }
        changed
    }

    pub(super) fn is_open(&self) -> bool {
        self.current.is_some()
    }

    fn reset_selection(&mut self) {
        self.selected = 2;
        self.scroll = 0;
        self.error = None;
        self.rows.clear();
    }

    fn request(&self) -> Option<&ApprovalRequest> {
        self.requests
            .iter()
            .find(|request| Some(request.request_id) == self.current)
    }

    fn respond(&mut self, decision: Decision) {
        let Some(id) = self.current else { return };
        if self.broker.respond(id, decision).is_err() {
            self.error = Some(messages::approval_response_stale());
        }
        self.sync();
    }

    /// True means the modal consumed the key; none of its text enters the composer.
    pub(super) fn handle_key(&mut self, key: KeyEvent) -> bool {
        self.sync();
        let Some(request) = self.request() else {
            return false;
        };
        let manual = request.mode == ApprovalMode::Ask;
        let id = request.request_id;
        if key.kind != KeyEventKind::Press {
            return true;
        }
        match key.code {
            KeyCode::Esc => {
                if manual {
                    self.respond(Decision::Abort);
                } else {
                    if self.broker.cancel_request(id).is_err() {
                        self.error = Some(messages::approval_response_stale());
                    }
                    self.sync();
                }
            }
            KeyCode::Tab | KeyCode::BackTab => {
                let index = self
                    .requests
                    .iter()
                    .position(|r| r.request_id == id)
                    .unwrap();
                let len = self.requests.len();
                let next = if key.code == KeyCode::BackTab {
                    (index + len - 1) % len
                } else {
                    (index + 1) % len
                };
                self.current = Some(self.requests[next].request_id);
                self.reset_selection();
            }
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(self.last_detail_height),
            KeyCode::PageDown => {
                self.scroll = self
                    .scroll
                    .saturating_add(self.last_detail_height)
                    .min(self.last_max_scroll)
            }
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = self.last_max_scroll,
            KeyCode::Up if manual => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down if manual => self.selected = (self.selected + 1).min(3),
            KeyCode::Enter if manual => self.respond(selection_decision(self.selected)),
            _ => {}
        }
        true
    }

    pub(super) fn handle_mouse(&mut self, event: MouseEvent) -> bool {
        self.sync();
        if !self.is_open() {
            return false;
        }
        match event.kind {
            MouseEventKind::ScrollUp => self.scroll = self.scroll.saturating_sub(2),
            MouseEventKind::ScrollDown => {
                self.scroll = self.scroll.saturating_add(2).min(self.last_max_scroll)
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some((_, index)) = self.rows.iter().find(|(rect, _)| {
                    rect.contains(ratatui::layout::Position::new(event.column, event.row))
                }) {
                    self.selected = *index;
                    self.respond(selection_decision(self.selected));
                }
            }
            _ => {}
        }
        true
    }

    pub(super) fn draw(&mut self, frame: &mut Frame<'_>, locale: &LocaleSnapshot) {
        let Some(request) = self.request().cloned() else {
            return;
        };
        modal::dim(frame);
        let area = modal::area(frame.area(), 94, 28);
        let inner = modal::panel(frame, area, &locale.format(&messages::approval_title()));
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let manual = request.mode == ApprovalMode::Ask;
        let help = locale.format(&if manual {
            messages::approval_help()
        } else {
            messages::approval_review_help()
        });
        let help_lines = wrap_conversation(&help, inner.width);
        let help_height = help_lines
            .len()
            .min(usize::from(inner.height.saturating_sub(2).max(1)))
            as u16;
        let choice_lines = (0..4)
            .map(|index| {
                wrap_conversation(
                    &format!(
                        "{} {}",
                        if index == self.selected { "›" } else { " " },
                        locale.format(&choice_label(index))
                    ),
                    inner.width,
                )
            })
            .collect::<Vec<_>>();
        let review_lines =
            wrap_conversation(&locale.format(&messages::approval_reviewing()), inner.width);
        let all_choice_height = choice_lines.iter().map(Vec::len).sum::<usize>();
        let show_all_choices = manual
            && usize::from(inner.height.saturating_sub(help_height)) >= all_choice_height + 3;
        let desired_options = if manual {
            if show_all_choices {
                all_choice_height
            } else {
                choice_lines[self.selected].len()
            }
        } else {
            review_lines.len()
        };
        let option_height =
            desired_options.min(usize::from(inner.height.saturating_sub(help_height + 1))) as u16;
        let detail_height = inner.height.saturating_sub(help_height + option_height);
        let detail = Rect::new(inner.x, inner.y, inner.width, detail_height);
        let index = self
            .requests
            .iter()
            .position(|r| r.request_id == request.request_id)
            .unwrap();
        let mut content = vec![
            locale.format(&messages::approval_request(
                self.requests.len() as u64,
                index as u64 + 1,
            )),
            locale.format(&messages::approval_origin(
                &request.identity.session_id,
                &request.identity.thread_id,
            )),
            locale.format(&messages::approval_causality(
                request.identity.call_id,
                request.identity.step,
                request.identity.turn,
            )),
            locale.format(&messages::approval_action(request.action.tool_name())),
        ];
        if request.action.additional_permissions() {
            content.push(locale.format(&messages::approval_extra_permissions()));
        }
        if let Some(reason) = request.action.reason() {
            content.push(locale.format(&messages::approval_reason(reason)));
        }
        content.push(
            serde_json::to_string_pretty(request.action.arguments())
                .expect("JSON value serializes"),
        );
        if let Some(error) = &self.error {
            content.push(locale.format(error));
        }
        let text = content
            .join("\n")
            .chars()
            .map(|ch| {
                if ch == '\n' || ch == '\t' || !ch.is_control() {
                    ch
                } else {
                    '�'
                }
            })
            .collect::<String>();
        let wrapped = wrap_conversation(&text, detail.width);
        self.last_detail_height = usize::from(detail_height).max(1);
        self.last_max_scroll = wrapped.len().saturating_sub(usize::from(detail_height));
        self.scroll = self.scroll.min(self.last_max_scroll);
        frame.render_widget(
            Paragraph::new(
                wrapped
                    .into_iter()
                    .skip(self.scroll)
                    .take(usize::from(detail_height))
                    .map(Line::from)
                    .collect::<Vec<_>>(),
            )
            .style(Style::default().fg(theme::TEXT)),
            detail,
        );
        self.rows.clear();
        let options_top = inner.y + detail_height;
        if manual {
            let mut row = options_top;
            let options_end = options_top + option_height;
            let choices = if show_all_choices {
                0..4
            } else {
                self.selected..self.selected + 1
            };
            for index in choices {
                let height = choice_lines[index]
                    .len()
                    .min(usize::from(options_end.saturating_sub(row)))
                    as u16;
                if height == 0 {
                    break;
                }
                let rect = Rect::new(inner.x, row, inner.width, height);
                let selected = index == self.selected;
                frame.render_widget(
                    Paragraph::new(
                        choice_lines[index]
                            .iter()
                            .cloned()
                            .map(Line::from)
                            .collect::<Vec<_>>(),
                    )
                    .style(if selected {
                        Style::default()
                            .fg(theme::ACCENT)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        Style::default().fg(theme::TEXT)
                    }),
                    rect,
                );
                self.rows.push((rect, index));
                row += height;
            }
        } else if option_height > 0 {
            frame.render_widget(
                Paragraph::new(review_lines.into_iter().map(Line::from).collect::<Vec<_>>())
                    .style(Style::default().fg(theme::ACCENT)),
                Rect::new(inner.x, options_top, inner.width, option_height),
            );
        }
        frame.render_widget(
            Paragraph::new(help_lines.into_iter().map(Line::from).collect::<Vec<_>>())
                .style(Style::default().fg(theme::MUTED)),
            Rect::new(
                inner.x,
                inner.bottom().saturating_sub(help_height),
                inner.width,
                help_height,
            ),
        );
    }
}

fn selection_decision(index: usize) -> Decision {
    match index {
        0 => Decision::Approved,
        1 => Decision::ApprovedForSession,
        2 => Decision::Denied,
        _ => Decision::Abort,
    }
}

fn choice_label(index: usize) -> Message {
    match index {
        0 => messages::approval_allow_once(),
        1 => messages::approval_allow_session(),
        2 => messages::approval_deny(),
        _ => messages::approval_abort(),
    }
}

pub(super) fn mode_label(mode: ApprovalMode) -> Message {
    match mode {
        ApprovalMode::Ask => messages::permission_mode_ask(),
        ApprovalMode::Auto => messages::permission_mode_auto(),
        ApprovalMode::FullAccess => messages::permission_mode_full(),
    }
}

pub(super) fn compact_mode_label(mode: ApprovalMode) -> Message {
    match mode {
        ApprovalMode::Ask => messages::permission_mode_ask_short(),
        ApprovalMode::Auto => messages::permission_mode_auto_short(),
        ApprovalMode::FullAccess => messages::permission_mode_full_short(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PermissionModeAction {
    Continue,
    Close,
    Select(ApprovalMode),
}

/// Only selects an intention; the application owns saving and the actual switch.
pub(super) struct PermissionModePanel {
    new_session: bool,
    current: ApprovalMode,
    selected: usize,
    auto_available: bool,
    confirming_full: bool,
    scroll: usize,
    max_scroll: usize,
    error: Option<Message>,
}

impl PermissionModePanel {
    pub(super) fn new(current: ApprovalMode, auto_available: bool) -> Self {
        let selected = match current {
            ApprovalMode::Ask => 0,
            ApprovalMode::Auto => 1,
            ApprovalMode::FullAccess => 2,
        };
        Self {
            new_session: false,
            current,
            selected,
            auto_available,
            confirming_full: false,
            scroll: 0,
            max_scroll: 0,
            error: None,
        }
    }

    pub(super) fn for_new_session(current: ApprovalMode, auto_available: bool) -> Self {
        Self {
            new_session: true,
            ..Self::new(current, auto_available)
        }
    }

    pub(super) fn handle_key(&mut self, key: KeyEvent) -> PermissionModeAction {
        if key.kind != KeyEventKind::Press {
            return PermissionModeAction::Continue;
        }
        if self.confirming_full {
            match key.code {
                KeyCode::Esc => {
                    self.confirming_full = false;
                    self.scroll = 0;
                }
                KeyCode::Enter => return PermissionModeAction::Select(ApprovalMode::FullAccess),
                KeyCode::PageDown => {
                    self.scroll = self.scroll.saturating_add(3).min(self.max_scroll)
                }
                KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(3),
                KeyCode::Home => self.scroll = 0,
                KeyCode::End => self.scroll = self.max_scroll,
                _ => {}
            }
            return PermissionModeAction::Continue;
        }
        match key.code {
            KeyCode::Esc => return PermissionModeAction::Close,
            KeyCode::Up => {
                self.selected = self.selected.saturating_sub(1);
                self.error = None;
            }
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(2);
                self.error = None;
            }
            KeyCode::Enter => match self.selected {
                0 => return PermissionModeAction::Select(ApprovalMode::Ask),
                1 if self.auto_available => {
                    return PermissionModeAction::Select(ApprovalMode::Auto);
                }
                1 => self.error = Some(messages::permission_mode_auto_unavailable()),
                _ => {
                    self.confirming_full = true;
                    self.scroll = 0;
                }
            },
            _ => {}
        }
        PermissionModeAction::Continue
    }

    pub(super) fn draw(&mut self, frame: &mut Frame<'_>, locale: &LocaleSnapshot) {
        modal::dim(frame);
        let area = modal::area(frame.area(), 78, if self.confirming_full { 18 } else { 15 });
        let body = modal::panel(
            frame,
            area,
            &locale.format(&if self.new_session {
                messages::permission_mode_initial_title()
            } else {
                messages::permission_mode_title()
            }),
        );
        if body.width == 0 || body.height == 0 {
            return;
        }
        let help = locale.format(&if self.confirming_full {
            messages::permission_mode_confirm_help()
        } else {
            messages::permission_mode_help()
        });
        let help = wrap_conversation(&help, body.width);
        let help_height =
            help.len()
                .min(usize::from(body.height.saturating_sub(1).max(1))) as u16;
        let content = Rect::new(
            body.x,
            body.y,
            body.width,
            body.height.saturating_sub(help_height),
        );
        if self.confirming_full {
            let warning = wrap_conversation(
                &locale.format(&messages::permission_mode_full_warning()),
                body.width,
            );
            self.max_scroll = warning.len().saturating_sub(usize::from(content.height));
            self.scroll = self.scroll.min(self.max_scroll);
            frame.render_widget(
                Paragraph::new(
                    warning
                        .into_iter()
                        .skip(self.scroll)
                        .take(usize::from(content.height))
                        .map(Line::from)
                        .collect::<Vec<_>>(),
                )
                .style(Style::default().fg(theme::WARNING)),
                content,
            );
        } else {
            let current = locale.format(&if self.new_session {
                messages::permission_mode_initial(mode_label(self.current))
            } else {
                messages::permission_mode_active(mode_label(self.current))
            });
            let current_lines = wrap_conversation(&current, content.width);
            let current_height = current_lines
                .len()
                .min(usize::from(content.height.saturating_sub(1)))
                as u16;
            frame.render_widget(
                Paragraph::new(
                    current_lines
                        .into_iter()
                        .map(Line::from)
                        .collect::<Vec<_>>(),
                )
                .style(Style::default().fg(theme::MUTED)),
                Rect::new(content.x, content.y, content.width, current_height),
            );
            let modes = [
                ApprovalMode::Ask,
                ApprovalMode::Auto,
                ApprovalMode::FullAccess,
            ];
            let visible = if content.height.saturating_sub(current_height) >= 3 {
                0..3
            } else {
                self.selected..self.selected + 1
            };
            let mut row = content.y + current_height;
            for index in visible {
                if row >= content.bottom() {
                    break;
                }
                let selected = index == self.selected;
                let style = if selected {
                    Style::default()
                        .fg(theme::ACCENT)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme::TEXT)
                };
                frame.render_widget(
                    Paragraph::new(format!(
                        "{} {}",
                        if selected { "›" } else { " " },
                        locale.format(&mode_label(modes[index]))
                    ))
                    .style(style),
                    Rect::new(content.x, row, content.width, 1),
                );
                row += 1;
            }
            if let Some(error) = &self.error {
                let error = wrap_conversation(&locale.format(error), content.width);
                frame.render_widget(
                    Paragraph::new(error.into_iter().map(Line::from).collect::<Vec<_>>())
                        .style(Style::default().fg(theme::ERROR)),
                    Rect::new(
                        content.x,
                        row,
                        content.width,
                        content.bottom().saturating_sub(row),
                    ),
                );
            }
        }
        frame.render_widget(
            Paragraph::new(help.into_iter().map(Line::from).collect::<Vec<_>>())
                .style(Style::default().fg(theme::MUTED)),
            Rect::new(
                body.x,
                body.bottom().saturating_sub(help_height),
                body.width,
                help_height,
            ),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct BlankFixture {
        root: std::path::PathBuf,
        managed: super::super::ManagedTuiContext,
    }
    impl BlankFixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(crate::new_runtime_id("blank-permissions"));
            std::fs::create_dir_all(root.join("repo")).unwrap();
            let path = root.join("config.json");
            std::fs::write(&path, r#"{"permissions":{"mode":"ask"}}"#).unwrap();
            let store =
                crate::config_store::ConfigStore::new(&path, Some(&root.join("repo"))).unwrap();
            let snapshot = store.load().unwrap();
            let management = crate::model_management::ModelManagement::new(store, snapshot);
            let binding = codebase_agent::RepositoryBinding::new(root.join("repo")).unwrap();
            let catalog =
                codebase_agent::ConversationCatalog::at(root.join("data"), binding).unwrap();
            Self {
                root,
                managed: super::super::ManagedTuiContext {
                    catalog,
                    current_path: None,
                    model_management: Some(std::sync::Arc::new(std::sync::Mutex::new(management))),
                },
            }
        }
        fn state(&self) -> super::super::TuiState {
            self.state_with_preferences(&mut super::super::TuiPreferences::default())
        }
        fn state_with_preferences(
            &self,
            preferences: &mut super::super::TuiPreferences,
        ) -> super::super::TuiState {
            let mut metadata = super::super::tests::metadata();
            metadata.thread_id = "new".into();
            metadata.session_id = "not-started".into();
            metadata.repository_root = self.root.join("repo").display().to_string();
            super::super::blank_state(metadata, preferences, &self.managed)
        }
    }
    impl Drop for BlankFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    #[test]
    fn blank_startup_opens_permissions_without_an_agent_or_approval_broker() {
        let fixture = BlankFixture::new();
        let mut state = fixture.state();
        assert!(state.approval_broker.is_none());
        state.input = "/permissions".to_owned().into();
        state.handle_key(key(KeyCode::Enter));
        assert!(
            state.permission_modes.is_some(),
            "empty conversation must allow permission selection"
        );
        assert!(state.permission_modes.as_ref().unwrap().new_session);
    }

    fn select_full_in_blank(state: &mut super::super::TuiState) {
        state.input = "/permissions".to_owned().into();
        state.handle_key(key(KeyCode::Enter));
        for code in [KeyCode::Down, KeyCode::Down, KeyCode::Enter, KeyCode::Enter] {
            state.handle_key(key(code));
        }
        assert!(state.approval_broker.is_none());
        assert_eq!(
            state.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
    }

    #[test]
    fn runtime_permission_choice_reaches_next_blank_without_changing_global_default() {
        let fixture = BlankFixture::new();
        let mut preferences = super::super::TuiPreferences::default();
        let mut state = fixture.state_with_preferences(&mut preferences);
        select_full_in_blank(&mut state);
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        drop(state);
        let mut next = fixture.state_with_preferences(&mut preferences);
        assert_eq!(
            next.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        next.input = "/permissions".to_owned().into();
        next.handle_key(key(KeyCode::Enter));
        assert_eq!(
            next.permission_modes.as_ref().unwrap().current,
            ApprovalMode::FullAccess
        );
        let global: crate::app_config::ConfigFile = serde_json::from_str(
            &std::fs::read_to_string(fixture.root.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(global.permissions.mode, ApprovalMode::Ask);
    }

    #[test]
    fn runtime_permission_choice_is_not_overwritten_by_restored_conversation_mode() {
        let fixture = BlankFixture::new();
        let mut preferences = super::super::TuiPreferences::default();
        let mut blank = fixture.state_with_preferences(&mut preferences);
        select_full_in_blank(&mut blank);
        let thread = fixture.managed.catalog.create("restored-ask").unwrap();
        let saved =
            codebase_agent::ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        broker.bind_mode_store(saved);
        let mut restored = fixture.state_with_preferences(&mut preferences);
        restored.bind_permissions(Some(broker));
        assert_eq!(restored.selected_permission_mode(), Some(ApprovalMode::Ask));
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        let next = fixture.state_with_preferences(&mut preferences);
        assert_eq!(
            next.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
    }

    #[test]
    fn runtime_permission_choice_survives_submission_failure_new_and_deleted_conversations() {
        let fixture = BlankFixture::new();
        let mut preferences = super::super::TuiPreferences::default();
        let mut state = fixture.state_with_preferences(&mut preferences);
        select_full_in_blank(&mut state);
        preferences.model_switch_view = Some(Box::new(state));
        preferences.submission_failed("first question".into(), "submission failed".into());
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        preferences.new_selection_conversation();
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        let next = fixture.state_with_preferences(&mut preferences);
        assert_eq!(
            next.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        preferences.model_switch_view = Some(Box::new(next));
        preferences.deleted_current_conversation();
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        assert_eq!(
            fixture
                .state_with_preferences(&mut preferences)
                .selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        let mut fresh = super::super::TuiPreferences::default();
        assert_eq!(fresh.initial_permission_mode(), None);
        assert_eq!(
            fixture
                .state_with_preferences(&mut fresh)
                .selected_permission_mode(),
            Some(ApprovalMode::Ask)
        );
    }

    #[test]
    fn blank_permission_choice_keeps_global_default_and_reaches_first_question() {
        let fixture = BlankFixture::new();
        let mut state = fixture.state();
        select_full_in_blank(&mut state);
        let saved: crate::app_config::ConfigFile = serde_json::from_str(
            &std::fs::read_to_string(fixture.root.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.permissions.mode, ApprovalMode::Ask);
        let mut preferences = super::super::TuiPreferences::default();
        preferences.model_switch_view = Some(Box::new(state));
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
    }

    #[test]
    fn blank_choice_does_not_write_or_conflict_with_global_configuration() {
        let fixture = BlankFixture::new();
        let mut state = fixture.state();
        std::fs::write(
            fixture.root.join("config.json"),
            r#"{"permissions":{"mode":"ask"},"tools":{"parallel_limit":3}}"#,
        )
        .unwrap();
        select_full_in_blank(&mut state);
        assert!(state.public_feedback().contains("初始权限"));
        let saved: crate::app_config::ConfigFile = serde_json::from_str(
            &std::fs::read_to_string(fixture.root.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.permissions.mode, ApprovalMode::Ask);
        assert_eq!(saved.tools.parallel_limit, 3);
        let mut preferences = super::super::TuiPreferences::default();
        preferences.model_switch_view = Some(Box::new(state));
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
    }

    #[test]
    fn conversation_mode_is_saved_without_changing_global_default() {
        let fixture = BlankFixture::new();
        let thread = fixture.managed.catalog.create("permissions-owned").unwrap();
        let saved =
            codebase_agent::ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        broker.bind_mode_store(saved.clone());
        let mut state = fixture.state();
        state.bind_permissions(Some(broker.clone()));
        state.input = "/permissions".to_owned().into();
        state.handle_key(key(KeyCode::Enter));
        for code in [KeyCode::Down, KeyCode::Down, KeyCode::Enter, KeyCode::Enter] {
            state.handle_key(key(code));
        }
        assert_eq!(saved.mode(), ApprovalMode::FullAccess);
        assert_eq!(broker.mode_snapshot().0, ApprovalMode::FullAccess);
        assert_eq!(
            *state.runtime_permission_mode.lock().unwrap(),
            Some(ApprovalMode::FullAccess)
        );
        assert_eq!(
            codebase_agent::ThreadPermissionStore::open(&thread)
                .unwrap()
                .mode(),
            ApprovalMode::FullAccess
        );
        let global: crate::app_config::ConfigFile = serde_json::from_str(
            &std::fs::read_to_string(fixture.root.join("config.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(global.permissions.mode, ApprovalMode::Ask);
    }

    #[test]
    fn conversation_permission_save_failure_keeps_mode_and_policy_version() {
        let fixture = BlankFixture::new();
        let thread = fixture
            .managed
            .catalog
            .create("permissions-failure")
            .unwrap();
        let saved =
            codebase_agent::ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        broker.bind_mode_store(saved.clone());
        let mut state = fixture.state();
        *state.runtime_permission_mode.lock().unwrap() = Some(ApprovalMode::Auto);
        state.bind_permissions(Some(broker.clone()));
        let before = broker.mode_snapshot();
        std::fs::remove_file(saved.path()).unwrap();
        std::fs::create_dir(saved.path()).unwrap();
        state.input = "/permissions".to_owned().into();
        state.handle_key(key(KeyCode::Enter));
        for code in [KeyCode::Down, KeyCode::Down, KeyCode::Enter, KeyCode::Enter] {
            state.handle_key(key(code));
        }
        assert_eq!(broker.mode_snapshot(), before);
        assert_eq!(saved.mode(), ApprovalMode::Ask);
        assert_eq!(
            *state.runtime_permission_mode.lock().unwrap(),
            Some(ApprovalMode::Auto)
        );
        assert!(state.public_feedback().contains("权限未切换"));
    }
    use codebase_agent::{
        TurnCancellation,
        approvals::{Action, ApprovalError, Identity},
    };
    use crossterm::event::KeyModifiers;
    use ratatui::{Terminal, backend::TestBackend};

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent::new(code, KeyModifiers::NONE)
    }

    async fn request(
        broker: &ApprovalBroker,
        thread: &str,
    ) -> tokio::task::JoinHandle<Result<(), ApprovalError>> {
        let session = broker.session(thread, format!("session-{thread}"));
        let identity = Identity {
            thread_id: thread.into(),
            session_id: format!("session-{thread}"),
            turn: 1,
            step: 1,
            call_id: 1,
        };
        let task = tokio::spawn(async move {
            session
                .authorize(
                    identity,
                    Action::new(
                        "run_command",
                        serde_json::json!({"command":"echo review-target"}),
                        Some("Test request".into()),
                        true,
                    ),
                    true,
                    &TurnCancellation::new(),
                )
                .await
                .map(|_| ())
        });
        tokio::task::yield_now().await;
        task
    }

    fn screen(terminal: &Terminal<TestBackend>) -> String {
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

    #[tokio::test]
    async fn request_navigation_responds_only_to_displayed_child() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let first = request(&broker, "child-one").await;
        let second = request(&broker, "child-two").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone());
        panel.sync();
        panel.handle_key(key(KeyCode::Tab));
        assert_eq!(panel.request().unwrap().identity.thread_id, "child-two");
        panel.handle_key(key(KeyCode::Enter));
        assert_eq!(second.await.unwrap(), Err(ApprovalError::Denied));
        assert_eq!(broker.pending().len(), 1);
        assert_eq!(panel.request().unwrap().identity.thread_id, "child-one");
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(first.await.unwrap(), Err(ApprovalError::Abort));
        assert!(!panel.is_open());
    }

    #[tokio::test]
    async fn policy_change_removes_popup_without_reusing_old_response() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let pending = request(&broker, "old-thread").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone());
        panel.sync();
        broker.set_mode(ApprovalMode::FullAccess).unwrap();
        assert!(!panel.handle_key(key(KeyCode::Enter)));
        assert!(!panel.is_open());
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Stale));
    }

    #[tokio::test]
    async fn approval_details_and_choices_render_in_all_locales() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let pending = request(&broker, "child-origin").await;
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let mut panel = PermissionApprovalPanel::new(broker.clone());
            panel.sync();
            let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
            terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
            let text = screen(&terminal);
            assert!(text.contains("child-origin"), "{language}: {text}");
            assert!(text.contains("echo review-target"));
            assert!(
                text.contains(&locale.format(&messages::approval_allow_once())),
                "{language}: {text}"
            );
            assert!(text.contains(&locale.format(&messages::approval_deny())));
        }
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    struct WaitingReviewer;

    impl codebase_agent::approvals::ApprovalReviewer for WaitingReviewer {
        fn review<'a>(
            &'a self,
            _: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Decision> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test]
    async fn automatic_review_cannot_be_manually_approved_and_cancel_targets_its_child() {
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        broker.set_reviewer(Some(std::sync::Arc::new(WaitingReviewer)));
        let first = request(&broker, "review-child-one").await;
        let second = request(&broker, "review-child-two").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone());
        panel.sync();
        panel.handle_key(key(KeyCode::Tab));
        panel.handle_key(key(KeyCode::Up));
        panel.handle_key(key(KeyCode::Enter));
        assert_eq!(broker.pending().len(), 2);
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(second.await.unwrap(), Err(ApprovalError::Cancelled));
        assert_eq!(broker.pending()[0].identity.thread_id, "review-child-one");
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(first.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    #[test]
    fn full_access_requires_a_separate_explicit_confirmation() {
        let mut panel = PermissionModePanel::new(ApprovalMode::Ask, false);
        panel.handle_key(key(KeyCode::Down));
        panel.handle_key(key(KeyCode::Down));
        assert_eq!(
            panel.handle_key(key(KeyCode::Enter)),
            PermissionModeAction::Continue
        );
        assert!(panel.confirming_full);
        let mut repeat = key(KeyCode::Enter);
        repeat.kind = KeyEventKind::Repeat;
        assert_eq!(panel.handle_key(repeat), PermissionModeAction::Continue);
        assert!(panel.confirming_full);
        assert_eq!(
            panel.handle_key(key(KeyCode::Esc)),
            PermissionModeAction::Continue
        );
        assert!(!panel.confirming_full);
        assert_eq!(
            panel.handle_key(key(KeyCode::Enter)),
            PermissionModeAction::Continue
        );
        assert_eq!(
            panel.handle_key(key(KeyCode::Enter)),
            PermissionModeAction::Select(ApprovalMode::FullAccess)
        );
    }

    #[test]
    fn unavailable_reviewer_cannot_select_automatic_mode() {
        let mut panel = PermissionModePanel::new(ApprovalMode::Ask, false);
        panel.handle_key(key(KeyCode::Down));
        assert_eq!(
            panel.handle_key(key(KeyCode::Enter)),
            PermissionModeAction::Continue
        );
        assert_eq!(
            panel.error.as_ref().unwrap().key(),
            "permission-mode-auto-unavailable"
        );
        let mut enabled = PermissionModePanel::new(ApprovalMode::Ask, true);
        enabled.handle_key(key(KeyCode::Down));
        assert_eq!(
            enabled.handle_key(key(KeyCode::Enter)),
            PermissionModeAction::Select(ApprovalMode::Auto)
        );
    }

    #[tokio::test]
    async fn foreground_approval_preserves_draft_and_underlying_settings() {
        use super::super::{TuiState, UiAction};
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let mut state = TuiState::new(super::super::tests::metadata());
        state.bind_permissions(Some(broker.clone()));
        state.input = "UNSENT DRAFT".to_owned().into();
        state.app_settings = Some(super::super::settings_panel::SettingsPanel::new(
            false, "en",
        ));
        let pending = request(&broker, "child-modal").await;
        state.sync_permissions();
        assert!(!state.escape_cancels_turn());
        assert!(matches!(
            state.handle_event(crossterm::event::Event::Paste("MUST NOT STEER".into())),
            UiAction::Continue
        ));
        assert_eq!(state.input.text, "UNSENT DRAFT");
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal
            .draw(|frame| super::super::draw_with_permissions(frame, &mut state))
            .unwrap();
        assert!(screen(&terminal).contains("child-modal"));
        assert!(matches!(
            state.handle_key(key(KeyCode::Enter)),
            UiAction::Continue
        ));
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Denied));
        assert!(!state.permissions_modal_open());
        assert!(state.app_settings.is_some());
        assert_eq!(state.input.text, "UNSENT DRAFT");
    }

    #[test]
    fn permissions_command_switches_actual_session_mode_without_submitting_a_turn() {
        use super::super::{TuiState, UiAction};
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let mut state = TuiState::new(super::super::tests::metadata());
        state.bind_permissions(Some(broker.clone()));
        state.running = true;
        state.input = "/permissions".to_owned().into();
        assert!(matches!(
            state.handle_local_command(),
            Some(UiAction::Continue)
        ));
        assert!(state.permission_modes.is_some());
        assert!(state.input.text.is_empty());
        assert!(!state.escape_cancels_turn());
        state.handle_key(key(KeyCode::Down));
        state.handle_key(key(KeyCode::Down));
        state.handle_key(key(KeyCode::Enter));
        assert_eq!(broker.mode_snapshot().0, ApprovalMode::Ask);
        state.handle_key(key(KeyCode::Enter));
        assert_eq!(broker.mode_snapshot().0, ApprovalMode::FullAccess);
        assert!(state.permission_modes.is_none());
        assert!(state.running);
    }

    #[tokio::test]
    async fn reader_does_not_cancel_parent_when_child_request_arrives_before_ui_refresh() {
        use super::super::EventReader;
        use futures::{StreamExt, channel::mpsc::unbounded};
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let parent_cancel = TurnCancellation::new();
        let active = std::sync::Arc::new(std::sync::Mutex::new(Some(parent_cancel.clone())));
        let (sender, source) = unbounded();
        let mut reader =
            EventReader::from_stream_with_approvals(source, active, Some(broker.clone()));
        let child = request(&broker, "child-before-refresh").await;
        sender
            .unbounded_send(Ok(crossterm::event::Event::Key(key(KeyCode::Esc))))
            .unwrap();
        reader.events.next().await.unwrap().unwrap();
        assert!(!parent_cancel.is_cancelled());
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(child.await.unwrap(), Err(ApprovalError::Cancelled));
        reader.acknowledge(false);
    }

    #[test]
    fn restored_receipt_is_visible_as_evidence_without_changing_raw_result() {
        use codebase_agent::{RestoredConversationEntry, RestoredSessionView, ThreadToolCall};
        let mut receipt =
            codebase_agent::approvals::Receipt::new(ApprovalMode::Ask, 7, Decision::Approved);
        receipt.source = codebase_agent::approvals::ApprovalSource::User;
        receipt.start_admitted = true;
        let mut metadata = super::super::tests::metadata();
        metadata.restored_session = Some(RestoredSessionView {
            usage: Default::default(),
            history_entries: 1,
            conversation: vec![RestoredConversationEntry::ToolCall(ThreadToolCall {
                sequence: 1,
                session_id: "old-session".into(),
                turn_id: 1,
                step_id: Some(1),
                call_id: 9,
                tool_name: "run_command".into(),
                arguments: r#"{"command":"echo evidence"}"#.into(),
                output: Some("ORIGINAL OUTPUT".into()),
                is_error: false,
                outcome_unknown: false,
                approval: Some(receipt.clone()),
            })],
            context: None,
        });
        let state = super::super::TuiState::new(metadata);
        let detail = &state.conversation.tools[&("old-session".into(), 9)];
        assert_eq!(detail.approval.as_ref(), Some(&receipt));
        assert_eq!(detail.output.as_deref(), Some("ORIGINAL OUTPUT"));
        let mut group = super::super::ActivityGroup::new("old-session".into(), Some(1));
        group.add_tool(9).expanded = true;
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let lines =
                group.lines_localized(0, 160, &state.conversation.tools, None, false, &locale);
            let text = lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>()
                .join("\n");
            assert!(text.contains(&locale.format(&messages::approval_record())));
            assert!(text.contains("\"source\": \"user\""));
            assert!(text.contains("ORIGINAL OUTPUT"));
        }
        assert!(state.approval_broker.is_none());
    }

    #[test]
    fn running_status_reads_current_mode_directly_and_keeps_it_visible_in_narrow_windows() {
        for language in ["en", "zh-Hans", "zh-Hant"] {
            for width in [12, 22, 40, 120] {
                let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
                let mut state = super::super::TuiState::new(super::super::tests::metadata());
                state.bind_permissions(Some(broker.clone()));
                state.running = true;
                state.locale = LocaleSnapshot::new(language).unwrap();
                let mut terminal = Terminal::new(TestBackend::new(width, 1)).unwrap();
                for mode in [
                    ApprovalMode::Ask,
                    ApprovalMode::FullAccess,
                    ApprovalMode::Auto,
                ] {
                    broker.set_mode(mode).unwrap();
                    terminal
                        .draw(|frame| {
                            let area = frame.area();
                            super::super::rendering::draw_model_summary(frame, area, &state);
                        })
                        .unwrap();
                    let label = state.locale.format(&if width == 12 {
                        compact_mode_label(mode)
                    } else {
                        mode_label(mode)
                    });
                    assert!(
                        screen(&terminal).contains(&format!("[{label}]")),
                        "{language} {width}: {}",
                        screen(&terminal)
                    );
                }
            }
        }
    }
}
