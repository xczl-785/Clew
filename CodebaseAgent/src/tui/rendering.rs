//! Terminal layout and display projections. No delivery or lifecycle decisions.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

pub(super) fn help_height(terminal_height: u16) -> u16 {
    if terminal_height >= 16 {
        3
    } else if terminal_height >= 12 {
        2
    } else {
        1
    }
}

// Shared by measurement, final layout and editing against the last drawn area.
pub(super) fn input_content_width(outer_width: u16) -> u16 {
    outer_width.saturating_sub(6)
}

struct MainLayout {
    header: Rect,
    body: Rect,
    dock: Rect,
    input: Rect,
    help: Rect,
}

impl MainLayout {
    fn new(screen: Rect, dock_height: u16, input_height: u16, help_height: u16) -> Self {
        let areas = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(dock_height),
            Constraint::Length(input_height),
            Constraint::Length(help_height),
        ])
        .split(screen);
        Self {
            header: areas[0],
            body: areas[1],
            dock: areas[2],
            input: areas[3],
            help: areas[4],
        }
    }
}

// Desired height is measured before allocation; final clipping belongs to
// input_geometry because dock pressure can reduce the allocated area.
fn input_requested_height(screen: Rect, help_height: u16, state: &TuiState) -> u16 {
    let width = input_content_width(screen.width);
    let rows = if state.running && !state.delivery.steering_enabled {
        1
    } else {
        state.input.rows(width as usize).len().min(5)
    }
    .min(usize::from(
        screen.height.saturating_sub(6 + help_height).max(1),
    )) as u16;
    let feedback = composer_feedback_lines(state, width)
        .len()
        .min(4)
        .min(screen.height.saturating_sub(8) as usize) as u16;
    rows + 2 + feedback
}

// One calculation owns all internal regions, wrapping, viewport and cursor.
// The outer layout must use the same visible-label decision.
struct InputGeometry {
    background: Rect,
    prompt: Rect,
    body: Rect,
    feedback: Rect,
    feedback_lines: Vec<String>,
    rows: Vec<InputRow>,
    cursor: (u16, u16),
    viewport_row: usize,
    line_hint: Option<(String, Rect)>,
}

fn input_geometry(area: Rect, state: &TuiState) -> InputGeometry {
    let width = input_content_width(area.width);
    let feedback_lines = composer_feedback_lines(state, width);
    let feedback_height = feedback_lines
        .len()
        .min(4)
        .min(area.height.saturating_sub(3) as usize) as u16;
    let height = area.height.saturating_sub(2 + feedback_height).max(1) as usize;
    let rows = state.input.rows(width as usize);
    let cursor = state.input.position(&rows);
    let mut viewport_row = state.input.viewport_row.min(cursor.0);
    if cursor.0 >= viewport_row + height {
        viewport_row = cursor.0 + 1 - height;
    }
    viewport_row = viewport_row.min(rows.len().saturating_sub(height));
    let line_hint = if (!state.running || state.delivery.steering_enabled)
        && rows.len() > height
        && area.height >= 3
    {
        let hint = state.locale.format(&messages::render_input_lines(
            rows.len() as u64,
            (viewport_row + height).min(rows.len()) as u64,
            (viewport_row + 1) as u64,
        ));
        (hint.width() + 4 <= usize::from(area.width)).then(|| {
            let hint_area = Rect::new(
                area.right() - 2 - hint.width() as u16,
                area.bottom() - 1,
                hint.width() as u16,
                1,
            );
            (hint, hint_area)
        })
    } else {
        None
    };
    let body = Rect::new(area.x + 4, area.y + 1, width, height as u16);
    InputGeometry {
        background: Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        ),
        prompt: Rect::new(area.x + 2, body.y, 2, 1),
        body,
        feedback: Rect::new(
            body.x,
            area.bottom().saturating_sub(feedback_height + 1),
            width,
            feedback_height,
        ),
        feedback_lines,
        rows,
        cursor: (
            body.x + (cursor.1 as u16).min(body.width),
            body.y + (cursor.0 - viewport_row) as u16,
        ),
        viewport_row,
        line_hint,
    }
}

pub(super) fn draw(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    state.readonly_surfaces.clear();
    if let Some(popup) = &mut state.sessions {
        popup.area = Rect::default();
    }
    state.input_region = Rect::default();
    state.input_body = Rect::default();
    state.observation_toggle = Rect::default();
    state.observation_auto = Rect::default();
    if frame.area().width < 12 || frame.area().height < 9 {
        state.body_area = Rect::default();
        state.update_regions();
        state.scroll_drag = None;
        frame.render_widget(
            Paragraph::new(state.locale.format(&messages::render_terminal_small())),
            frame.area(),
        );
        if let Some(management) = state.management.as_mut() {
            modal::dim(frame);
            management.draw_localized(frame, &state.locale);
        } else if state.skill_management_open {
            draw_skill_management(frame, state);
        }
        return;
    }
    frame.render_widget(
        Block::default().style(Style::default().fg(theme::TEXT).bg(theme::BACKGROUND)),
        frame.area(),
    );
    let help_lines = help_height(frame.area().height);
    let input_height = input_requested_height(frame.area(), help_lines, state);
    let dock_width = frame.area().width;
    let model_width = compact_model_label_localized(
        state.model_presentation.as_ref(),
        dock_width.saturating_sub(4),
        &state.locale,
    )
    .width() as u16;
    // Share the bottom row only when both columns remain readable. The model
    // stays anchored to the composer; queue growth consumes conversation space.
    let shared_dock =
        state.model_access_notice.is_none() && dock_width >= model_width.saturating_add(40);
    let pending_width = if shared_dock {
        dock_width.saturating_sub(model_width + 8)
    } else {
        dock_width.saturating_sub(6)
    };
    let pending_lines = state.pending_lines(pending_width);
    let model_height = 1 + u16::from(state.model_access_notice.is_some());
    let dock_height = if shared_dock {
        (pending_lines.len() as u16).max(model_height)
    } else {
        pending_lines.len() as u16 + model_height
    };
    let layout = |help_lines| MainLayout::new(frame.area(), dock_height, input_height, help_lines);
    let mut sections = layout(help_lines);
    let mut input = input_geometry(sections.input, state);
    if help_lines == 3
        && state.management.is_none()
        && state.models.is_none()
        && state.sessions.is_none()
        && state.app_settings.is_none()
        && input.line_hint.is_none()
    {
        let compact = layout(2);
        let compact_input = input_geometry(compact.input, state);
        if compact_input.line_hint.is_none() {
            sections = compact;
            input = compact_input;
        }
    }
    draw_header(frame, sections.header, state);
    draw_body(frame, sections.body, state);
    let dock = sections.dock;
    let model_height = model_height.min(dock.height);
    let model_area = Rect::new(
        dock.x,
        dock.bottom().saturating_sub(model_height),
        dock.width,
        model_height,
    );
    let pending_height = if shared_dock {
        dock.height
    } else {
        dock.height.saturating_sub(model_height)
    };
    frame.render_widget(
        Paragraph::new(pending_lines.join("\n")).style(Style::default().fg(theme::WARNING)),
        Rect::new(dock.x + 4, dock.y, pending_width, pending_height),
    );
    if model_height > 0 {
        draw_model_summary(frame, model_area, state);
    }
    state.input_region = sections.input;
    draw_input(frame, sections.input, state, input);
    draw_help(frame, sections.help, state);
    if let Some(management) = state.management.as_mut() {
        modal::dim(frame);
        management.draw_localized(frame, &state.locale);
    } else if state.models.is_some() {
        draw_models(frame, state);
    } else if state.sessions.is_some() {
        session_picker::draw_localized(
            frame,
            state.sessions.as_mut().expect("session popup is open"),
            &state.locale,
        );
    } else if state.skill_management_open {
        draw_skill_management(frame, state);
    } else {
        state.sync_skill_popup();
        if state.focus == Focus::Input && state.skill_popup.is_open() {
            let height = state
                .skill_popup
                .height()
                .min(sections.input.y.saturating_sub(frame.area().y));
            let area = Rect::new(
                sections.input.x,
                sections.input.y.saturating_sub(height),
                sections.input.width,
                height,
            );
            state.skill_popup.draw(
                frame,
                area,
                &state.locale,
                &state.locale.format(&messages::skills_popup_title()),
                &state.locale.format(&messages::skills_popup_hint()),
                &state.locale.format(&messages::skills_popup_empty()),
            );
        } else {
            draw_slash_suggestions(frame, sections.input, state);
        }
    }
    if state.app_settings.is_some() {
        settings_panel::draw(frame, state);
    }
    state.paint_readonly_selection(frame);
}

