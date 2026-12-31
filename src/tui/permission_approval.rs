//! Approval presentation owns selection, never the authority to execute an action.
use super::{modal, theme, wrap_conversation};
use crate::application_host::ApprovalPort;
use clew::{
    approvals::{ApprovalMode, ApprovalRequest, Decision},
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
    broker: ApprovalPort,
    requests: Vec<ApprovalRequest>,
    current: Option<u64>,
    selected: usize,
    scroll: usize,
    last_detail_height: usize,
    last_max_scroll: usize,
    error: Option<Message>,
    rows: Vec<(Rect, usize)>,
    details: bool,
    detail_toggle: Rect,
}

impl PermissionApprovalPanel {
    pub(super) fn new(broker: ApprovalPort) -> Self {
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
            details: false,
            detail_toggle: Rect::default(),
        }
    }

    /// Refresh before routing input so an expired request cannot consume a response.
    pub(super) fn sync(&mut self) -> bool {
        let next = self
            .broker
            .pending()
            .into_iter()
            .filter(|request| request.mode == ApprovalMode::Ask)
            .collect::<Vec<_>>();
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
        self.details = false;
        self.detail_toggle = Rect::default();
    }

    fn request(&self) -> Option<&ApprovalRequest> {
        self.requests
            .iter()
            .find(|request| Some(request.request_id) == self.current)
    }

    fn respond(&mut self, decision: Decision) {
        let Some(request) = self.request() else {
            return;
        };
        if self.broker.respond(request, decision).is_err() {
            self.error = Some(messages::approval_response_stale());
        }
        self.sync();
    }

    fn respond_choice(&mut self) {
        if self.selected == 4 {
            let Some(request) = self.request() else {
                return;
            };
            if let Err(error) = self.broker.respond_persistent(request) {
                self.error = Some(match error {
                    clew::approvals::ApprovalError::Forbidden => {
                        messages::policy_command_forbidden()
                    }
                    _ => messages::policy_save_failed(format!("{error:?}")),
                });
            }
            self.sync();
        } else {
            self.respond(selection_decision(self.selected));
        }
    }

    /// True means the modal consumed the key; none of its text enters the composer.
    pub(super) fn handle_key(&mut self, key: KeyEvent) -> bool {
        self.sync();
        let Some(request) = self.request() else {
            return false;
        };
        let forced_ask = request.forced_ask;
        let choice_max = if request.action.persistent_prefix().is_some() {
            4
        } else {
            3
        };
        if key.kind != KeyEventKind::Press {
            return true;
        }
        match key.code {
            KeyCode::Esc => self.respond(Decision::Abort),
            KeyCode::Tab | KeyCode::BackTab => {
                let index = self
                    .requests
                    .iter()
                    .position(|r| Some(r.request_id) == self.current)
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
            KeyCode::Char('d') => {
                self.details = !self.details;
                self.scroll = 0;
                self.rows.clear();
            }
            KeyCode::Enter if self.details => {
                self.details = false;
                self.scroll = 0;
            }
            KeyCode::Up if !self.details => {
                self.selected = self.selected.saturating_sub(1);
                if forced_ask && self.selected == 1 {
                    self.selected = 0;
                }
            }
            KeyCode::Down if !self.details => {
                self.selected = (self.selected + 1).min(choice_max);
                if forced_ask && self.selected == 1 {
                    self.selected = 2;
                }
            }
            KeyCode::Enter if !forced_ask || self.selected != 1 => {
                self.respond_choice();
            }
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
                if self
                    .detail_toggle
                    .contains((event.column, event.row).into())
                {
                    self.details = !self.details;
                    self.scroll = 0;
                    self.rows.clear();
                    return true;
                }
                if self.details {
                    return true;
                }
                if let Some((_, index)) = self.rows.iter().find(|(rect, _)| {
                    rect.contains(ratatui::layout::Position::new(event.column, event.row))
                }) {
                    if *index != 1 || self.request().is_some_and(|request| !request.forced_ask) {
                        self.selected = *index;
                        self.respond_choice();
                    }
                }
            }
            _ => {}
        }
        true
    }

    fn approval_content(&self, locale: &LocaleSnapshot, request: &ApprovalRequest) -> String {
        let mut sections = Vec::new();
        if self.requests.len() > 1 || self.details {
            let index = self
                .requests
                .iter()
                .position(|r| r.request_id == request.request_id)
                .unwrap();
            sections.push(locale.format(&messages::approval_request(
                self.requests.len() as u64,
                index as u64 + 1,
            )));
        }
        let action = &request.action;
        if let Some(prefix) = action.persistent_prefix() {
            sections.push(locale.format(&messages::policy_prefix(
                serde_json::to_string(prefix).unwrap_or_default(),
            )));
        }
        if self.details {
            sections.push(
                [
                    locale.format(&messages::approval_origin(
                        &request.identity.session_id,
                        &request.identity.thread_id,
                    )),
                    locale.format(&messages::approval_causality(
                        request.identity.call_id,
                        request.identity.step,
                        request.identity.turn,
                    )),
                    locale.format(&messages::approval_action(action.tool_name())),
                ]
                .join("\n"),
            );
            if let Some(reason) = action.command_policy_reason() {
                sections.push(locale.format(&messages::approval_command_policy_reason(reason)));
            }
            if let Some(reason) = action.reason() {
                sections.push(locale.format(&messages::approval_reason(reason)));
            }
            sections.push(
                serde_json::to_string_pretty(action.arguments()).expect("JSON value serializes"),
            );
        } else {
            let mut resources = Vec::new();
            if let Some(scope) = action.permission_scope() {
                if scope.unrestricted {
                    resources.push(locale.format(&messages::approval_summary_escalated()));
                } else {
                    for path in &scope.readwrite {
                        resources.push(locale.format(&messages::approval_summary_write_location(
                            &path.display().to_string(),
                        )));
                    }
                    if scope.network {
                        resources.push(locale.format(&messages::approval_summary_network()));
                    }
                }
            }
            let explicit_scope = !resources.is_empty();
            if !explicit_scope {
                resources.push(locale.format(&if action.additional_permissions() {
                    messages::approval_summary_extra_scope()
                } else {
                    messages::approval_summary_generic()
                }));
            }
            sections.push(resources.join("\n"));
            let risk = action.command_policy_reason();
            let mut command = Vec::new();
            if let Some(reason) = risk {
                command.push(locale.format(&messages::approval_command_policy_reason(reason)));
            }
            if (risk.is_some() || !explicit_scope)
                && let Some(script) = action
                    .arguments()
                    .get("command")
                    .and_then(serde_json::Value::as_str)
            {
                command.push(script.to_owned());
            }
            if !command.is_empty() {
                sections.push(command.join("\n"));
            }
            if let Some(reason) = action
                .arguments()
                .get("justification")
                .and_then(serde_json::Value::as_str)
                .or_else(|| action.reason())
            {
                sections.push(locale.format(&messages::approval_reason(reason)));
            }
        }
        if let Some(error) = &self.error {
            sections.push(locale.format(error));
        }
        display_text(&sections.join("\n\n"))
    }

    fn draw_compact(
        &mut self,
        frame: &mut Frame<'_>,
        locale: &LocaleSnapshot,
        request: &ApprovalRequest,
    ) {
        let width = compact_body_width(frame.area());
        let content = wrap_conversation(&self.approval_content(locale, request), width);
        let help = wrap_conversation(
            &locale.format(&if self.details {
                messages::approval_details_help()
            } else {
                messages::approval_help()
            }),
            width,
        );
        let toggle = wrap_conversation(&locale.format(&messages::approval_details_toggle()), width);
        let more = wrap_conversation(&locale.format(&messages::approval_summary_more()), width);
        let choices = (0..if request.action.persistent_prefix().is_some() {
            5
        } else {
            4
        })
            .map(|index| {
                if index == 1 && request.forced_ask {
                    return Vec::new();
                }
                wrap_conversation(
                    &format!(
                        "{} {}",
                        if index == self.selected { "›" } else { " " },
                        locale.format(&choice_label(index))
                    ),
                    width,
                )
            })
            .collect::<Vec<_>>();
        let all_choices = choices.iter().map(Vec::len).sum::<usize>();
        let visible_content = content.len().min(if self.details { 22 } else { 9 });
        let desired = if self.details {
            visible_content + 1 + help.len()
        } else {
            visible_content
                + usize::from(content.len() > visible_content)
                + 1
                + all_choices
                + 1
                + toggle.len()
                + help.len()
        };
        modal::dim(frame);
        let area = modal::area(
            frame.area(),
            66,
            (desired + 4).min(u16::MAX as usize) as u16,
        );
        let inner = modal::panel(
            frame,
            area,
            &locale.format(&if self.details {
                messages::approval_details_title()
            } else {
                messages::approval_title()
            }),
        );
        if inner.width == 0 || inner.height == 0 {
            return;
        }

        let (
            text_height,
            more_height,
            option_height,
            gap_before,
            gap_after,
            toggle_height,
            help_height,
            show_all,
        ) = if self.details {
            let help_height = help.len().min(usize::from(inner.height.saturating_sub(1))) as u16;
            let gap = u16::from(inner.height > help_height + 1);
            (
                inner.height.saturating_sub(help_height + gap),
                0,
                0,
                gap,
                0,
                0,
                help_height,
                false,
            )
        } else {
            let footer_desired = toggle.len() + help.len();
            let show_all = usize::from(inner.height) >= all_choices + footer_desired.min(3) + 5;
            let option_height = if show_all {
                all_choices
            } else {
                choices[self.selected].len()
            }
            .min(usize::from(
                inner.height.saturating_sub(u16::from(inner.height > 1)),
            )) as u16;
            let remaining = inner.height.saturating_sub(option_height);
            let footer = footer_desired.min(usize::from(remaining.saturating_sub(1))) as u16;
            let space = remaining.saturating_sub(footer);
            let gap_before = u16::from(space > 1);
            let gap_after = u16::from(space > 2);
            let content_height = space.saturating_sub(gap_before + gap_after);
            let more_height =
                u16::from(content.len() > usize::from(content_height) && content_height > 1);
            let toggle_height = toggle.len().min(usize::from(footer)) as u16;
            (
                content_height.saturating_sub(more_height),
                more_height,
                option_height,
                gap_before,
                gap_after,
                toggle_height,
                footer.saturating_sub(toggle_height),
                show_all,
            )
        };
        let text_area = Rect::new(inner.x, inner.y, inner.width, text_height);
        self.last_detail_height = usize::from(text_height).max(1);
        self.last_max_scroll = content.len().saturating_sub(usize::from(text_height));
        self.scroll = self.scroll.min(self.last_max_scroll);
        paint_lines(
            frame,
            text_area,
            content.into_iter().skip(self.scroll),
            Style::default().fg(theme::TEXT),
        );
        if more_height > 0 {
            paint_lines(
                frame,
                Rect::new(inner.x, text_area.bottom(), inner.width, more_height),
                more.into_iter(),
                Style::default().fg(theme::MUTED),
            );
        }
        let options_y = text_area.bottom() + more_height + gap_before;
        if !self.details {
            let mut y = options_y;
            let indices = if show_all {
                0..4
            } else {
                self.selected..self.selected + 1
            };
            for index in indices {
                if index == 1 && request.forced_ask {
                    continue;
                }
                let height = choices[index]
                    .len()
                    .min(usize::from((options_y + option_height).saturating_sub(y)))
                    as u16;
                if height == 0 {
                    break;
                }
                let rect = Rect::new(inner.x, y, inner.width, height);
                paint_lines(
                    frame,
                    rect,
                    choices[index].iter().cloned(),
                    selection_style(index == self.selected),
                );
                self.rows.push((rect, index));
                y += height;
            }
            self.detail_toggle = Rect::new(
                inner.x,
                options_y + option_height + gap_after,
                inner.width,
                toggle_height,
            );
            paint_lines(
                frame,
                self.detail_toggle,
                toggle.into_iter(),
                Style::default().fg(theme::MUTED),
            );
        }
        let help_y = if self.details {
            text_area.bottom() + gap_before
        } else {
            self.detail_toggle.bottom()
        };
        paint_lines(
            frame,
            Rect::new(inner.x, help_y, inner.width, help_height),
            help.into_iter(),
            Style::default().fg(theme::MUTED),
        );
    }

    pub(super) fn draw(&mut self, frame: &mut Frame<'_>, locale: &LocaleSnapshot) {
        let Some(request) = self.request().cloned() else {
            return;
        };
        self.rows.clear();
        self.detail_toggle = Rect::default();
        self.draw_compact(frame, locale, &request);
    }
}

fn compact_body_width(screen: Rect) -> u16 {
    let width = modal::area(screen, 66, 1).width;
    width.saturating_sub(if width > 30 { 6 } else { 2 })
}

pub(super) fn display_text(text: &str) -> String {
    text.chars()
        .map(|ch| {
            if ch == '\n' || ch == '\t' || !ch.is_control() {
                ch
            } else {
                '�'
            }
        })
        .collect()
}

fn selection_style(selected: bool) -> Style {
    if selected {
        Style::default()
            .fg(theme::ACCENT)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme::TEXT)
    }
}

fn paint_lines(
    frame: &mut Frame<'_>,
    area: Rect,
    lines: impl Iterator<Item = String>,
    style: Style,
) {
    frame.render_widget(
        Paragraph::new(
            lines
                .take(usize::from(area.height))
                .map(Line::from)
                .collect::<Vec<_>>(),
        )
        .style(style),
        area,
    );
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
        4 => messages::approval_allow_persistent(),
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

#[derive(Clone, Copy)]
enum PermissionModeScope {
    Conversation,
    NewConversation,
    GlobalDefault,
}

/// Only selects an intention; the application owns saving and the actual switch.
pub(super) struct PermissionModePanel {
    scope: PermissionModeScope,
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
            scope: PermissionModeScope::Conversation,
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
            scope: PermissionModeScope::NewConversation,
            ..Self::new(current, auto_available)
        }
    }

    pub(super) fn for_global_default(current: ApprovalMode) -> Self {
        Self {
            scope: PermissionModeScope::GlobalDefault,
            ..Self::new(current, true)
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
                self.scroll = 0;
            }
            KeyCode::Down => {
                self.selected = (self.selected + 1).min(2);
                self.error = None;
                self.scroll = 0;
            }
            KeyCode::PageDown => self.scroll = self.scroll.saturating_add(3).min(self.max_scroll),
            KeyCode::PageUp => self.scroll = self.scroll.saturating_sub(3),
            KeyCode::Home => self.scroll = 0,
            KeyCode::End => self.scroll = self.max_scroll,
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
        let width = compact_body_width(frame.area());
        let help = wrap_conversation(
            &locale.format(&if self.confirming_full {
                messages::permission_mode_confirm_help()
            } else {
                messages::permission_mode_help()
            }),
            width,
        );
        let modes = [
            ApprovalMode::Ask,
            ApprovalMode::Auto,
            ApprovalMode::FullAccess,
        ];
        let choices = modes
            .iter()
            .enumerate()
            .map(|(index, mode)| {
                let marker = if *mode == self.current {
                    format!(
                        "  {}",
                        locale.format(&messages::permission_mode_current_marker())
                    )
                } else {
                    String::new()
                };
                wrap_conversation(
                    &format!(
                        "{} {}{}",
                        if index == self.selected { "›" } else { " " },
                        locale.format(&mode_label(*mode)),
                        marker
                    ),
                    width,
                )
            })
            .collect::<Vec<_>>();
        let mut content = if self.confirming_full {
            wrap_conversation(
                &locale.format(&match self.scope {
                    PermissionModeScope::GlobalDefault => {
                        messages::settings_permission_full_warning()
                    }
                    _ => messages::permission_mode_full_warning(),
                }),
                width,
            )
        } else {
            let description = match self.selected {
                0 => messages::permission_mode_ask_description(),
                1 => messages::permission_mode_auto_description(),
                _ => messages::permission_mode_full_description(),
            };
            let mut lines = Vec::new();
            if let Some(error) = &self.error {
                lines.extend(wrap_conversation(&locale.format(error), width));
            }
            lines.extend(wrap_conversation(&locale.format(&description), width));
            lines.extend(wrap_conversation(
                &locale.format(&match self.scope {
                    PermissionModeScope::GlobalDefault => messages::settings_permission_hint(),
                    _ => messages::permission_mode_runtime_hint(),
                }),
                width,
            ));
            lines
        };
        let choice_height = if self.confirming_full {
            0
        } else {
            choices.iter().map(Vec::len).sum::<usize>()
        };
        let desired =
            content.len() + choice_height + help.len() + if self.confirming_full { 1 } else { 2 };
        modal::dim(frame);
        let area = modal::area(
            frame.area(),
            66,
            (desired + 4).min(u16::MAX as usize) as u16,
        );
        let body = modal::panel(
            frame,
            area,
            &locale.format(&match self.scope {
                PermissionModeScope::Conversation => messages::permission_mode_title(),
                PermissionModeScope::NewConversation => messages::permission_mode_initial_title(),
                PermissionModeScope::GlobalDefault => messages::settings_permission_title(),
            }),
        );
        if body.width == 0 || body.height == 0 {
            return;
        }
        let reserved = if self.confirming_full { 1 } else { 2 };
        let help_height =
            help.len()
                .min(usize::from(body.height.saturating_sub(reserved))) as u16;
        let mut available = body.height.saturating_sub(help_height);
        let mut y = body.y;
        if !self.confirming_full {
            let show_all = usize::from(available) >= choice_height + 2;
            let range = if show_all {
                0..3
            } else {
                self.selected..self.selected + 1
            };
            for index in range {
                let height = choices[index]
                    .len()
                    .min(usize::from(available.saturating_sub(1)))
                    as u16;
                if height == 0 {
                    break;
                }
                paint_lines(
                    frame,
                    Rect::new(body.x, y, body.width, height),
                    choices[index].iter().cloned(),
                    selection_style(index == self.selected),
                );
                y += height;
                available -= height;
            }
            if available > 1 {
                y += 1;
                available -= 1;
            }
        }
        self.max_scroll = content.len().saturating_sub(usize::from(available));
        self.scroll = self.scroll.min(self.max_scroll);
        let style = if self.confirming_full {
            Style::default().fg(theme::WARNING)
        } else if self.error.is_some() {
            Style::default().fg(theme::ERROR)
        } else {
            Style::default().fg(theme::MUTED)
        };
        paint_lines(
            frame,
            Rect::new(body.x, y, body.width, available),
            content.drain(..).skip(self.scroll),
            style,
        );
        paint_lines(
            frame,
            Rect::new(
                body.x,
                body.bottom().saturating_sub(help_height),
                body.width,
                help_height,
            ),
            help.into_iter(),
            Style::default().fg(theme::MUTED),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clew::approvals::ApprovalBroker;

    fn panel_bounds(terminal: &Terminal<TestBackend>) -> Rect {
        let buffer = terminal.backend().buffer();
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for y in 0..buffer.area.height {
            for x in 0..buffer.area.width {
                if buffer[(x, y)].bg == theme::PANEL {
                    xs.push(x);
                    ys.push(y);
                }
            }
        }
        Rect::new(
            *xs.iter().min().unwrap(),
            *ys.iter().min().unwrap(),
            xs.iter().max().unwrap() - xs.iter().min().unwrap() + 1,
            ys.iter().max().unwrap() - ys.iter().min().unwrap() + 1,
        )
    }

    #[test]
    fn compact_permission_selection_follows_content_instead_of_fixed_canvas() {
        let mut panel = PermissionModePanel::for_new_session(ApprovalMode::FullAccess, true);
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        let area = panel_bounds(&terminal);
        assert!(area.width <= 66, "{area:?}");
        assert!(area.height <= 12, "{area:?}");
        assert!(screen(&terminal).contains("（当前）"));
        assert!(!screen(&terminal).contains("初始权限："));
    }

    #[tokio::test]
    async fn compact_approval_details_return_does_not_submit_a_decision() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let pending = request(&broker, "detail-origin").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        panel.sync();
        panel.handle_key(key(KeyCode::Char('d')));
        panel.handle_key(key(KeyCode::Enter));
        assert_eq!(
            broker.pending().len(),
            1,
            "returning from details must not deny or approve"
        );
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        let area = panel_bounds(&terminal);
        assert!(area.width <= 66, "{area:?}");
        assert!(area.height < 28, "{area:?}");
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Abort));
    }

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
            let binding = clew::RepositoryBinding::new(root.join("repo")).unwrap();
            let catalog = clew::ConversationCatalog::at(root.join("data"), binding).unwrap();
            Self {
                root: root.clone(),
                managed: super::super::ManagedTuiContext {
                    policy_store: Some(clew::execpolicy::PolicyStore::new(root.join("data/rules"))),
                    collaboration: None,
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
    fn blank_policy_view_uses_injected_application_root_without_a_session() {
        let fixture = BlankFixture::new();
        fixture
            .managed
            .policy_store
            .as_ref()
            .unwrap()
            .save_prefix(&["git".into(), "status".into()])
            .unwrap();
        let mut state = fixture.state();
        assert!(state.approval_broker.is_none());
        state.input = "/policy".to_owned().into();
        state.handle_key(key(KeyCode::Enter));
        assert!(state.policy_panel.is_some());
        state.handle_key(key(KeyCode::Char(' ')));
        assert!(
            !fixture
                .managed
                .policy_store
                .as_ref()
                .unwrap()
                .snapshot()
                .rules[0]
                .enabled
        );
        state.handle_key(key(KeyCode::Esc));
        assert!(state.policy_panel.is_none());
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
        assert_eq!(
            state.title_activity(),
            super::super::window_title::Activity::Idle
        );
        assert!(matches!(
            state.permission_modes.as_ref().unwrap().scope,
            PermissionModeScope::NewConversation
        ));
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
    fn global_permission_setting_preserves_thread_blank_and_runtime_choices() {
        let fixture = BlankFixture::new();
        let mut preferences = super::super::TuiPreferences::default();
        let mut state = fixture.state_with_preferences(&mut preferences);
        select_full_in_blank(&mut state);
        *state.runtime_permission_mode.lock().unwrap() = Some(ApprovalMode::Auto);
        state.input = "/settings".to_owned().into();
        state.handle_key(key(KeyCode::Enter));
        state.handle_key(key(KeyCode::Down));
        state.handle_key(key(KeyCode::Enter));
        assert!(state.app_settings.is_some());
        // The selector starts at the global Ask, not the blank Full override.
        let action = state.handle_key(key(KeyCode::Enter));
        assert!(matches!(
            action,
            super::super::UiAction::ChangeGlobalPermission(ApprovalMode::Ask)
        ));
        super::super::settings_action(action, &mut state, None, Some(&fixture.managed));
        assert_eq!(
            state.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::Auto)
        );
        assert!(state.app_settings.as_ref().unwrap().error.is_none());

        let broker = ApprovalBroker::new(ApprovalMode::FullAccess, 8);
        state.bind_permissions(Some(broker.into()));
        super::super::settings_action(
            super::super::UiAction::ChangeGlobalPermission(ApprovalMode::Auto),
            &mut state,
            None,
            Some(&fixture.managed),
        );
        assert_eq!(
            state.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::Auto)
        );
        assert_eq!(
            fixture.state().selected_permission_mode(),
            Some(ApprovalMode::Auto)
        );

        std::fs::write(fixture.root.join("config.json"), "external change").unwrap();
        super::super::settings_action(
            super::super::UiAction::ChangeGlobalPermission(ApprovalMode::Ask),
            &mut state,
            None,
            Some(&fixture.managed),
        );
        assert!(state.app_settings.as_ref().unwrap().error.is_some());
        assert_eq!(state.global_permission_default, Some(ApprovalMode::Auto));
        assert_eq!(
            state.selected_permission_mode(),
            Some(ApprovalMode::FullAccess)
        );
        assert_eq!(
            preferences.initial_permission_mode(),
            Some(ApprovalMode::Auto)
        );
    }

    #[test]
    fn runtime_permission_choice_is_not_overwritten_by_restored_conversation_mode() {
        let fixture = BlankFixture::new();
        let mut preferences = super::super::TuiPreferences::default();
        let mut blank = fixture.state_with_preferences(&mut preferences);
        select_full_in_blank(&mut blank);
        let thread = fixture.managed.catalog.create("restored-ask").unwrap();
        let saved = clew::ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        broker.bind_mode_store(saved);
        let mut restored = fixture.state_with_preferences(&mut preferences);
        restored.bind_permissions(Some(broker.into()));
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
        assert_eq!(saved.tools.parallel_limit, Some(3));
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
        let saved = clew::ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        broker.bind_mode_store(saved.clone());
        let mut state = fixture.state();
        state.bind_permissions(Some(broker.clone().into()));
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
            clew::ThreadPermissionStore::open(&thread).unwrap().mode(),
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
        let saved = clew::ThreadPermissionStore::create(&thread, ApprovalMode::Ask).unwrap();
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        broker.bind_mode_store(saved.clone());
        let mut state = fixture.state();
        *state.runtime_permission_mode.lock().unwrap() = Some(ApprovalMode::Auto);
        state.bind_permissions(Some(broker.clone().into()));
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
    use clew::{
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
        request_with_arguments(
            broker,
            thread,
            serde_json::json!({"command":"echo review-target"}),
        )
        .await
    }

    async fn request_with_arguments(
        broker: &ApprovalBroker,
        thread: &str,
        arguments: serde_json::Value,
    ) -> tokio::task::JoinHandle<Result<(), ApprovalError>> {
        let identity = Identity {
            thread_id: thread.into(),
            session_id: format!("session-{thread}"),
            turn: 1,
            step: 1,
            call_id: 1,
        };
        request_for_identity(broker, identity, arguments).await
    }

    async fn request_for_identity(
        broker: &ApprovalBroker,
        identity: Identity,
        arguments: serde_json::Value,
    ) -> tokio::task::JoinHandle<Result<(), ApprovalError>> {
        request_action_for_identity(
            broker,
            identity,
            Action::new("run_command", arguments, Some("Test request".into()), true),
        )
        .await
    }

    async fn request_action_for_identity(
        broker: &ApprovalBroker,
        identity: Identity,
        action: Action,
    ) -> tokio::task::JoinHandle<Result<(), ApprovalError>> {
        let session = broker.session(identity.thread_id.clone(), identity.session_id.clone());
        let task = tokio::spawn(async move {
            session
                .authorize(identity, action, true, &TurnCancellation::new())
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
    #[ignore = "Exports production TestBackend buffers for the permission UI design review"]
    async fn export_permission_ui_buffers() {
        use ratatui::style::Color;
        let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("docs/assets/permission-design/implemented");
        std::fs::create_dir_all(&directory).unwrap();
        let color = |color: Color| match color {
            Color::Rgb(r, g, b) => Some([r, g, b]),
            Color::Reset => None,
            _ => panic!("unexpected fixture color {color:?}"),
        };
        let save = |name: &str, terminal: &Terminal<TestBackend>| {
            let buffer = terminal.backend().buffer();
            let area = panel_bounds(terminal);
            let mut cells = Vec::new();
            for y in area.y..area.bottom() {
                for x in area.x..area.right() {
                    let cell = &buffer[(x, y)];
                    cells.push(serde_json::json!({"text":cell.symbol(), "fg":color(cell.fg), "bg":color(cell.bg), "bold":cell.modifier.contains(Modifier::BOLD)}));
                }
            }
            std::fs::write(directory.join(format!("{name}.json")), serde_json::to_vec(&serde_json::json!({"source":"Ratatui TestBackend production permission panel", "locale":"zh-Hans", "screen_width":buffer.area.width,"screen_height":buffer.area.height,"x":area.x,"y":area.y,"width":area.width,"height":area.height,"cells":cells})).unwrap()).unwrap();
        };
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let pending = request_action_for_identity(&broker, Identity {thread_id:"fixture-thread".into(),session_id:"fixture-session".into(),turn:1,step:1,call_id:1}, Action::new("run_command",serde_json::json!({"command":"Remove-Item .\\build-cache -Recurse -Force","cwd":".","justification":"清理本次构建生成的缓存"}),Some("fixture request".into()),false).with_command_policy_reason("递归强制删除目录及其内容")).await;
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        for (width, height, suffix) in [(100, 32, "wide"), (40, 24, "narrow")] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut modes = PermissionModePanel::for_new_session(ApprovalMode::FullAccess, true);
            terminal.draw(|frame| modes.draw(frame, &locale)).unwrap();
            save(&format!("new-permissions-{suffix}"), &terminal);
            modes.handle_key(key(KeyCode::Enter));
            terminal.draw(|frame| modes.draw(frame, &locale)).unwrap();
            save(&format!("full-confirmation-{suffix}"), &terminal);
            let mut approval = PermissionApprovalPanel::new(broker.clone().into());
            approval.sync();
            terminal
                .draw(|frame| approval.draw(frame, &locale))
                .unwrap();
            save(&format!("manual-approval-{suffix}"), &terminal);
            approval.handle_key(key(KeyCode::Char('d')));
            terminal
                .draw(|frame| approval.draw(frame, &locale))
                .unwrap();
            save(&format!("approval-details-{suffix}"), &terminal);
        }
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
        let pending = request_action_for_identity(&broker, Identity {thread_id:"long-fixture-thread-0a09a0000b0000cccc0000dddd0000eeee".into(),session_id:"long-fixture-session-0a09a0000b0000cccc0000dddd0000eeee".into(),turn:3,step:2,call_id:7}, Action::new("run_command",serde_json::json!({"command":format!("$report = @'\n{}\n'@; Set-Content D:\\Exports\\report.txt $report","public report fixture\n".repeat(40)),"cwd":".","additional_permissions":{"readwrite":["D:\\Exports\\permission-report"]},"justification":"将本轮验证报告保存到工作区之外的导出位置"}),None,true).with_permission_scope(clew::approvals::PermissionRequestScope{readwrite:vec!["D:\\Exports\\permission-report".into()],network:false,unrestricted:false})).await;
        for (width, height, suffix) in [(100, 32, "wide"), (40, 24, "narrow")] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            let mut approval = PermissionApprovalPanel::new(broker.clone().into());
            approval.sync();
            terminal
                .draw(|frame| approval.draw(frame, &locale))
                .unwrap();
            save(&format!("write-scope-{suffix}"), &terminal);
        }
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    #[tokio::test]
    async fn permission_scope_summary_hides_script_and_ids_and_separates_choices() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let thread = "long-thread-identity-0a09a0000b0000cccc0000dddd0000eeee";
        let script = format!(
            "$report = @'\n{}\n'@; Set-Content D:\\Exports\\report.txt $report",
            "raw-script-proof\n".repeat(80)
        );
        let path = "D:\\Exports\\permission-report";
        let args = serde_json::json!({"command":script,"cwd":".","additional_permissions":{"readwrite":[path]},"justification":"将报告保存到工作区之外的导出位置"});
        let action = Action::new("run_command", args, Some("Test request".into()), true)
            .with_permission_scope(clew::approvals::PermissionRequestScope {
                readwrite: vec![path.into()],
                network: false,
                unrestricted: false,
            });
        let pending = request_action_for_identity(
            &broker,
            Identity {
                thread_id: thread.into(),
                session_id: format!("session-{thread}"),
                turn: 1,
                step: 1,
                call_id: 1,
            },
            action,
        )
        .await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        panel.sync();
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        let text = screen(&terminal);
        assert!(!text.contains("raw-script-proof"), "{text}");
        assert!(!text.contains(thread), "{text}");
        assert!(!text.contains("run_command"), "{text}");
        assert!(!text.contains("\"readwrite\""), "{text}");
        assert!(text.contains(path), "{text}");
        assert!(text.contains("将报告保存到工作区之外的导出位置"), "{text}");
        let before_choices = panel.rows[0].0.y - 1;
        let buffer = terminal.backend().buffer();
        assert!(
            (panel.rows[0].0.x..panel.rows[0].0.right())
                .all(|x| buffer[(x, before_choices)].symbol().trim().is_empty())
        );
        let last_choice_bottom = panel.rows.last().unwrap().0.bottom();
        assert!(panel.detail_toggle.y > last_choice_bottom);
        panel.handle_key(key(KeyCode::Char('d')));
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        assert!(
            screen(&terminal)
                .split_whitespace()
                .collect::<String>()
                .contains(thread)
        );
        assert!(screen(&terminal).contains("run_command"));
        panel.handle_key(key(KeyCode::End));
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        assert!(screen(&terminal).contains("readwrite"));
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Abort));
    }

    #[tokio::test]
    async fn trusted_scope_and_host_risk_define_summary_even_for_escalated_arguments() {
        use clew::approvals::PermissionRequestScope;
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        let cases = [
            (Action::new("run_command",serde_json::json!({"command":"echo sandbox-stays-enabled","sandbox_permissions":"require_escalated","justification":"连接网络下载依赖"}),None,true).with_permission_scope(PermissionRequestScope{readwrite:vec![],network:true,unrestricted:false}), false),
            (Action::new("run_command",serde_json::json!({"command":"Remove-Item .\\cache -Recurse -Force","additional_permissions":{"readwrite":["D:\\Exports"]},"justification":"只创建文件"}),None,true).with_permission_scope(PermissionRequestScope{readwrite:vec!["D:\\Exports".into()],network:false,unrestricted:false}).with_command_policy_reason("host-force-delete-proof"), true),
        ];
        for (action, dangerous) in cases {
            let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
            let pending = request_action_for_identity(
                &broker,
                Identity {
                    thread_id: "scope-thread".into(),
                    session_id: "scope-session".into(),
                    turn: 1,
                    step: 1,
                    call_id: 1,
                },
                action,
            )
            .await;
            let mut panel = PermissionApprovalPanel::new(broker.clone().into());
            panel.sync();
            let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
            terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
            let text = screen(&terminal);
            assert!(!text.contains("完整命令权限"), "{text}");
            if dangerous {
                assert!(
                    text.contains("Remove-Item .\\cache -Recurse -Force"),
                    "{text}"
                );
                assert!(text.contains("host-force-delete-proof"), "{text}");
                assert!(text.contains("申请理由：只创建文件"), "{text}");
                assert!(text.contains("申请写入位置"), "{text}");
            } else {
                assert!(text.contains("申请网络访问（不限特定域名）"), "{text}");
                assert!(!text.contains("echo sandbox-stays-enabled"), "{text}");
            }
            panel.handle_key(key(KeyCode::Esc));
            assert_eq!(pending.await.unwrap(), Err(ApprovalError::Abort));
        }
    }

    #[tokio::test]
    async fn long_summary_has_scroll_notice_and_blank_rows_before_choices_and_help() {
        use clew::approvals::PermissionRequestScope;
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let action = Action::new("run_command",serde_json::json!({"command":"long-script-hidden","justification":format!("{}summary-tail-proof","需要将导出结果保存到工作区外的位置。".repeat(40))}),None,true).with_permission_scope(PermissionRequestScope{readwrite:vec!["D:\\Exports".into()],network:false,unrestricted:false});
        let pending = request_action_for_identity(
            &broker,
            Identity {
                thread_id: "long-summary".into(),
                session_id: "long-summary-session".into(),
                turn: 1,
                step: 1,
                call_id: 1,
            },
            action,
        )
        .await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        panel.sync();
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        assert!(panel.last_max_scroll > 0);
        assert!(screen(&terminal).contains("PgUp/PgDn"));
        let before = panel.rows[0].0.y - 1;
        assert!((panel.rows[0].0.x..panel.rows[0].0.right()).all(|x| {
            terminal.backend().buffer()[(x, before)]
                .symbol()
                .trim()
                .is_empty()
        }));
        assert!(panel.detail_toggle.y > panel.rows.last().unwrap().0.bottom());
        panel.handle_key(key(KeyCode::End));
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        assert!(screen(&terminal).contains("summary-tail-proof"));
        assert!(screen(&terminal).contains("拒绝此操作"));
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Abort));
    }

    #[tokio::test]
    async fn compact_approval_preserves_complete_arguments_and_request_navigation() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let args = serde_json::json!({
            "command":"echo constrained-review", "cwd":"workspace/subdir",
            "additional_permissions":{"file_system":{"write":["D:\\Exports\\approved"]}},
            "note":format!("{}tail-proof", "long-argument ".repeat(100))
        });
        let first = request_with_arguments(&broker, "first-origin", args).await;
        let second = request(&broker, "second-origin").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        panel.sync();
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        let text = screen(&terminal);
        assert!(text.contains("echo constrained-review"));
        assert!(!text.contains("workspace/subdir"));
        let click = panel.detail_toggle;
        assert!(click.height > 0);
        panel.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: click.x,
            row: click.y,
            modifiers: KeyModifiers::NONE,
        });
        assert!(panel.details);
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        assert!(screen(&terminal).contains("first-origin"));
        assert!(screen(&terminal).contains("轮次：1"));
        assert!(screen(&terminal).contains("workspace/subdir"));
        panel.handle_key(key(KeyCode::End));
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        assert!(screen(&terminal).contains("tail-proof"));
        assert!(panel.rows.is_empty());
        panel.handle_key(key(KeyCode::Tab));
        assert!(!panel.details);
        assert_eq!(panel.selected, 2);
        assert_eq!(panel.scroll, 0);
        assert_eq!(panel.request().unwrap().identity.thread_id, "second-origin");
        panel.handle_key(key(KeyCode::Char('d')));
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(second.await.unwrap(), Err(ApprovalError::Abort));
        assert_eq!(broker.pending().len(), 1);
        panel.handle_key(key(KeyCode::Esc));
        assert_eq!(first.await.unwrap(), Err(ApprovalError::Abort));
    }

    #[tokio::test]
    async fn compact_panels_preserve_selection_and_scroll_in_small_localized_screens() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let pending = request(&broker, "small-origin").await;
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for (width, height) in [(12, 6), (12, 9), (22, 9), (40, 24), (100, 32)] {
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                let mut modes = PermissionModePanel::new(ApprovalMode::Ask, false);
                terminal.draw(|frame| modes.draw(frame, &locale)).unwrap();
                assert!(
                    screen(&terminal).contains('›'),
                    "{language} {width}x{height}: {}",
                    screen(&terminal)
                );
                modes.handle_key(key(KeyCode::Down));
                modes.handle_key(key(KeyCode::Enter));
                terminal.draw(|frame| modes.draw(frame, &locale)).unwrap();
                assert!(modes.error.is_some());
                assert_eq!(modes.current, ApprovalMode::Ask);
                modes.handle_key(key(KeyCode::Down));
                modes.handle_key(key(KeyCode::Enter));
                terminal.draw(|frame| modes.draw(frame, &locale)).unwrap();
                let max_scroll = modes.max_scroll;
                modes.handle_key(key(KeyCode::End));
                terminal.draw(|frame| modes.draw(frame, &locale)).unwrap();
                assert_eq!(modes.scroll, max_scroll);
                if width <= 22 {
                    assert!(max_scroll > 0);
                }
                let mut approval = PermissionApprovalPanel::new(broker.clone().into());
                approval.sync();
                terminal
                    .draw(|frame| approval.draw(frame, &locale))
                    .unwrap();
                assert_eq!(approval.selected, 2);
                assert!(
                    screen(&terminal).contains('›'),
                    "{language} {width}x{height}: {}",
                    screen(&terminal)
                );
                if language == "zh-Hans" {
                    assert!(
                        screen(&terminal).contains("拒绝"),
                        "{width}x{height}: {}",
                        screen(&terminal)
                    );
                }
                approval.handle_key(key(KeyCode::Char('d')));
                terminal
                    .draw(|frame| approval.draw(frame, &locale))
                    .unwrap();
                approval.handle_key(key(KeyCode::End));
                terminal
                    .draw(|frame| approval.draw(frame, &locale))
                    .unwrap();
                assert_eq!(approval.scroll, approval.last_max_scroll);
                approval.handle_key(key(KeyCode::Enter));
                assert_eq!(broker.pending().len(), 1);
            }
        }
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    #[tokio::test]
    async fn request_navigation_responds_only_to_displayed_child() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let first = request(&broker, "child-one").await;
        let second = request(&broker, "child-two").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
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
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        panel.sync();
        broker.set_mode(ApprovalMode::FullAccess).unwrap();
        assert!(!panel.handle_key(key(KeyCode::Enter)));
        assert!(!panel.is_open());
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Stale));
    }

    #[tokio::test]
    async fn forced_ask_hides_and_skips_the_session_grant_choice() {
        use clew::approvals::{Action, AdmissionDecision, Identity};
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        let session = broker.session("thread", "session");
        let cancellation = TurnCancellation::new();
        let mut waiting = Box::pin(session.authorize(
            Identity {
                thread_id: "thread".into(),
                session_id: "session".into(),
                turn: 1,
                step: 1,
                call_id: 1,
            },
            Action::new(
                "mcp__fixture__lookup",
                serde_json::json!({"q":"fixture"}),
                None,
                false,
            ),
            AdmissionDecision::ForceAsk,
            &cancellation,
        ));
        assert!(futures::FutureExt::now_or_never(waiting.as_mut()).is_none());
        let mut panel = PermissionApprovalPanel::new(broker.into());
        panel.sync();
        let locale = LocaleSnapshot::new("en").unwrap();
        let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        let text = screen(&terminal);
        assert!(!text.contains(&locale.format(&messages::approval_allow_session())));
        assert!(!panel.rows.iter().any(|(_, index)| *index == 1));
        panel.handle_key(key(KeyCode::Up));
        assert_eq!(panel.selected, 0, "keyboard skips the hidden choice");
        // A compact approval renders only the selected option. Verify the
        // once label while selected rather than expecting it under Deny.
        terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
        let text = screen(&terminal);
        assert!(text.contains(&locale.format(&messages::approval_allow_once())));
        assert!(!text.contains(&locale.format(&messages::approval_allow_session())));
        panel.handle_key(key(KeyCode::Down));
        assert_eq!(panel.selected, 2);
        panel.handle_key(key(KeyCode::Up));
        panel.handle_key(key(KeyCode::Enter));
        let authorization = waiting.await.unwrap();
        assert_eq!(authorization.decision(), &Decision::Approved);
    }

    #[tokio::test]
    async fn approval_details_and_choices_render_in_all_locales() {
        let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
        let pending = request(&broker, "child-origin").await;
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let mut panel = PermissionApprovalPanel::new(broker.clone().into());
            panel.sync();
            let mut terminal = Terminal::new(TestBackend::new(100, 32)).unwrap();
            terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
            let text = screen(&terminal);
            assert!(!text.contains("child-origin"), "{language}: {text}");
            assert!(text.contains("echo review-target"));
            assert!(
                text.contains(&locale.format(&messages::approval_allow_once())),
                "{language}: {text}"
            );
            assert!(text.contains(&locale.format(&messages::approval_deny())));
            panel.handle_key(key(KeyCode::Char('d')));
            terminal.draw(|frame| panel.draw(frame, &locale)).unwrap();
            assert!(screen(&terminal).contains("child-origin"));
        }
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    struct WaitingReviewer;

    impl clew::approvals::ApprovalReviewer for WaitingReviewer {
        fn review<'a>(
            &'a self,
            _: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Decision> {
            Box::pin(std::future::pending())
        }
    }

    #[tokio::test]
    async fn automatic_review_is_nonmodal_and_does_not_consume_foreground_keys() {
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        broker.set_reviewer(Some(std::sync::Arc::new(WaitingReviewer)));
        let first = request(&broker, "review-child-one").await;
        let second = request(&broker, "review-child-two").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        panel.sync();
        assert!(!panel.is_open());
        assert!(!panel.handle_key(key(KeyCode::Tab)));
        assert!(!panel.handle_key(key(KeyCode::Enter)));
        assert!(!panel.handle_key(key(KeyCode::Esc)));
        assert_eq!(broker.pending().len(), 2);
        broker
            .cancel_request(broker.pending()[1].request_id)
            .unwrap();
        assert_eq!(second.await.unwrap(), Err(ApprovalError::Cancelled));
        assert_eq!(broker.pending()[0].identity.thread_id, "review-child-one");
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(first.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    fn review_state(broker: &ApprovalBroker) -> super::super::TuiState {
        let mut metadata = super::super::tests::metadata();
        metadata.thread_id = "review-root".into();
        metadata.session_id = "session-review-root".into();
        let mut state = super::super::TuiState::new(metadata);
        state.bind_permissions(Some(broker.clone().into()));
        state.begin_turn("question".into());
        let id = state.active_group.unwrap();
        let group = state.conversation.group_mut(id).unwrap();
        group.turn_id = Some(1);
        group.add_tool(1);
        state
    }

    fn review_tool_text(state: &super::super::TuiState) -> String {
        let group = state
            .conversation
            .group(state.active_group.unwrap())
            .unwrap();
        group
            .lines_localized(
                group.segment,
                120,
                &state.conversation.tools,
                None,
                false,
                &LocaleSnapshot::new("zh-Hans").unwrap(),
            )
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[tokio::test]
    async fn automatic_review_projects_tool_state_and_preserves_composer_input() {
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        broker.set_reviewer(Some(std::sync::Arc::new(WaitingReviewer)));
        let mut state = review_state(&broker);
        let pending = request(&broker, "review-root").await;
        state.sync_permissions();
        assert!(!state.permissions_modal_open());
        assert!(review_tool_text(&state).contains("审查中"));
        state.input = "draft".to_owned().into();
        state.delivery.steering_enabled = true;
        state.handle_event(crossterm::event::Event::Paste(" appended".into()));
        assert_eq!(state.input.text, "draft appended");
        assert!(state.escape_cancels_turn());
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
        state.sync_permissions();
        assert!(!review_tool_text(&state).contains("审查中"));
    }

    #[tokio::test]
    async fn automatic_review_projection_requires_the_current_full_identity() {
        for (thread, session, turn, call) in [
            ("other-thread", "session-review-root", 1, 1),
            ("review-root", "other-session", 1, 1),
            ("review-root", "session-review-root", 2, 1),
            ("review-root", "session-review-root", 1, 2),
        ] {
            let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
            broker.set_reviewer(Some(std::sync::Arc::new(WaitingReviewer)));
            let mut state = review_state(&broker);
            let pending = request_for_identity(
                &broker,
                Identity {
                    thread_id: thread.into(),
                    session_id: session.into(),
                    turn,
                    step: 1,
                    call_id: call,
                },
                serde_json::json!({"command":"echo identity"}),
            )
            .await;
            state.sync_permissions();
            assert!(
                !review_tool_text(&state).contains("审查中"),
                "{thread}/{session}/{turn}/{call}"
            );
            assert!(!state.permissions_modal_open());
            broker
                .cancel_request(broker.pending()[0].request_id)
                .unwrap();
            assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
        }
    }

    #[tokio::test]
    async fn automatic_review_projection_does_not_override_started_or_terminal_tools() {
        use super::super::{ActivityNode, ToolStatus};
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        broker.set_reviewer(Some(std::sync::Arc::new(WaitingReviewer)));
        let mut state = review_state(&broker);
        let pending = request(&broker, "review-root").await;
        state.sync_permissions();
        assert!(review_tool_text(&state).contains("审查中"));
        let id = state.active_group.unwrap();
        let tool = state.conversation.group_mut(id).unwrap().add_tool(1);
        tool.status = ToolStatus::Running;
        state.sync_permissions();
        let node = &state.conversation.group(id).unwrap().nodes[0].content;
        assert!(
            matches!(node, ActivityNode::Tool(tool) if !tool.reviewing && tool.status == ToolStatus::Running)
        );
        assert!(!review_tool_text(&state).contains("审查中"));
        state
            .conversation
            .group_mut(id)
            .unwrap()
            .finish(super::super::GroupOutcome::Cancelled, false);
        state.sync_permissions();
        assert!(!review_tool_text(&state).contains("审查中"));
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Cancelled));
    }

    struct ManualFallbackReviewer;
    impl clew::approvals::ApprovalReviewer for ManualFallbackReviewer {
        fn review<'a>(
            &'a self,
            _: &'a ApprovalRequest,
            _: &'a TurnCancellation,
        ) -> futures::future::BoxFuture<'a, Decision> {
            Box::pin(async { Decision::FallbackToUser })
        }
    }

    #[tokio::test]
    async fn automatic_fallback_to_user_keeps_the_manual_modal() {
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        broker.set_reviewer(Some(std::sync::Arc::new(ManualFallbackReviewer)));
        let pending = request(&broker, "fallback-child").await;
        let mut panel = PermissionApprovalPanel::new(broker.clone().into());
        panel.sync();
        assert!(panel.is_open());
        assert_eq!(panel.request().unwrap().mode, ApprovalMode::Ask);
        panel.handle_key(key(KeyCode::Enter));
        assert_eq!(pending.await.unwrap(), Err(ApprovalError::Denied));
    }

    #[tokio::test]
    async fn reader_cancels_current_turn_during_background_review_without_cancelling_child() {
        use super::super::EventReader;
        use futures::{StreamExt, channel::mpsc::unbounded};
        let broker = ApprovalBroker::new(ApprovalMode::Auto, 8);
        broker.set_reviewer(Some(std::sync::Arc::new(WaitingReviewer)));
        let child = request(&broker, "background-child").await;
        let parent_cancel = TurnCancellation::new();
        let active = std::sync::Arc::new(std::sync::Mutex::new(Some(parent_cancel.clone())));
        let (sender, source) = unbounded();
        let mut reader =
            EventReader::from_stream_with_approvals(source, active, Some(broker.clone()));
        sender
            .unbounded_send(Ok(crossterm::event::Event::Key(key(KeyCode::Esc))))
            .unwrap();
        reader.events.next().await.unwrap().unwrap();
        assert!(parent_cancel.is_cancelled());
        assert_eq!(broker.pending().len(), 1);
        broker
            .cancel_request(broker.pending()[0].request_id)
            .unwrap();
        assert_eq!(child.await.unwrap(), Err(ApprovalError::Cancelled));
        reader.acknowledge(false);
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
        state.bind_permissions(Some(broker.clone().into()));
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
        assert!(!screen(&terminal).contains("child-modal"));
        state.handle_key(key(KeyCode::Char('d')));
        terminal
            .draw(|frame| super::super::draw_with_permissions(frame, &mut state))
            .unwrap();
        assert!(screen(&terminal).contains("child-modal"));
        state.handle_key(key(KeyCode::Enter));
        assert_eq!(broker.pending().len(), 1);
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
        state.bind_permissions(Some(broker.clone().into()));
        state.running = true;
        state.input = "/permissions".to_owned().into();
        assert!(matches!(
            state.handle_local_command(),
            Some(UiAction::Continue)
        ));
        assert!(state.permission_modes.is_some());
        assert_eq!(
            state.title_activity(),
            super::super::window_title::Activity::Working
        );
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
    async fn title_activity_prioritizes_real_approval_even_when_parent_is_idle() {
        use super::super::{TuiState, window_title::Activity};
        for running in [false, true] {
            let broker = ApprovalBroker::new(ApprovalMode::Ask, 8);
            let mut state = TuiState::new(super::super::tests::metadata());
            state.bind_permissions(Some(broker.clone().into()));
            state.running = running;
            let expected = if running {
                Activity::Working
            } else {
                Activity::Idle
            };
            assert_eq!(state.title_activity(), expected);
            let pending = request(&broker, "child-title").await;
            state.sync_permissions();
            assert_eq!(state.title_activity(), Activity::NeedsAction);
            state.handle_key(key(KeyCode::Enter));
            assert_eq!(pending.await.unwrap(), Err(ApprovalError::Denied));
            assert_eq!(state.title_activity(), expected);
        }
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
        use clew::{RestoredConversationEntry, RestoredSessionView, ThreadToolCall};
        let mut receipt = clew::approvals::Receipt::new(ApprovalMode::Ask, 7, Decision::Approved);
        receipt.source = clew::approvals::ApprovalSource::User;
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
                state.bind_permissions(Some(broker.clone().into()));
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