fn draw_skill_management(frame: &mut ratatui::Frame<'_>, state: &TuiState) {
    let screen = frame.area();
    let width = screen.width.saturating_sub(2).min(100);
    let height = screen.height.saturating_sub(2).min(16);
    if width < 4 || height < 4 {
        frame.render_widget(Clear, screen);
        let label = state
            .skill_list
            .get(state.skill_management_selection)
            .map(|entry| {
                format!(
                    "{} · Esc",
                    super::skill_popup::display_label(
                        entry.package.name(),
                        entry.package.display_name()
                    )
                )
            })
            .unwrap_or_else(|| "Skills · Esc".into());
        frame.render_widget(Paragraph::new(label), screen);
        return;
    }
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = Block::default()
        .borders(Borders::ALL)
        .title(state.locale.format(&messages::skills_manage_title()));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let details = inner.height >= 5;
    let reserved = if details { 3 } else { 1 };
    let rows = inner.height.saturating_sub(reserved).max(1) as usize;
    let start = state
        .skill_management_selection
        .saturating_sub(rows.saturating_sub(1));
    let mut lines = Vec::new();
    for (index, entry) in state.skill_list.iter().enumerate().skip(start).take(rows) {
        let selected = index == state.skill_management_selection;
        let text = format!(
            "{} {} {} — {}",
            if selected { "›" } else { " " },
            if entry.enabled { "[✓]" } else { "[ ]" },
            super::skill_popup::display_label(entry.package.name(), entry.package.display_name()),
            entry.package.short_description()
        );
        lines.push(Line::styled(
            text,
            if selected {
                Style::default().fg(theme::ACCENT)
            } else {
                Style::default()
            },
        ));
    }
    if state.skill_list.is_empty() {
        lines.push(Line::raw(
            state.locale.format(&messages::skills_popup_empty()),
        ));
    }
    frame.render_widget(
        Paragraph::new(lines),
        Rect::new(inner.x, inner.y, inner.width, rows as u16),
    );
    if details && let Some(entry) = state.skill_list.get(state.skill_management_selection) {
        let path = entry.package.id().path().display().to_string();
        let display = path.strip_prefix("\\\\?\\").unwrap_or(&path);
        frame.render_widget(
            Paragraph::new(display),
            Rect::new(inner.x, inner.bottom().saturating_sub(3), inner.width, 1),
        );
    }
    let diagnostics = state
        .skills
        .as_ref()
        .and_then(|session| session.catalog())
        .and_then(|catalog| {
            if !catalog.is_complete() {
                Some(state.locale.format(&messages::skills_incomplete()))
            } else {
                catalog.diagnostics().first().map(|diagnostic| {
                    state.locale.format(&messages::skills_diagnostic(
                        diagnostic.path.display().to_string(),
                        diagnostic.error.to_string(),
                    ))
                })
            }
        })
        .unwrap_or_default();
    let feedback = state
        .skill_management_feedback
        .as_ref()
        .map(|text| state.locale.text(text));
    if details || feedback.is_some() {
        frame.render_widget(
            Paragraph::new(feedback.unwrap_or(diagnostics)).style(Style::default().fg(
                if state.skill_management_feedback.is_some() {
                    theme::ERROR
                } else {
                    theme::WARNING
                },
            )),
            Rect::new(inner.x, inner.bottom().saturating_sub(2), inner.width, 1),
        );
    }
    frame.render_widget(
        Paragraph::new(state.locale.format(&messages::skills_manage_hint())),
        Rect::new(inner.x, inner.bottom().saturating_sub(1), inner.width, 1),
    );
}

pub(super) fn draw_models(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let popup = state.models.as_mut().unwrap();
    let screen = frame.area();
    let width = screen.width.saturating_sub(2).min(90);
    let height = screen.height.saturating_sub(2).min(18);
    let area = Rect::new(
        screen.x + (screen.width - width) / 2,
        screen.y + (screen.height - height) / 2,
        width,
        height,
    );
    frame.render_widget(Clear, area);
    let block = Block::default()
        .title(state.locale.format(&messages::render_models_title()))
        .borders(Borders::ALL)
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL));
    let inner = block.inner(area);
    frame.render_widget(block, area);
    let rows = Layout::vertical([
        Constraint::Length(
            inner
                .height
                .saturating_sub(4)
                .min(state.model_profiles.len() as u16)
                .max(1),
        ),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .split(inner);
    let items = state
        .model_profiles
        .iter()
        .map(|item| {
            ListItem::new(format!(
                "{} {}{}",
                if item.current { "●" } else { " " },
                item.profile_name,
                if item.unavailable_reason.is_some() {
                    state.locale.format(&messages::render_model_unavailable())
                } else {
                    String::new()
                }
            ))
        })
        .collect::<Vec<_>>();
    let mut selection = ListState::default().with_selected(Some(popup.selected));
    frame.render_stateful_widget(
        List::new(items).highlight_style(Style::default().bg(theme::SELECTED)),
        rows[0],
        &mut selection,
    );
    let detail = state
        .model_profiles
        .get(popup.selected)
        .map(|item| {
            format!(
                "{}\n{}",
                item.model_identity
                    .replace(" / ", "\n")
                    .replace(" · ", "\n"),
                item.unavailable_reason
                    .as_ref()
                    .map(|text| state.locale.text(text))
                    .unwrap_or_else(|| if item.current {
                        state.locale.format(&messages::render_model_current())
                    } else {
                        state.locale.format(&messages::render_model_switch())
                    })
            )
        })
        .unwrap_or_else(|| {
            state
                .locale
                .format(&messages::render_models_empty())
                .to_owned()
        });
    let detail = popup.error.as_ref().map_or(detail.clone(), |error| {
        format!("{}\n\n{detail}", state.locale.text(error))
    });
    let detail = state.readonly_text("model-details", &detail);
    let detail_lines = wrap_conversation(&detail, rows[1].width);
    let popup = state.models.as_mut().unwrap();
    popup.detail_max_scroll = detail_lines
        .len()
        .saturating_sub(usize::from(rows[1].height))
        .min(usize::from(u16::MAX)) as u16;
    popup.detail_scroll = popup.detail_scroll.min(popup.detail_max_scroll);
    let offset = usize::from(popup.detail_scroll);
    frame.render_widget(
        Paragraph::new(detail_lines.join("\n"))
            .wrap(ratatui::widgets::Wrap { trim: false })
            .scroll((popup.detail_scroll, 0)),
        rows[1],
    );
    if state.management.is_none() && state.app_settings.is_none() {
        state.register_readonly_surface("model-details", rows[1], &detail, offset);
    }
    frame.render_widget(
        Paragraph::new(if rows[2].width < 30 {
            "↑↓ Enter Esc · PgDn".to_owned()
        } else {
            state.locale.format(&messages::render_models_help())
        })
        .style(Style::default().fg(theme::MUTED)),
        rows[2],
    );
}

pub(super) fn draw_slash_suggestions(
    frame: &mut ratatui::Frame<'_>,
    input_area: Rect,
    state: &TuiState,
) {
    let suggestions = state.slash_suggestions();
    if suggestions.is_empty() {
        return;
    }
    let width = input_area.width.min(60);
    let item_lines = if width >= 42 { 1 } else { 2 };
    let height = (suggestions.len() as u16 * item_lines + 2)
        .min(9)
        .min(input_area.y);
    if height < 3 {
        return;
    }
    let area = Rect::new(
        input_area.x,
        input_area.y.saturating_sub(height),
        width,
        height,
    );
    let items = suggestions
        .iter()
        .map(|command| {
            let available = width.saturating_sub(4);
            let name_style = Style::default().fg(theme::ACCENT);
            let description_style = Style::default().fg(theme::MUTED);
            let lines = if item_lines == 1 {
                vec![Line::from(vec![
                    Span::styled(format!("{:<12}", command.name), name_style),
                    Span::styled(
                        truncate_columns(
                            &command.description_localized(&state.input.text, &state.locale),
                            available.saturating_sub(12),
                        ),
                        description_style,
                    ),
                ])]
            } else {
                vec![
                    Line::styled(truncate_columns(command.name, available), name_style),
                    Line::styled(
                        truncate_columns(
                            &command.description_localized(&state.input.text, &state.locale),
                            available,
                        ),
                        description_style,
                    ),
                ]
            };
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    let mut list_state = ListState::default().with_selected(Some(
        state
            .slash_selection
            .min(suggestions.len().saturating_sub(1)),
    ));
    frame.render_widget(Clear, area);
    frame.render_stateful_widget(
        List::new(items)
            .style(Style::default().fg(theme::TEXT).bg(theme::PANEL))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(theme::LINE))
                    .title_style(Style::default().fg(theme::ACCENT))
                    .title(state.locale.format(&messages::render_commands_title())),
            )
            .highlight_symbol("> ")
            .highlight_style(
                Style::default()
                    .bg(theme::SELECTED)
                    .fg(theme::ACCENT)
                    .add_modifier(Modifier::BOLD),
            ),
        area,
        &mut list_state,
    );
}

pub(super) fn truncate_columns(text: &str, width: u16) -> String {
    if text.width() <= usize::from(width) {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    let mut result = String::new();
    let mut columns = 0;
    for ch in text.chars() {
        let size = UnicodeWidthChar::width(ch).unwrap_or(0);
        if columns + size > usize::from(width - 1) {
            break;
        }
        result.push(ch);
        columns += size;
    }
    result.push('…');
    result
}

pub(super) fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([
        Constraint::Percentage((100 - percent_y) / 2),
        Constraint::Percentage(percent_y),
        Constraint::Percentage((100 - percent_y) / 2),
    ])
    .split(area);
    Layout::horizontal([
        Constraint::Percentage((100 - percent_x) / 2),
        Constraint::Percentage(percent_x),
        Constraint::Percentage((100 - percent_x) / 2),
    ])
    .split(vertical[1])[1]
}

pub(super) fn contains(area: Rect, column: u16, row: u16) -> bool {
    column >= area.x
        && column < area.x.saturating_add(area.width)
        && row >= area.y
        && row < area.y.saturating_add(area.height)
}

pub(super) fn draw_header(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    state.observation_toggle = Rect::default();
    state.observation_auto = Rect::default();
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::BACKGROUND)),
        area,
    );
    if area.height == 0 {
        return;
    }
    let columns = Layout::horizontal([
        Constraint::Percentage(33),
        Constraint::Percentage(34),
        Constraint::Percentage(33),
    ])
    .split(Rect::new(area.x, area.y, area.width, 1));
    let context = context_summary(state, columns[1].width);
    let context_color = if state
        .context_gauge
        .is_some_and(|gauge| gauge.phase != ContextGaugePhase::Normal)
    {
        theme::WARNING
    } else {
        theme::MUTED
    };
    frame.render_widget(
        Paragraph::new(context)
            .alignment(Alignment::Center)
            .style(Style::default().fg(context_color)),
        columns[1],
    );
    let mode = match state.observation_mode {
        ObservationMode::Auto => state.locale.format(&messages::render_observation_auto()),
        ObservationMode::Hidden => state.locale.format(&messages::render_observation_hidden()),
        ObservationMode::Open => state.locale.format(&messages::render_observation_open()),
    };
    let controls = state
        .locale
        .format(&messages::render_observation_control(mode));
    let controls_width = controls.width() as u16;
    let control_space = controls_width + 9;
    let brand_width = columns[0].width.saturating_sub(2);
    let short = state
        .repository_root
        .trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(&state.repository_root);
    let brand = if brand_width > 22 {
        format!("CodebaseAgent / {short}")
    } else {
        "CodebaseAgent".to_owned()
    };
    frame.render_widget(
        Paragraph::new(brand).style(
            Style::default()
                .fg(theme::ACCENT)
                .add_modifier(Modifier::BOLD),
        ),
        Rect::new(columns[0].x + 2, area.y, brand_width, 1),
    );
    if columns[2].width >= control_space + 2 {
        state.observation_toggle =
            Rect::new(area.right() - control_space - 1, area.y, controls_width, 1);
        state.observation_auto = Rect::new(area.right() - 7, area.y, 6, 1);
        frame.render_widget(
            Paragraph::new(controls).style(Style::default().fg(theme::ACCENT)),
            state.observation_toggle,
        );
        frame.render_widget(
            Paragraph::new(state.locale.format(&messages::render_observation_reset()))
                .style(Style::default().fg(theme::MUTED)),
            state.observation_auto,
        );
    } else if columns[2].width >= 5 {
        state.observation_toggle = Rect::new(area.right() - 5, area.y, 4, 1);
        frame.render_widget(
            Paragraph::new("[F2]").style(Style::default().fg(theme::ACCENT)),
            state.observation_toggle,
        );
    }
}

pub(super) fn metadata_text(state: &TuiState) -> String {
    let identity = if state.thread_id == "new" && state.session_id == "not-started" {
        state
            .locale
            .format(&messages::render_new_conversation())
            .to_owned()
    } else {
        state.locale.format(&messages::render_identity(
            &state.session_id,
            &state.thread_id,
        ))
    };
    let context = state.context_gauge.map_or_else(
        || state.locale.format(&messages::render_context_unmeasured()),
        |gauge| format_context_gauge_localized(gauge, &state.locale),
    );
    let guidance =
        context_guidance_localized(state.context_gauge, &state.locale).unwrap_or_default();
    state.locale.format(&messages::render_metadata(
        state.activity.label(&state.locale),
        state
            .configuration_details
            .clone()
            .unwrap_or_else(|| messages::render_configuration_valid().into()),
        context,
        composer_feedback_text(state)
            .unwrap_or_else(|| state.locale.format(&messages::render_feedback_none())),
        guidance,
        identity,
        &state.model_identity,
        &state.repository_root,
    ))
}

pub(super) fn context_summary(state: &TuiState, width: u16) -> String {
    state
        .context_gauge
        .map(|gauge| {
            let percentage =
                100.0 * gauge.tokens as f64 / gauge.input_capacity_tokens.max(1) as f64;
            let values = state.locale.format(&messages::render_context_values(
                format_tokens(gauge.input_capacity_tokens),
                format!("{percentage:.1}"),
                format_tokens(gauge.tokens),
            ));
            let phase = match gauge.phase {
                ContextGaugePhase::Normal => {
                    return [
                        values,
                        state
                            .locale
                            .format(&messages::render_context_percent(format!(
                                "{percentage:.1}"
                            ))),
                        format!("{percentage:.1}%"),
                    ]
                    .into_iter()
                    .find(|text| text.width() <= usize::from(width))
                    .unwrap_or_else(|| format!("{percentage:.0}%"));
                }
                ContextGaugePhase::Approaching => {
                    state.locale.format(&messages::render_context_approaching())
                }
                ContextGaugePhase::AtThreshold => {
                    state.locale.format(&messages::render_context_threshold())
                }
                ContextGaugePhase::Compacting => {
                    state.locale.format(&messages::render_context_compacting())
                }
                ContextGaugePhase::CompactionFailed => {
                    state.locale.format(&messages::render_context_failed())
                }
            };
            [
                format!("{phase} | {values}"),
                values,
                format!("{phase} | {percentage:.1}%"),
                phase.to_owned(),
            ]
            .into_iter()
            .find(|text| text.width() <= usize::from(width))
            .unwrap_or_else(|| phase.to_owned())
        })
        .unwrap_or_else(|| {
            state
                .locale
                .format(&messages::render_context_unmeasured())
                .to_owned()
        })
}

pub(super) fn compact_model_label_localized(
    presentation: Option<&crate::app_config::ModelPresentation>,
    width: u16,
    locale: &LocaleSnapshot,
) -> String {
    if width == 0 {
        return String::new();
    }
    let Some(model) = presentation else {
        return truncate_columns(&locale.format(&messages::render_model_none()), width);
    };
    let policy = match &model.reasoning {
        codebase_agent::ReasoningPolicy::Off => {
            locale.format(&messages::render_reasoning_off()).to_owned()
        }
        codebase_agent::ReasoningPolicy::ServiceDefault => locale
            .format(&messages::render_reasoning_default())
            .to_owned(),
        codebase_agent::ReasoningPolicy::Enabled { effort: None } => {
            locale.format(&messages::render_reasoning_on()).to_owned()
        }
        codebase_agent::ReasoningPolicy::Enabled {
            effort: Some(effort),
        } => locale.format(&messages::render_reasoning_effort(effort.to_string())),
    };
    if usize::from(width) <= policy.width() + 3 {
        return truncate_columns(&policy, width);
    }
    format!(
        "{} · {policy}",
        truncate_columns(&model.name, width.saturating_sub(policy.width() as u16 + 3))
    )
}

pub(super) fn draw_model_summary(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let available = area.width.saturating_sub(4);
    if let Some(notice) = state.model_access_notice {
        let text = notice.label_localized(available, &state.locale);
        frame.render_widget(
            Paragraph::new(text)
                .alignment(Alignment::Right)
                .style(Style::default().fg(theme::WARNING)),
            Rect::new(area.x + 2, area.y, available, 1),
        );
    }
    let model =
        compact_model_label_localized(state.model_presentation.as_ref(), available, &state.locale);
    let width = (model.width() as u16).min(available);
    frame.render_widget(
        Paragraph::new(model).style(Style::default().fg(theme::MUTED)),
        Rect::new(
            area.right().saturating_sub(width + 2),
            area.bottom().saturating_sub(1),
            width,
            1,
        ),
    );
}

pub(super) fn context_guidance_localized(
    gauge: Option<ContextGauge>,
    locale: &LocaleSnapshot,
) -> Option<String> {
    matches!(
        gauge.map(|value| value.phase),
        Some(ContextGaugePhase::Approaching | ContextGaugePhase::AtThreshold)
    )
    .then(|| locale.format(&messages::render_context_guidance()))
}

pub(super) fn format_context_gauge_localized(
    gauge: ContextGauge,
    locale: &LocaleSnapshot,
) -> String {
    let percentage = if gauge.input_capacity_tokens == 0 {
        0.0
    } else {
        gauge.tokens as f64 * 100.0 / gauge.input_capacity_tokens as f64
    };
    let phase = match gauge.phase {
        ContextGaugePhase::Normal => messages::render_context_normal(),
        ContextGaugePhase::Approaching => messages::render_context_approaching(),
        ContextGaugePhase::AtThreshold => messages::render_context_threshold(),
        ContextGaugePhase::Compacting => messages::render_context_compacting(),
        ContextGaugePhase::CompactionFailed => messages::render_context_failed(),
    };
    let source = match gauge.source {
        ContextTokenSource::Estimated => messages::render_context_estimated(),
        ContextTokenSource::Hybrid => messages::render_context_hybrid(),
    };
    locale.format(&messages::render_context_gauge(
        format_tokens(gauge.input_capacity_tokens),
        format!("{percentage:.1}"),
        phase,
        source,
        format_tokens(gauge.threshold_tokens),
        format_tokens(gauge.tokens),
    ))
}

pub(super) fn format_tokens(tokens: u64) -> String {
    if tokens >= 1_000_000 {
        format!("{:.2}M", tokens as f64 / 1_000_000.0)
    } else if tokens >= 1_000 {
        format!("{:.1}K", tokens as f64 / 1_000.0)
    } else {
        tokens.to_string()
    }
}

#[cfg(test)]
pub(super) fn conversation_lines(entries: &[String], width: u16) -> Vec<ConversationLine> {
    let conversation = Conversation::from(entries.to_vec());
    let mut lines = Vec::new();
    for message in &conversation.messages {
        lines.extend(message_lines(message, width));
        if message.id + 1 < entries.len() {
            lines.push(ConversationLine {
                copy: super::copy_text::CopyRow::default(),
                decoration: MessageDecoration::default(),
                is_header: false,
                text: String::new(),
                spans: Vec::new(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry: message.id,
                    byte: message.source.len() + 1,
                },
                presentation: MessagePresentation::Plain,
            });
        }
    }
    lines
}

#[cfg(test)]
pub(super) fn message_lines(message: &DisplayMessage, width: u16) -> Vec<ConversationLine> {
    message_lines_localized(message, width, &LocaleSnapshot::new("zh-Hans").unwrap())
}

/// Project a message without rewriting its source or changing model-content byte anchors.
pub(super) fn message_lines_localized(
    message: &DisplayMessage,
    width: u16,
    locale: &LocaleSnapshot,
) -> Vec<ConversationLine> {
    let mut lines = Vec::new();
    let presentation = message.presentation;
    let conversational = matches!(
        presentation,
        MessagePresentation::User | MessagePresentation::Agent
    );
    let local_notice = matches!(
        presentation,
        MessagePresentation::LocalNotice | MessagePresentation::LocalError
    );
    let message_inset = if (conversational || local_notice) && width >= 4 {
        2
    } else {
        0
    };
    let inset = matches!(
        presentation,
        MessagePresentation::User | MessagePresentation::Error
    );
    let plain_width = if conversational || local_notice {
        width.saturating_sub(message_inset).max(1)
    } else if inset {
        width.saturating_sub(2).max(1)
    } else {
        width
    };
    let role = match presentation {
        MessagePresentation::User => Some(messages::role_user()),
        MessagePresentation::Agent => Some(messages::role_agent()),
        MessagePresentation::Error => Some(messages::role_error()),
        MessagePresentation::System => Some(messages::role_system()),
        _ => None,
    };
    let has_role = role.is_some();
    if let Some(role) =
        role.filter(|_| !conversational || message.delivery != DeliveryState::Delivered)
    {
        let role = locale.format(&role);
        let label = match message.delivery {
            _ if !conversational => role,
            DeliveryState::Submitting => locale.format(&messages::render_delivery_submitting()),
            DeliveryState::SubmissionFailed => {
                locale.format(&messages::render_delivery_submission_failed())
            }
            DeliveryState::Audit => locale.format(&messages::render_delivery_audit()),
            DeliveryState::Preview => locale.format(&messages::render_delivery_preview()),
            DeliveryState::Delivered => role,
        };
        append_caption(
            &mut lines,
            &label,
            plain_width,
            message,
            conversational,
            locale,
        );
    }
    let product = message.product.as_ref().map(|text| locale.text(text));
    let body_start = if has_role { message.body_start } else { 0 };
    let body = product.as_deref().unwrap_or(&message.source[body_start..]);
    let first_body = lines.len();
    if matches!(message.format, ContentFormat::Markdown) && product.is_none() {
        for line in markdown::render(body, if conversational { plain_width } else { width }) {
            lines.push(ConversationLine {
                copy: line.copy,
                decoration: MessageDecoration::default(),
                is_header: false,
                text: line
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry: message.id,
                    byte: body_start + line.byte,
                },
                presentation,
                spans: line.spans,
            });
        }
    } else {
        append_plain(
            &mut lines,
            body,
            plain_width,
            message,
            body_start,
            product.is_none(),
        );
    }
    if let Some(elapsed_ms) = message.elapsed_ms {
        elapsed::append_footer(
            &mut lines,
            message,
            if conversational { plain_width } else { width },
            elapsed_ms,
            locale,
        );
    }
    if conversational || local_notice {
        for (index, line) in lines.iter_mut().enumerate() {
            line.copy = std::mem::take(&mut line.copy).shift(message_inset);
            line.decoration = MessageDecoration {
                inset: message_inset,
                marker: (index == first_body && message_inset > 0).then_some(
                    if matches!(presentation, MessagePresentation::User) {
                        "› "
                    } else if matches!(presentation, MessagePresentation::LocalError) {
                        "! "
                    } else if local_notice {
                        "\u{2022} "
                    } else {
                        "◇ "
                    },
                ),
                background: matches!(presentation, MessagePresentation::User),
            };
        }
    }
    if matches!(presentation, MessagePresentation::User) {
        append_user_padding(&mut lines, message);
    }
    lines
}

fn append_caption(
    lines: &mut Vec<ConversationLine>,
    label: &str,
    width: u16,
    message: &DisplayMessage,
    conversational: bool,
    locale: &LocaleSnapshot,
) {
    let header_start = lines.len();
    append_plain(lines, label, width, message, 0, false);
    // Highlight only the localized delivery qualifier, never source content.
    let qualifier = locale.format(&messages::render_delivery_audit());
    let warning = conversational
        .then(|| label.find(&qualifier))
        .flatten()
        .map(|start| start..start + qualifier.len());
    let mut offset = 0;
    for line in &mut lines[header_start..] {
        line.is_header = true;
        if conversational {
            let end = offset + line.text.len();
            line.spans = if let Some(range) = warning
                .as_ref()
                .filter(|range| range.start < end && range.end > offset)
            {
                let start = range.start.saturating_sub(offset);
                let stop = range.end.min(end) - offset;
                vec![
                    Span::styled(
                        line.text[..start].to_owned(),
                        Style::default().fg(theme::MUTED),
                    ),
                    Span::styled(
                        line.text[start..stop].to_owned(),
                        Style::default().fg(theme::WARNING),
                    ),
                    Span::styled(
                        line.text[stop..].to_owned(),
                        Style::default().fg(theme::MUTED),
                    ),
                ]
            } else {
                vec![Span::styled(
                    line.text.clone(),
                    Style::default().fg(theme::MUTED),
                )]
            };
            offset = end;
        }
    }
}

fn append_user_padding(lines: &mut Vec<ConversationLine>, message: &DisplayMessage) {
    let presentation = message.presentation;
    // Background padding is display-only. Keep all body byte positions intact,
    // and place decorative rows at the source boundaries rather than inserting
    // newline characters into the message or borrowing the entry separator.
    let padding = |position| ConversationLine {
        copy: super::copy_text::CopyRow::default(),
        decoration: MessageDecoration {
            background: true,
            ..MessageDecoration::default()
        },
        is_header: false,
        text: String::new(),
        spans: Vec::new(),
        position,
        presentation,
    };
    let last = lines
        .last()
        .expect("plain user body produces a row")
        .position;
    let bottom = ConversationPosition {
        byte: message.source.len().max(last.byte),
        ..last
    };
    lines.insert(
        0,
        padding(ConversationPosition {
            entry: message.id,
            part: 0,
            field: 0,
            byte: 0,
        }),
    );
    lines.push(padding(bottom));
}

fn append_plain(
    lines: &mut Vec<ConversationLine>,
    text: &str,
    width: u16,
    message: &DisplayMessage,
    source_start: usize,
    source_offsets: bool,
) {
    lines.extend(plain_lines(
        text,
        width,
        ConversationPosition {
            entry: message.id,
            part: 0,
            field: 0,
            byte: source_start,
        },
        message.presentation,
        source_offsets,
    ));
}

pub(super) fn plain_lines(
    text: &str,
    width: u16,
    origin: ConversationPosition,
    presentation: MessagePresentation,
    source_offsets: bool,
) -> Vec<ConversationLine> {
    let mut lines = Vec::new();
    let mut byte = origin.byte;
    for logical_line in text.split('\n') {
        let mut start = 0;
        let mut columns = 0;
        let mut push = |start: usize, end: usize| {
            lines.push(ConversationLine {
                copy: super::copy_text::CopyRow::plain(&logical_line[start..end], start > 0),
                decoration: MessageDecoration::default(),
                is_header: false,
                spans: Vec::new(),
                text: logical_line[start..end].to_owned(),
                position: ConversationPosition {
                    byte: if source_offsets {
                        byte + start
                    } else {
                        origin.byte
                    },
                    ..origin
                },
                presentation,
            })
        };
        for (index, grapheme) in logical_line.grapheme_indices(true) {
            let character_width = grapheme.width();
            if index > start && columns + character_width > usize::from(width) {
                push(start, index);
                start = index;
                columns = 0;
            }
            columns += character_width;
        }
        push(start, logical_line.len());
        byte += logical_line.len() + 1;
    }
    lines
}

pub(super) fn update_conversation_viewport(state: &mut TuiState) {
    let (conversation, activity, active_group, active_answer, running) = state
        .selection_snapshot
        .as_ref()
        .map(|snapshot| {
            (
                &snapshot.conversation,
                &snapshot.activity,
                snapshot.active_group,
                snapshot.active_answer,
                snapshot.running,
            )
        })
        .unwrap_or((
            &state.conversation,
            &state.activity,
            state.active_group,
            state.active_answer,
            state.running,
        ));
    let content = state.regions.conversation_content();
    if content.width == 0 || content.height == 0 {
        return;
    }
    let cache = &mut state.conversation_layout;
    let viewport = &mut state.conversation_scroll;
    if viewport.follow_tail {
        cache.anchor = None;
        state.conversation_unread = 0;
    } else {
        if viewport.offset != cache.projected_offset || cache.anchor.is_none() {
            cache.anchor = cache.lines.get(viewport.offset).map(|line| line.position);
        }
        state.conversation_unread = state.conversation_unread.saturating_add(
            conversation
                .messages
                .iter()
                .enumerate()
                .filter(|(index, message)| {
                    cache.messages.get(*index).is_none_or(|cached| {
                        cached.id != message.id || cached.revision != message.revision
                    })
                })
                .count(),
        );
    }
    let content_width = content.width;
    let changed = cache.messages.len() != conversation.len()
        || cache
            .messages
            .iter()
            .zip(&conversation.messages)
            .any(|(cached, message)| {
                cached.id != message.id || cached.revision != message.revision
            });
    if changed || cache.width != content_width {
        let previous = std::mem::take(&mut cache.messages);
        let width_changed = cache.width != content_width;
        cache.lines.clear();
        let mut separator = None;
        for (index, message) in conversation.messages.iter().enumerate() {
            let lines = if !width_changed {
                previous
                    .get(index)
                    .filter(|cached| cached.id == message.id && cached.revision == message.revision)
                    .map(|cached| cached.lines.clone())
            } else {
                None
            }
            .unwrap_or_else(|| match conversation.group(message.id) {
                Some(group) => group.lines_localized(
                    message.id,
                    content_width,
                    &conversation.tools,
                    if conversation.is_group_segment(message.id, active_group) {
                        Some(activity)
                    } else {
                        None
                    },
                    conversation.is_group_segment(message.id, active_group)
                        && active_answer.is_some()
                        && running,
                    &state.locale,
                ),
                None => message_lines_localized(message, content_width, &state.locale),
            });
            // Logical entries can render no rows (for example a completed empty
            // activity). Only separate visible blocks, retaining the preceding
            // visible block's anchor and never appending a trailing separator.
            if !lines.is_empty() {
                if let Some(previous) = separator.take() {
                    cache.lines.push(previous);
                }
                cache.lines.extend(lines.iter().cloned());
                let last = lines.last().expect("visible block has a row").position;
                let position = ConversationPosition {
                    // Follow every field of the visible block, including elapsed
                    // metadata. Separators are not clickable node summaries.
                    field: u8::MAX,
                    byte: last.byte.saturating_add(1),
                    ..last
                };
                separator = Some(ConversationLine {
                    copy: super::copy_text::CopyRow::default(),
                    decoration: MessageDecoration::default(),
                    is_header: false,
                    text: String::new(),
                    spans: Vec::new(),
                    position,
                    presentation: MessagePresentation::Plain,
                });
            }
            cache.messages.push(CachedMessageLayout {
                id: message.id,
                revision: message.revision,
                lines,
            });
        }
        cache.animation_rows = super::text_animation::rows(&cache.lines);
        cache.copy_document = super::selection::CopyDocument::new(&cache.lines);
        cache.width = content_width;
    }
    viewport.set_dimensions(cache.lines.len(), usize::from(content.height));
    if !viewport.follow_tail
        && let Some(anchor) = cache.anchor
    {
        // Keep the original source position across repeated reflows. Replacing
        // it with each newly rounded line start would gradually drift backwards.
        let resolved = if anchor.part > 0
            && !cache
                .lines
                .iter()
                .any(|l| l.position.entry == anchor.entry && l.position.part == anchor.part)
        {
            ConversationPosition {
                entry: anchor.entry,
                part: 0,
                field: 0,
                byte: 0,
            }
        } else if anchor.field > 0
            && !cache.lines.iter().any(|l| {
                l.position.entry == anchor.entry
                    && l.position.part == anchor.part
                    && l.position.field == anchor.field
            })
        {
            ConversationPosition {
                field: 0,
                byte: 0,
                ..anchor
            }
        } else {
            anchor
        };
        cache.anchor = Some(resolved);
        let row = cache
            .lines
            .partition_point(|line| line.position <= resolved)
            .saturating_sub(1);
        viewport.offset = row.min(viewport.max_offset);
    }
    cache.projected_offset = viewport.offset;
}

pub(super) fn draw_body(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    state.latest_region = Rect::default();
    state.navigation.timeline_latest_region = Rect::default();
    state.body_area = area;
    state.update_regions();
    draw_observation_header(frame, state);
    let conversation = state.regions.conversation;
    let content = state.regions.conversation_content();
    let animation_elapsed = state.activity_clock.elapsed();
    if conversation.width > 0 && conversation.height > 0 {
        update_conversation_viewport(state);
        for (row, line) in state
            .conversation_layout
            .lines
            .iter()
            .skip(state.conversation_scroll.offset)
            .take(usize::from(content.height))
            .enumerate()
        {
            if line.decoration.background {
                frame.buffer_mut().set_style(
                    Rect::new(content.x, content.y + row as u16, content.width, 1),
                    Style::default().bg(theme::USER_MESSAGE),
                );
            }
        }
        frame.render_widget(
            Paragraph::new(
                state
                    .conversation_layout
                    .lines
                    .iter()
                    .skip(state.conversation_scroll.offset)
                    .take(state.conversation_scroll.viewport_lines)
                    .enumerate()
                    .map(|(row, line)| {
                        // Decorators remain static: only source text receives animation.
                        let mut rendered = conversation_content_line(line);
                        let animated = (line.position.field == 0
                            && !line.is_header
                            && !line.text.is_empty()
                            && state.local_operations.animated(line.position.entry))
                            || (state.running
                                && state
                                    .conversation
                                    .is_group_segment(line.position.entry, state.active_group)
                                && state.conversation.group(line.position.entry).is_some_and(
                                    |group| {
                                        group.has_animated_line(
                                            line.position,
                                            &state.activity,
                                            state.active_answer.is_some(),
                                        )
                                    },
                                ));
                        if state.selection_snapshot.is_none() && animated {
                            let geometry = state.conversation_layout.animation_rows
                                [state.conversation_scroll.offset + row];
                            geometry.apply(&mut rendered.spans, animation_elapsed);
                        }
                        decorate_conversation_line(line, rendered)
                    })
                    .collect::<Vec<_>>(),
            ),
            content,
        );
        state.paint_conversation_selection(frame);
        let geometry = ScrollbarGeometry::new(conversation, state.conversation_scroll);
        if let Some(ScrollDrag::Conversation {
            geometry: captured, ..
        }) = state.scroll_drag
            && !geometry.is_some_and(|current| current.same_track(captured))
        {
            state.scroll_drag = None;
        }
        if let Some(geometry) = geometry {
            for row in 0..geometry.track.height {
                let symbol = if row >= geometry.thumb_start
                    && row < geometry.thumb_start + geometry.thumb_len
                {
                    "█"
                } else {
                    "│"
                };
                frame.buffer_mut()[(geometry.track.x, geometry.track.y + row)]
                    .set_symbol(symbol)
                    .set_fg(if symbol == "█" {
                        theme::MUTED
                    } else {
                        theme::LINE
                    });
            }
        }
        if !state.conversation_scroll.follow_tail
            && conversation.width >= 10
            && conversation.height > 2
        {
            let label = if state.conversation_unread > 0 {
                state.locale.format(&messages::render_conversation_unread(
                    state.conversation_unread as u64,
                ))
            } else {
                state
                    .locale
                    .format(&messages::render_conversation_latest_key())
                    .to_owned()
            };
            let available = conversation.width - 2;
            let label = if label.width() <= usize::from(available) {
                label
            } else {
                state.locale.format(&messages::render_latest()).to_owned()
            };
            let width = label.width() as u16;
            state.latest_region = Rect::new(
                conversation.right() - 1 - width,
                conversation.bottom() - 1,
                width,
                1,
            );
            frame.render_widget(
                Paragraph::new(label).style(Style::default().fg(theme::ACCENT).bg(theme::SELECTED)),
                state.latest_region,
            );
        }
    }
    let right = [state.regions.timeline, state.regions.detail];
    if right[0].width > 0 && right[0].height > 0 {
        let footer = if state.detail_expanded {
            state.locale.format(&messages::render_timeline_collapse())
        } else {
            state.locale.format(&messages::render_timeline_expand())
        };
        let inset_footer = right[0].height >= 6;
        let block = Block::default()
            .borders(if inset_footer {
                Borders::TOP | Borders::LEFT
            } else {
                Borders::TOP | Borders::BOTTOM | Borders::LEFT
            })
            .padding(Padding::new(0, 1, 0, if inset_footer { 3 } else { 0 }))
            .border_style(focused_border(state.focus == Focus::Timeline))
            .title_style(Style::default().fg(theme::MUTED))
            .title(state.locale.format(&messages::render_observation_title()));
        let block = if inset_footer {
            block
        } else {
            block.title_bottom(format!(" {footer} "))
        };
        let items = state
            .navigation
            .timeline
            .iter()
            .map(|item| {
                ListItem::new(timeline::display_localized(
                    item,
                    &state.conversation.tools,
                    right[0].width.saturating_sub(4),
                    &state.locale,
                ))
            })
            .collect::<Vec<_>>();
        state
            .navigation
            .timeline_list
            .select(state.navigation.selected_timeline);
        frame.render_stateful_widget(
            List::new(items)
                .style(Style::default().fg(theme::MUTED).bg(theme::PANEL))
                .block(block)
                .highlight_symbol("› ")
                .highlight_style(
                    Style::default()
                        .bg(theme::SELECTED)
                        .fg(theme::TEXT)
                        .add_modifier(Modifier::BOLD),
                ),
            right[0],
            &mut state.navigation.timeline_list,
        );
        if inset_footer {
            frame.render_widget(
                Paragraph::new("─".repeat(usize::from(right[0].width.saturating_sub(4))))
                    .style(Style::default().fg(theme::LINE).bg(theme::PANEL)),
                Rect::new(
                    right[0].x + 2,
                    right[0].bottom() - 3,
                    right[0].width.saturating_sub(4),
                    1,
                ),
            );
            frame.render_widget(
                Paragraph::new(footer).style(Style::default().fg(theme::MUTED).bg(theme::PANEL)),
                Rect::new(
                    right[0].x + 2,
                    right[0].bottom() - 2,
                    right[0].width.saturating_sub(4),
                    1,
                ),
            );
        }
        if state.navigation.timeline.is_empty() && timeline_content_height(right[0]) >= 2 {
            frame.render_widget(
                Paragraph::new(state.locale.format(&messages::render_timeline_empty()))
                    .style(Style::default().fg(theme::MUTED)),
                Rect::new(
                    right[0].x + 2,
                    right[0].y + 2,
                    right[0].width.saturating_sub(4),
                    1,
                ),
            );
        }
    }
    if right[1].width == 0 || right[1].height == 0 {
        draw_timeline_latest(frame, state);
        return;
    }
    let details = if !state.detail_expanded {
        state
            .locale
            .format(&messages::render_details_prompt())
            .to_owned()
    } else if let Some(detail) = state.selected_detail() {
        let (session, call) = state.navigation.timeline
            [state.navigation.selected_timeline.unwrap()]
        .call_id
        .as_ref()
        .unwrap();
        state.locale.format(&messages::render_tool_details(
            detail
                .arguments
                .clone()
                .unwrap_or_else(|| state.locale.format(&messages::render_tool_pending())),
            call.to_string(),
            if detail.is_error {
                state.locale.format(&messages::render_tool_error())
            } else {
                String::new()
            },
            detail
                .output
                .clone()
                .unwrap_or_else(|| state.locale.format(&messages::render_tool_pending())),
            session,
            &detail.tool_name,
        ))
    } else {
        state
            .navigation
            .selected_timeline
            .and_then(|index| state.navigation.timeline.get(index))
            .map_or_else(
                || {
                    state
                        .locale
                        .format(&messages::render_record_unselected())
                        .to_owned()
                },
                |item| {
                    if item.summary.is_none() {
                        state
                            .locale
                            .format(&messages::render_record_without_body(&item.label))
                    } else {
                        state
                            .locale
                            .format(&messages::render_record_no_body())
                            .to_owned()
                    }
                },
            )
    };
    let details = if let Some(item) = state
        .navigation
        .selected_timeline
        .and_then(|index| state.navigation.timeline.get(index))
        && let Some(summary) = &item.summary
    {
        if item.call_id.is_some() {
            state.locale.format(&messages::render_details_summary(
                details,
                &item.label,
                summary,
            ))
        } else {
            state.locale.format(&messages::render_summary_details(
                details,
                &item.label,
                summary,
            ))
        }
    } else {
        details
    };
    let details = state.readonly_text("detail", &details);
    let detail_block = Block::default()
        .borders(Borders::TOP | Borders::BOTTOM | Borders::LEFT)
        .padding(Padding::new(0, 1, 0, 0))
        .border_style(focused_border(state.focus == Focus::Detail))
        .title_style(Style::default().fg(theme::MUTED))
        .title(state.locale.format(&messages::render_details_title()));
    let detail_content = detail_block.inner(right[1]);
    let wrapped_details = wrap_conversation(&details, detail_content.width);
    state
        .navigation
        .detail_scroll
        .set_dimensions(wrapped_details.len(), usize::from(detail_content.height));
    frame.render_widget(
        Paragraph::new(
            wrapped_details
                .into_iter()
                .skip(state.navigation.detail_scroll.offset)
                .take(state.navigation.detail_scroll.viewport_lines)
                .map(|text| {
                    let style = Style::default().fg(theme::TEXT);
                    Line::styled(text, style)
                })
                .collect::<Vec<_>>(),
        )
        .block(detail_block)
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL)),
        right[1],
    );
    if state.management.is_none()
        && state.models.is_none()
        && state.sessions.is_none()
        && state.app_settings.is_none()
    {
        state.register_readonly_surface(
            "detail",
            detail_content,
            &details,
            state.navigation.detail_scroll.offset,
        );
    }
    draw_timeline_latest(frame, state);
}

#[cfg(test)]
pub(super) fn conversation_display_line(line: &ConversationLine) -> Line<'_> {
    decorate_conversation_line(line, conversation_content_line(line))
}

fn decorate_conversation_line<'a>(line: &ConversationLine, mut rendered: Line<'a>) -> Line<'a> {
    if line.decoration.inset > 0 {
        rendered.spans.insert(
            0,
            Span::styled(
                line.decoration.marker.unwrap_or("  "),
                Style::default().fg(match line.presentation {
                    MessagePresentation::User | MessagePresentation::LocalNotice => theme::MUTED,
                    MessagePresentation::LocalError => theme::ERROR,
                    _ => theme::ACCENT,
                }),
            ),
        );
    }
    if line.decoration.background {
        rendered = rendered.style(Style::default().bg(theme::USER_MESSAGE));
    }
    rendered
}

fn conversation_content_line(line: &ConversationLine) -> Line<'_> {
    if !line.spans.is_empty() {
        return Line::from(line.spans.clone());
    }
    let label = line.is_header;
    let color = match line.presentation {
        MessagePresentation::Error | MessagePresentation::LocalError => theme::ERROR,
        MessagePresentation::Checkpoint
        | MessagePresentation::System
        | MessagePresentation::LocalNotice => theme::MUTED,
        MessagePresentation::User if label => theme::MUTED,
        MessagePresentation::Agent if label => theme::ACCENT,
        _ => theme::TEXT,
    };
    let text = &line.text;
    let style = Style::default().fg(color);
    let style = if label && !matches!(line.presentation, MessagePresentation::Plain) {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    };
    if matches!(line.presentation, MessagePresentation::Error) {
        Line::from(vec![
            Span::styled(
                "│ ",
                Style::default().fg(if matches!(line.presentation, MessagePresentation::Error) {
                    theme::ERROR
                } else {
                    theme::LINE
                }),
            ),
            Span::styled(text, style),
        ])
    } else {
        Line::styled(text, style)
    }
}

pub(super) fn draw_observation_header(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let area = state.observation_area;
    if area.width == 0 || area.height == 0 {
        return;
    }
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::PANEL)),
        area,
    );
    let content_bottom = state
        .regions
        .timeline
        .bottom()
        .max(state.regions.detail.bottom());
    frame.render_widget(
        Block::default()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(theme::LINE)),
        Rect::new(
            area.x,
            area.y,
            area.width,
            content_bottom.saturating_sub(area.y),
        ),
    );
    if area.height < 5 {
        return;
    }
    frame.render_widget(
        Paragraph::new(state.locale.format(&messages::render_observation_panel()))
            .style(Style::default().fg(theme::ACCENT)),
        Rect::new(area.x + 2, area.y, area.width.saturating_sub(4), 1),
    );
    let toggle = if state.metadata_expanded {
        state.locale.format(&messages::render_metadata_collapse())
    } else {
        state.locale.format(&messages::render_metadata_expand())
    };
    frame.render_widget(
        Paragraph::new(toggle).style(Style::default().fg(theme::MUTED)),
        state.metadata_toggle,
    );
    let meta = state.metadata_region;
    if meta.height > 0 {
        let text = state.readonly_text("metadata", &metadata_text(state));
        let block = Block::default().padding(Padding::horizontal(1));
        let content = block.inner(meta);
        let lines = wrap_conversation(&text, content.width);
        state
            .metadata_scroll
            .set_dimensions(lines.len(), usize::from(meta.height));
        frame.render_widget(
            Paragraph::new(
                lines
                    .into_iter()
                    .skip(state.metadata_scroll.offset)
                    .take(usize::from(meta.height))
                    .map(Line::raw)
                    .collect::<Vec<_>>(),
            )
            .block(block)
            .style(Style::default().fg(theme::MUTED).bg(theme::PANEL)),
            meta,
        );
        if state.management.is_none()
            && state.models.is_none()
            && state.sessions.is_none()
            && state.app_settings.is_none()
        {
            state.register_readonly_surface(
                "metadata",
                content,
                &text,
                state.metadata_scroll.offset,
            );
        }
    }
}

pub(super) fn timeline_content_height(area: Rect) -> u16 {
    area.height
        .saturating_sub(if area.height >= 6 { 4 } else { 2 })
}

pub(super) fn draw_timeline_latest(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    let area = if state.regions.timeline.height > 0 {
        state.regions.timeline
    } else {
        state.regions.detail
    };
    if state.navigation.timeline_follow || area.width < 10 || area.height < 3 {
        return;
    }
    let label = if state.navigation.timeline_unread > 0 {
        state.locale.format(&messages::render_timeline_unread(
            state.navigation.timeline_unread as u64,
        ))
    } else {
        state
            .locale
            .format(&messages::render_timeline_latest_key())
            .to_owned()
    };
    let label = if label.width() <= usize::from(area.width - 2) {
        label
    } else {
        state.locale.format(&messages::render_latest()).to_owned()
    };
    let width = label.width() as u16;
    let row = if state.regions.timeline.height >= 6 {
        area.bottom() - 3
    } else {
        area.bottom() - 1
    };
    state.navigation.timeline_latest_region = Rect::new(area.right() - 1 - width, row, width, 1);
    frame.render_widget(
        Paragraph::new(label).style(Style::default().fg(theme::ACCENT)),
        state.navigation.timeline_latest_region,
    );
}

pub(super) fn wrap_conversation(content: &str, width: u16) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let width = usize::from(width);
    let mut wrapped = Vec::new();
    for logical_line in content.split('\n') {
        if logical_line.is_empty() {
            wrapped.push(String::new());
            continue;
        }
        let mut line = String::new();
        let mut line_width = 0usize;
        for grapheme in logical_line.graphemes(true) {
            let character_width = grapheme.width();
            if !line.is_empty() && line_width.saturating_add(character_width) > width {
                wrapped.push(line);
                line = String::new();
                line_width = 0;
            }
            line.push_str(grapheme);
            line_width = line_width.saturating_add(character_width);
        }
        wrapped.push(line);
    }
    wrapped
}

pub(super) fn composer_feedback_text(state: &TuiState) -> Option<String> {
    state
        .input_feedback
        .as_ref()
        .map(|feedback| feedback.text_localized(&state.locale))
        .or_else(|| {
            (!state.running)
                .then(|| {
                    state
                        .submission_blocked
                        .as_ref()
                        .map(|text| state.locale.text(text))
                })
                .flatten()
        })
}

pub(super) fn composer_feedback_lines(state: &TuiState, width: u16) -> Vec<String> {
    composer_feedback_text(state)
        .map(|text| wrap_conversation(&text, width))
        .unwrap_or_default()
}

fn draw_input(
    frame: &mut ratatui::Frame<'_>,
    area: Rect,
    state: &mut TuiState,
    input: InputGeometry,
) {
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::COMPOSER)),
        input.background,
    );
    let InputGeometry {
        background: _,
        prompt,
        body,
        feedback,
        mut feedback_lines,
        rows,
        cursor,
        viewport_row,
        line_hint,
    } = input;
    if feedback_lines.len() > usize::from(feedback.height) && feedback.height > 0 {
        feedback_lines.truncate(usize::from(feedback.height));
        *feedback_lines.last_mut().unwrap() = if feedback.width >= 14 {
            state
                .locale
                .format(&messages::render_feedback_more())
                .to_owned()
        } else {
            "… F3".to_owned()
        };
    }
    frame.render_widget(
        Paragraph::new(feedback_lines.join("\n")).style(Style::default().fg(
            if composer_feedback_text(state).is_some() {
                theme::ERROR
            } else {
                theme::MUTED
            },
        )),
        feedback,
    );
    state.input_body = body;
    state.input.viewport_row = viewport_row;
    let empty = state.input.text.is_empty();
    let display = if state.running && !state.delivery.steering_enabled {
        state
            .locale
            .format(&messages::render_input_running())
            .to_owned()
    } else if empty && state.running {
        state
            .locale
            .format(&messages::render_input_steer())
            .to_owned()
    } else if empty {
        state
            .locale
            .format(&messages::render_input_empty())
            .to_owned()
    } else {
        rows.iter()
            .skip(state.input.viewport_row)
            .take(usize::from(body.height))
            .map(|row| &state.input.text[row.start..row.end])
            .collect::<Vec<_>>()
            .join("\n")
    };
    frame.render_widget(
        Paragraph::new("> ").style(Style::default().fg(if state.focus == Focus::Input {
            theme::ACCENT
        } else {
            theme::MUTED
        })),
        prompt,
    );
    let displayed_lines = if !empty && (!state.running || state.delivery.steering_enabled) {
        let mentions = state.input.mention_ranges();
        rows.iter()
            .skip(state.input.viewport_row)
            .take(usize::from(body.height))
            .map(|row| {
                let mut spans = Vec::new();
                let mut start = row.start;
                for mention in &mentions {
                    let from = mention.start.max(row.start);
                    let to = mention.end.min(row.end);
                    if from >= to {
                        continue;
                    }
                    if start < from {
                        spans.push(Span::raw(state.input.text[start..from].to_owned()));
                    }
                    spans.push(Span::styled(
                        state.input.text[from..to].to_owned(),
                        Style::default()
                            .fg(theme::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    ));
                    start = to;
                }
                if start < row.end {
                    spans.push(Span::raw(state.input.text[start..row.end].to_owned()));
                }
                Line::from(spans)
            })
            .collect::<Vec<_>>()
    } else {
        vec![Line::raw(display)]
    };
    frame.render_widget(
        Paragraph::new(displayed_lines).style(Style::default().fg(
            if empty || (state.running && !state.delivery.steering_enabled) {
                theme::MUTED
            } else {
                theme::TEXT
            },
        )),
        body,
    );
    if (!state.running || state.delivery.steering_enabled)
        && !empty
        && let Some(selected) = state.input.selection_range()
    {
        for (y, row) in rows
            .iter()
            .skip(viewport_row)
            .take(usize::from(body.height))
            .enumerate()
        {
            let span = Span::raw(&state.input.text[row.start..row.end]);
            let mut byte = row.start;
            let mut x = 0u16;
            for glyph in span.styled_graphemes(Style::default()) {
                let end = byte + glyph.symbol.len();
                let size = glyph.symbol.width() as u16;
                if byte < selected.end && end > selected.start {
                    for column in x..x.saturating_add(size).min(body.width) {
                        frame.buffer_mut()[(body.x + column, body.y + y as u16)]
                            .set_bg(theme::SELECTION);
                    }
                }
                x = x.saturating_add(size);
                byte = end;
            }
        }
    }
    if let Some((hint, hint_area)) = line_hint {
        frame.render_widget(
            Paragraph::new(hint).style(Style::default().fg(theme::MUTED).bg(theme::COMPOSER)),
            hint_area,
        );
    }
    if (!state.running || state.delivery.steering_enabled)
        && state.management.is_none()
        && state.sessions.is_none()
        && state.models.is_none()
        && state.focus == Focus::Input
        && area.width >= 7
        && area.height >= 3
    {
        frame.set_cursor_position(cursor);
    }
}

pub(super) fn draw_help(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let mode = if !state.slash_suggestions().is_empty() {
        state.locale.format(&messages::render_help_commands())
    } else {
        match state.focus {
            Focus::Input => state.locale.format(&messages::render_help_input()),
            Focus::Timeline => state.locale.format(&messages::render_help_timeline()),
            Focus::Detail => state.locale.format(&messages::render_help_detail()),
            Focus::Metadata => state.locale.format(&messages::render_help_metadata()),
        }
    };
    let candidates = if state.running && state.delivery.steering_enabled {
        vec![
            state
                .locale
                .format(&messages::render_help_steer_full())
                .to_owned(),
            state
                .locale
                .format(&messages::render_help_steer_queue())
                .to_owned(),
            state
                .locale
                .format(&messages::render_help_steer())
                .to_owned(),
            state
                .locale
                .format(&messages::render_help_cancel())
                .to_owned(),
        ]
    } else if state.running {
        vec![
            state
                .locale
                .format(&messages::render_help_running_full())
                .to_owned(),
            state
                .locale
                .format(&messages::render_help_running_short())
                .to_owned(),
            state
                .locale
                .format(&messages::render_help_cancel())
                .to_owned(),
            "Esc".to_owned(),
        ]
    } else if !state.slash_suggestions().is_empty() {
        vec![
            mode.to_owned(),
            state
                .locale
                .format(&messages::render_help_commands_short())
                .to_owned(),
            state
                .locale
                .format(&messages::render_help_insert())
                .to_owned(),
            "Enter".to_owned(),
        ]
    } else {
        let short = match state.focus {
            Focus::Input => state.locale.format(&messages::render_help_input_short()),
            Focus::Timeline => state.locale.format(&messages::render_help_timeline_short()),
            Focus::Detail => state.locale.format(&messages::render_help_detail_short()),
            Focus::Metadata => state.locale.format(&messages::render_help_metadata_short()),
        };
        let minimal = match state.focus {
            Focus::Input => state.locale.format(&messages::render_help_send()),
            Focus::Timeline => state.locale.format(&messages::render_help_details()),
            Focus::Detail => state.locale.format(&messages::render_help_back()),
            Focus::Metadata => state.locale.format(&messages::render_help_collapse()),
        };
        let key = if state.focus == Focus::Metadata {
            "F3"
        } else {
            "Enter"
        };
        let mut candidates = vec![state.locale.format(&messages::render_help_full(mode))];
        if state.focus == Focus::Input {
            candidates.push(
                state
                    .locale
                    .format(&messages::render_help_input_models())
                    .to_owned(),
            );
        }
        candidates.extend([short.to_owned(), minimal.to_owned(), key.to_owned()]);
        candidates
    };
    let text = candidates
        .into_iter()
        .find(|text| text.width() <= usize::from(area.width.saturating_sub(4)))
        .unwrap_or_default();
    let top = u16::from(area.height >= 3);
    let bottom = u16::from(area.height >= 2);
    frame.render_widget(
        Paragraph::new(text)
            .block(Block::default().padding(Padding::new(2, 2, top, bottom)))
            .style(Style::default().fg(theme::MUTED).bg(theme::BACKGROUND)),
        area,
    );
}

pub(super) fn focused_border(focused: bool) -> Style {
    Style::default().fg(if focused { theme::ACCENT } else { theme::LINE })
}

#[cfg(test)]
mod localization_tests {
    use super::*;

    #[test]
    fn main_view_draws_in_three_languages_at_narrow_and_wide_sizes() {
        use ratatui::{Terminal, backend::TestBackend};
        for language in ["en", "zh-Hans", "zh-Hant"] {
            for (width, height) in [(40, 20), (80, 28), (120, 40)] {
                let mut state = TuiState::new(super::super::tests::metadata());
                state.locale = LocaleSnapshot::new(language).unwrap();
                state.input = "draft stays 原文".to_owned().into();
                state.conversation.push_message(
                    MessagePresentation::Agent,
                    "Agent",
                    "answer stays 原文",
                    DeliveryState::Delivered,
                );
                let source = state.conversation.messages[0].source.clone();
                let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
                terminal.draw(|frame| draw(frame, &mut state)).unwrap();
                let screen = terminal
                    .backend()
                    .buffer()
                    .content
                    .iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>();
                let compact = screen.split_whitespace().collect::<String>();
                assert!(
                    compact.contains("draftstays原文"),
                    "{language} {width}: {screen}"
                );
                assert!(
                    compact.contains("answerstays原文"),
                    "{language} {width}: {screen}"
                );
                assert_eq!(state.conversation.messages[0].source, source);
                assert_eq!(state.input.text, "draft stays 原文");
                assert!(
                    compact_model_label_localized(
                        state.model_presentation.as_ref(),
                        20,
                        &state.locale
                    )
                    .width()
                        <= 20
                );
            }
        }
    }

    #[test]
    fn switching_language_preserves_model_text_and_body_anchors() {
        let mut conversation = Conversation::default();
        conversation.push_message(
            MessagePresentation::Agent,
            "Agent",
            "**原文**\n\nsource = \"中文\"",
            DeliveryState::Preview,
        );
        let message = &conversation.messages[0];
        let original = message.source.clone();
        let en = message_lines_localized(message, 80, &LocaleSnapshot::new("en").unwrap());
        let zh = message_lines_localized(message, 80, &LocaleSnapshot::new("zh-Hant").unwrap());
        assert!(en[0].text.contains("generating"));
        assert!(zh[0].text.contains("產生中"));
        let body = |lines: Vec<ConversationLine>| {
            lines
                .into_iter()
                .filter(|line| line.position.byte >= message.body_start)
                .map(|line| (line.text, line.position.byte))
                .collect::<Vec<_>>()
        };
        assert_eq!(body(en), body(zh));
        assert_eq!(message.source, original);
    }

    #[test]
    fn message_decoration_wraps_before_painting_and_retains_delivery_states() {
        for language in ["en", "zh-Hans", "zh-Hant"] {
            for role in [MessagePresentation::User, MessagePresentation::Agent] {
                for delivery in [
                    DeliveryState::Delivered,
                    DeliveryState::Submitting,
                    DeliveryState::SubmissionFailed,
                    DeliveryState::Preview,
                    DeliveryState::Audit,
                ] {
                    let mut conversation = Conversation::default();
                    let id = conversation.push_message(
                        role,
                        "Role",
                        "中文 e\u{301} 🚀 long line\n\nnext",
                        delivery,
                    );
                    conversation.set_elapsed(id, 9_000);
                    let message = &conversation.messages[0];
                    let original = message.source.clone();
                    for width in [1, 2, 3, 4, 12, 40] {
                        let lines = message_lines_localized(
                            message,
                            width,
                            &LocaleSnapshot::new(language).unwrap(),
                        );
                        let first_content = usize::from(matches!(role, MessagePresentation::User));
                        assert_eq!(
                            lines[first_content].is_header,
                            delivery != DeliveryState::Delivered
                        );
                        assert!(
                            lines
                                .windows(2)
                                .all(|pair| pair[0].position <= pair[1].position)
                        );
                        assert_eq!(
                            lines
                                .iter()
                                .filter(|line| line.decoration.marker.is_some())
                                .count(),
                            usize::from(width >= 4)
                        );
                        for line in &lines {
                            let rendered = conversation_display_line(line);
                            // A wide grapheme cannot fit a one-column terminal; retain its source.
                            assert!(rendered.width() <= usize::from(width.max(2)));
                            if line.position.field == 0 {
                                assert!(message.source.is_char_boundary(line.position.byte));
                            }
                        }
                        assert_eq!(
                            lines.last().unwrap().position.field,
                            u8::from(message.elapsed_ms.is_some())
                        );
                        assert_eq!(message.source, original);
                    }
                }
            }
        }
    }

    #[test]
    fn user_background_covers_only_message_rows_and_elapsed_touches_answer() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.conversation.push_message(
            MessagePresentation::User,
            "You",
            "hello",
            DeliveryState::Delivered,
        );
        let id = state.conversation.push_message(
            MessagePresentation::Agent,
            "Agent",
            "answer",
            DeliveryState::Delivered,
        );
        state.conversation.set_elapsed(id, 9_000);
        state.observation_mode = ObservationMode::Hidden;
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(60, 24)).unwrap();
        terminal.draw(|frame| draw(frame, &mut state)).unwrap();
        let content = state.regions.conversation_content();
        let buffer = terminal.backend().buffer();
        for x in content.x..content.right() {
            for row in 0..3 {
                assert_eq!(buffer[(x, content.y + row)].bg, theme::USER_MESSAGE);
            }
            assert_eq!(buffer[(x, content.y)].symbol(), " ");
            assert_eq!(buffer[(x, content.y + 2)].symbol(), " ");
            assert_ne!(buffer[(x, content.y + 3)].bg, theme::USER_MESSAGE);
        }
        assert_eq!(buffer[(content.x, content.y + 1)].symbol(), "›");
        assert_eq!(buffer[(content.x, content.y + 4)].symbol(), "◇");
        let lines = &state.conversation_layout.lines;
        let footer = lines
            .iter()
            .position(|line| line.position.field == 1)
            .unwrap();
        assert_eq!(lines[footer - 1].text, "answer");
        assert_eq!(lines[footer].decoration.inset, 2);
    }

    #[test]
    fn user_padding_keeps_source_anchor_across_reflow_and_delivery_changes() {
        let mut state = TuiState::new(super::super::tests::metadata());
        let body = "中文🙂 e\u{301} alpha\n\nnext paragraph\n".repeat(30);
        let id = state.conversation.push_message(
            MessagePresentation::User,
            "You",
            &body,
            DeliveryState::Submitting,
        );
        let source = state.conversation.messages[0].source.clone();
        let render = |state: &mut TuiState, width, height| {
            let mut terminal =
                Terminal::new(ratatui::backend::TestBackend::new(width, height)).unwrap();
            terminal.draw(|frame| draw(frame, state)).unwrap();
        };
        render(&mut state, 80, 24);
        state.conversation_scroll.jump_to_start();
        state.conversation_scroll.scroll_down(15);
        render(&mut state, 80, 24);
        let anchor = state.conversation_layout.anchor.unwrap();
        assert!(anchor.byte >= state.conversation.messages[0].body_start);
        for delivery in [DeliveryState::SubmissionFailed, DeliveryState::Delivered] {
            state.conversation.set_submission_delivery(id, delivery);
            for (width, height) in [(31, 15), (100, 30), (80, 24)] {
                render(&mut state, width, height);
                assert_eq!(state.conversation_layout.anchor, Some(anchor));
                let line = &state.conversation_layout.lines[state.conversation_scroll.offset];
                assert!(line.position <= anchor);
                assert_eq!(state.conversation.messages[0].source, source);
                assert_eq!(&source[state.conversation.messages[0].body_start..], body);
            }
        }
    }

    #[test]
    fn delivery_headers_are_plain_metadata_with_only_undelivered_highlighted() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for role in [MessagePresentation::User, MessagePresentation::Agent] {
                for delivery in [
                    DeliveryState::Submitting,
                    DeliveryState::SubmissionFailed,
                    DeliveryState::Preview,
                    DeliveryState::Audit,
                ] {
                    let mut conversation = Conversation::default();
                    conversation.push_message(role, "Role", "body 原文", delivery);
                    let message = &conversation.messages[0];
                    for width in [4, 8, 80] {
                        let lines = message_lines_localized(message, width, &locale);
                        let headers = lines
                            .iter()
                            .filter(|line| line.is_header)
                            .collect::<Vec<_>>();
                        let text = headers
                            .iter()
                            .map(|line| line.text.as_str())
                            .collect::<String>();
                        assert!(!text.contains('（') && !text.contains('('));
                        if delivery == DeliveryState::SubmissionFailed {
                            assert!(text.contains("Ctrl+U"));
                        }
                        let mut highlighted = String::new();
                        for line in headers {
                            assert_eq!(line.position.byte, 0);
                            for span in conversation_display_line(line).spans {
                                assert!(!span.style.add_modifier.contains(Modifier::BOLD));
                                if span.style.fg == Some(theme::WARNING) {
                                    highlighted.push_str(&span.content);
                                }
                            }
                        }
                        assert_eq!(
                            highlighted,
                            if delivery == DeliveryState::Submitting {
                                String::new()
                            } else {
                                locale.format(&messages::render_delivery_audit())
                            }
                        );
                        assert!(lines.iter().any(
                            |line| !line.is_header && line.position.byte == message.body_start
                        ));
                    }
                }
                conversation_delivery_disappears(role, &locale);
            }
        }
    }

    fn conversation_delivery_disappears(role: MessagePresentation, locale: &LocaleSnapshot) {
        let mut conversation = Conversation::default();
        conversation.push_message(role, "Role", "body", DeliveryState::Delivered);
        assert!(
            message_lines_localized(&conversation.messages[0], 80, locale)
                .iter()
                .all(|line| !line.is_header)
        );
    }

    #[test]
    fn normal_messages_preserve_source_blank_lines_inside_user_padding() {
        for language in ["en", "zh-Hans", "zh-Hant"] {
            for role in [MessagePresentation::User, MessagePresentation::Agent] {
                let mut conversation = Conversation::default();
                conversation.push_message(role, "Role", "first\n\nlast", DeliveryState::Delivered);
                let message = &conversation.messages[0];
                let lines =
                    message_lines_localized(message, 80, &LocaleSnapshot::new(language).unwrap());
                let lines = if matches!(role, MessagePresentation::User) {
                    for padding in [lines.first().unwrap(), lines.last().unwrap()] {
                        assert!(padding.text.is_empty());
                        assert!(padding.decoration.background);
                        assert!(padding.decoration.marker.is_none());
                        assert!(!padding.is_header);
                    }
                    &lines[1..lines.len() - 1]
                } else {
                    &lines[..]
                };
                assert!(!lines[0].is_header);
                assert_eq!(lines[0].text, "first");
                assert_eq!(lines[0].position.byte, message.body_start);
                assert!(lines[1].text.is_empty());
                assert_eq!(lines[2].text, "last");
                assert_eq!(&message.source[lines[2].position.byte..], "last");
            }
        }
    }

    #[test]
    fn submission_state_changes_only_metadata_and_late_renders_in_each_locale() {
        let mut conversation = Conversation::default();
        let id = conversation.push_message(
            MessagePresentation::User,
            "You",
            "draft 原文",
            DeliveryState::Submitting,
        );
        let original = conversation.messages[0].source.clone();
        let body_start = conversation.messages[0].body_start;
        conversation.set_submission_delivery(id, DeliveryState::SubmissionFailed);
        let message = &conversation.messages[0];
        assert_eq!(message.source, original);
        assert_eq!(message.body_start, body_start);
        for (locale, expected) in [
            ("en", "not delivered"),
            ("zh-Hans", "未交付"),
            ("zh-Hant", "未送出"),
        ] {
            let lines =
                message_lines_localized(message, 100, &LocaleSnapshot::new(locale).unwrap());
            assert!(
                lines
                    .iter()
                    .any(|line| line.is_header && line.text.contains(expected))
            );
            assert!(
                lines
                    .iter()
                    .any(|line| line.text == "draft 原文" && line.position.byte == body_start)
            );
        }
    }

    #[test]
    fn product_messages_resolve_at_render_and_plain_source_stays_complete() {
        let mut conversation = Conversation::default();
        conversation.push_product(MessagePresentation::System, messages::settings_title());
        conversation.push("raw content without role\nnext line".to_owned());
        let product = &conversation.messages[0];
        for (locale, expected) in [("en", "Settings"), ("zh-Hans", "设置"), ("zh-Hant", "設定")]
        {
            let lines = message_lines_localized(product, 40, &LocaleSnapshot::new(locale).unwrap());
            assert!(lines[0].is_header);
            let body = lines.iter().find(|line| line.text == expected).unwrap();
            assert!(!body.is_header);
            assert_eq!(body.position.byte, 0);
            assert!(product.source.is_empty());
        }
        let lines = message_lines_localized(
            &conversation.messages[1],
            80,
            &LocaleSnapshot::new("en").unwrap(),
        );
        assert_eq!(
            lines
                .iter()
                .map(|line| line.text.as_str())
                .collect::<Vec<_>>(),
            ["raw content without role", "next line"]
        );
    }
}

#[cfg(test)]
mod copy_surface_tests {
    use super::*;
    use ratatui::backend::TestBackend;

    fn render(state: &mut TuiState, width: u16, height: u16) {
        let mut terminal = ratatui::Terminal::new(TestBackend::new(width, height)).unwrap();
        terminal.draw(|frame| draw(frame, state)).unwrap();
    }

    #[test]
    fn readonly_surfaces_follow_topmost_popup_and_clear_on_tiny_terminal() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.observation_mode = super::super::ObservationMode::Open;
        state.metadata_expanded = true;
        render(&mut state, 140, 48);
        assert!(!state.readonly_surfaces.is_empty());
        state.open_model_popup(None);
        render(&mut state, 140, 48);
        assert_eq!(state.readonly_surfaces.len(), 1);
        state.app_settings = Some(settings_panel::SettingsPanel::new(
            false,
            &state.language_preference,
        ));
        render(&mut state, 140, 48);
        assert!(state.readonly_surfaces.is_empty());
        assert_ne!(state.input_body, Rect::default());
        render(&mut state, 11, 8);
        assert!(state.readonly_surfaces.is_empty());
        assert_eq!(state.input_body, Rect::default());
    }
}
