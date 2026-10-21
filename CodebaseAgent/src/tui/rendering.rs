//! Terminal layout and display projections. No delivery or lifecycle decisions.
use super::*;

pub(super) fn help_height(terminal_height: u16) -> u16 {
    if terminal_height >= 16 {
        3
    } else if terminal_height >= 12 {
        2
    } else {
        1
    }
}

pub(super) fn draw(frame: &mut ratatui::Frame<'_>, state: &mut TuiState) {
    if let Some(popup) = &mut state.sessions {
        popup.area = Rect::default();
    }
    state.input_region = Rect::default();
    state.observation_toggle = Rect::default();
    state.observation_auto = Rect::default();
    if frame.area().width < 12 || frame.area().height < 9 {
        state.body_area = Rect::default();
        state.update_regions();
        state.scroll_drag = None;
        frame.render_widget(Paragraph::new("Resize terminal (min 12 x 9)"), frame.area());
        if let Some(management) = state.management.as_mut() {
            modal::dim(frame);
            management.draw(frame);
        }
        return;
    }
    frame.render_widget(
        Block::default().style(Style::default().fg(theme::TEXT).bg(theme::BACKGROUND)),
        frame.area(),
    );
    let help_lines = help_height(frame.area().height);
    let input_lines = if state.running && !state.delivery.steering_enabled {
        1
    } else {
        state
            .input
            .rows(frame.area().width.saturating_sub(6) as usize)
            .len()
            .min(5)
    }
    .min(usize::from(
        frame.area().height.saturating_sub(6 + help_lines).max(1),
    )) as u16;
    let feedback_height = composer_feedback_lines(state, frame.area().width.saturating_sub(6))
        .len()
        .min(4)
        .min(frame.area().height.saturating_sub(8) as usize) as u16;
    let dock_width = frame.area().width;
    let model_width = compact_model_label(
        state.model_presentation.as_ref(),
        dock_width.saturating_sub(4),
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
    let sections = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(0),
        Constraint::Length(dock_height),
        Constraint::Length(input_lines + 2 + feedback_height),
        Constraint::Length(help_lines),
    ])
    .split(frame.area());
    draw_header(frame, sections[0], state);
    draw_body(frame, sections[1], state);
    let dock = sections[2];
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
    state.input_region = sections[3];
    draw_input(frame, sections[3], state);
    draw_help(frame, sections[4], state);
    if let Some(management) = state.management.as_mut() {
        modal::dim(frame);
        management.draw(frame);
    } else if state.models.is_some() {
        draw_models(frame, state);
    } else if state.sessions.is_some() {
        session_picker::draw(
            frame,
            state.sessions.as_mut().expect("session popup is open"),
        );
    } else {
        draw_slash_suggestions(frame, sections[3], state);
    }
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
        .title("模型配置 · ↑↓选择 Enter确认 Esc返回")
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
                    " · 不可用"
                } else {
                    ""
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
                    .as_deref()
                    .unwrap_or(if item.current {
                        "当前模型；确认不会创建新会话"
                    } else {
                        "切换后保留历史与草稿"
                    })
            )
        })
        .unwrap_or_else(|| "未配置模型".to_owned());
    let detail = popup
        .error
        .as_ref()
        .map_or(detail.clone(), |error| format!("{error}\n\n{detail}"));
    let detail_lines = wrap_conversation(&detail, rows[1].width);
    popup.detail_max_scroll = detail_lines
        .len()
        .saturating_sub(usize::from(rows[1].height))
        .min(usize::from(u16::MAX)) as u16;
    popup.detail_scroll = popup.detail_scroll.min(popup.detail_max_scroll);
    frame.render_widget(
        Paragraph::new(detail_lines.join("\n"))
            .wrap(ratatui::widgets::Wrap { trim: false })
            .scroll((popup.detail_scroll, 0)),
        rows[1],
    );
    frame.render_widget(
        Paragraph::new(if rows[2].width < 30 {
            "↑↓ Enter Esc · PgDn"
        } else {
            "↑↓ 选择 · Enter 确认 · Esc 返回 · PgUp/PgDn 阅读详情"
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
                            &command.description_for(&state.input.text),
                            available.saturating_sub(12),
                        ),
                        description_style,
                    ),
                ])]
            } else {
                vec![
                    Line::styled(truncate_columns(command.name, available), name_style),
                    Line::styled(
                        truncate_columns(&command.description_for(&state.input.text), available),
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
                    .title(" 命令 "),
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
        ObservationMode::Auto => "自动",
        ObservationMode::Hidden => "隐藏",
        ObservationMode::Open => "打开",
    };
    let controls = format!("[观察:{mode} F2]");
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
            Paragraph::new("[自动]").style(Style::default().fg(theme::MUTED)),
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
        "New conversation (not created yet)".to_owned()
    } else {
        format!("Thread: {}\nSession: {}", state.thread_id, state.session_id)
    };
    let context = state
        .context_gauge
        .map_or_else(|| "Context: not measured".to_owned(), format_context_gauge);
    let guidance = context_guidance(state.context_gauge).unwrap_or("");
    format!(
        "运行状态: {}\n输入反馈: {}\nRepository: {}\nModel: {}\n配置状态: {}\n{identity}\n{context}\n{guidance}\n执行中：已开始且尚未结束的工具调用。",
        state.activity.label(),
        composer_feedback_text(state).unwrap_or_else(|| "无".to_owned()),
        state.repository_root,
        state.model_identity,
        state
            .configuration_details
            .as_deref()
            .unwrap_or("当前快照有效")
    )
}

pub(super) fn context_summary(state: &TuiState, width: u16) -> String {
    state
        .context_gauge
        .map(|gauge| {
            let percentage =
                100.0 * gauge.tokens as f64 / gauge.input_capacity_tokens.max(1) as f64;
            let values = format!(
                "Context {} / {} | {percentage:.1}%",
                format_tokens(gauge.tokens),
                format_tokens(gauge.input_capacity_tokens)
            );
            let phase = match gauge.phase {
                ContextGaugePhase::Normal => {
                    return [
                        values,
                        format!("Context {percentage:.1}%"),
                        format!("{percentage:.1}%"),
                    ]
                    .into_iter()
                    .find(|text| text.width() <= usize::from(width))
                    .unwrap_or_else(|| format!("{percentage:.0}%"));
                }
                ContextGaugePhase::Approaching => "接近阈值",
                ContextGaugePhase::AtThreshold => "达到阈值",
                ContextGaugePhase::Compacting => "压缩中",
                ContextGaugePhase::CompactionFailed => "压缩失败",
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
        .unwrap_or_else(|| "Context: 未测量".to_owned())
}

pub(super) fn compact_model_label(
    presentation: Option<&crate::app_config::ModelPresentation>,
    width: u16,
) -> String {
    if width == 0 {
        return String::new();
    }
    let Some(model) = presentation else {
        return truncate_columns("未选模型", width);
    };
    let policy = match &model.reasoning {
        codebase_agent::ReasoningPolicy::Off => "思考关".to_owned(),
        codebase_agent::ReasoningPolicy::ServiceDefault => "思考默认".to_owned(),
        codebase_agent::ReasoningPolicy::Enabled { effort: None } => "思考开".to_owned(),
        codebase_agent::ReasoningPolicy::Enabled {
            effort: Some(effort),
        } => format!("思考{effort}"),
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
        let text = notice.label(available);
        frame.render_widget(
            Paragraph::new(text)
                .alignment(Alignment::Right)
                .style(Style::default().fg(theme::WARNING)),
            Rect::new(area.x + 2, area.y, available, 1),
        );
    }
    let model = compact_model_label(state.model_presentation.as_ref(), available);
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

pub(super) fn context_guidance(gauge: Option<ContextGauge>) -> Option<&'static str> {
    matches!(
        gauge.map(|value| value.phase),
        Some(ContextGaugePhase::Approaching | ContextGaugePhase::AtThreshold)
    )
    .then_some("auto-compaction will run at threshold; /new starts empty")
}

pub(super) fn format_context_gauge(gauge: ContextGauge) -> String {
    let percentage = if gauge.input_capacity_tokens == 0 {
        0.0
    } else {
        gauge.tokens as f64 * 100.0 / gauge.input_capacity_tokens as f64
    };
    format!(
        "Context {} / {} input · {percentage:.1}% · compact at {} · {:?} · {:?}",
        format_tokens(gauge.tokens),
        format_tokens(gauge.input_capacity_tokens),
        format_tokens(gauge.threshold_tokens),
        gauge.source,
        gauge.phase,
    )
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

pub(super) fn message_lines(message: &DisplayMessage, width: u16) -> Vec<ConversationLine> {
    let mut lines = Vec::new();
    let entry = message.id;
    let text = &message.source;
    let presentation = message.presentation;
    if matches!(message.format, ContentFormat::Markdown)
        && text[..message.body_start].ends_with('\n')
    {
        let label = text[..message.body_start].trim_end_matches('\n');
        let displayed_label = match message.delivery {
            DeliveryState::Preview => format!("{label} (生成中 · 未交付)"),
            DeliveryState::Audit if !label.contains("not delivered") => format!("{label} (未交付)"),
            _ => label.to_owned(),
        };
        let mut label_message = DisplayMessage {
            elapsed_ms: None,
            activity: None,
            id: entry,
            revision: message.revision,
            source: displayed_label,
            presentation,
            body_start: label.len(),
            delivery: message.delivery,
            format: ContentFormat::Plain,
        };
        label_message.presentation = MessagePresentation::Plain;
        let mut label_lines = message_lines(&label_message, width);
        for line in &mut label_lines {
            line.presentation = presentation;
            line.position.byte = line.position.byte.min(label.len());
        }
        lines.extend(label_lines);
        lines.push(ConversationLine {
            text: String::new(),
            spans: Vec::new(),
            position: ConversationPosition {
                part: 0,
                field: 0,
                entry,
                byte: label.len(),
            },
            presentation,
        });
        for line in markdown::render(&text[message.body_start..], width) {
            lines.push(ConversationLine {
                text: line
                    .spans
                    .iter()
                    .map(|span| span.content.as_ref())
                    .collect(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry,
                    byte: message.body_start + line.byte,
                },
                presentation,
                spans: line.spans,
            });
        }
        if let Some(elapsed_ms) = message.elapsed_ms {
            elapsed::append_footer(&mut lines, message, width, elapsed_ms);
        }
        return lines;
    }
    let width = if matches!(
        presentation,
        MessagePresentation::User | MessagePresentation::Error
    ) {
        width.saturating_sub(2).max(1)
    } else {
        width
    };
    let mut byte = 0;
    for logical_line in text.split('\n') {
        let mut start = 0;
        let mut columns = 0;
        for (index, character) in logical_line.char_indices() {
            let character_width = UnicodeWidthChar::width(character).unwrap_or(0);
            if index > start && columns + character_width > usize::from(width) {
                lines.push(ConversationLine {
                    spans: Vec::new(),
                    text: logical_line[start..index].to_owned(),
                    position: ConversationPosition {
                        part: 0,
                        field: 0,
                        entry,
                        byte: byte + start,
                    },
                    presentation,
                });
                start = index;
                columns = 0;
            }
            columns += character_width;
        }
        lines.push(ConversationLine {
            spans: Vec::new(),
            text: logical_line[start..].to_owned(),
            position: ConversationPosition {
                part: 0,
                field: 0,
                entry,
                byte: byte + start,
            },
            presentation,
        });
        if byte == 0
            && matches!(
                presentation,
                MessagePresentation::User
                    | MessagePresentation::Agent
                    | MessagePresentation::Error
                    | MessagePresentation::System
            )
        {
            lines.push(ConversationLine {
                spans: Vec::new(),
                text: String::new(),
                position: ConversationPosition {
                    part: 0,
                    field: 0,
                    entry,
                    byte: logical_line.len(),
                },
                presentation,
            });
        }
        byte += logical_line.len() + 1;
    }
    lines
}

pub(super) fn update_conversation_viewport(state: &mut TuiState) {
    let conversation = state.regions.conversation;
    if conversation.width <= 4 || conversation.height <= 2 {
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
            state
                .conversation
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
    let content_width = conversation.width - 4;
    let changed = cache.messages.len() != state.conversation.len()
        || cache
            .messages
            .iter()
            .zip(&state.conversation.messages)
            .any(|(cached, message)| {
                cached.id != message.id || cached.revision != message.revision
            });
    if changed || cache.width != content_width {
        let previous = std::mem::take(&mut cache.messages);
        let width_changed = cache.width != content_width;
        cache.lines.clear();
        for (index, message) in state.conversation.messages.iter().enumerate() {
            let lines = if !width_changed {
                previous
                    .get(index)
                    .filter(|cached| cached.id == message.id && cached.revision == message.revision)
                    .map(|cached| cached.lines.clone())
            } else {
                None
            }
            .unwrap_or_else(|| match state.conversation.group(message.id) {
                Some(group) => group.lines(
                    message.id,
                    content_width,
                    &state.conversation.tools,
                    if state
                        .conversation
                        .is_group_segment(message.id, state.active_group)
                    {
                        Some(&state.activity)
                    } else {
                        None
                    },
                    state
                        .conversation
                        .is_group_segment(message.id, state.active_group)
                        && state.active_answer.is_some()
                        && state.running,
                ),
                None => message_lines(message, content_width),
            });
            cache.lines.extend(lines.iter().cloned());
            cache.messages.push(CachedMessageLayout {
                id: message.id,
                revision: message.revision,
                lines,
            });
            if index + 1 < state.conversation.len() && message.activity.is_none() {
                cache.lines.push(ConversationLine {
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
        cache.width = content_width;
    }
    viewport.set_dimensions(cache.lines.len(), usize::from(conversation.height - 2));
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
    let activity_color = activity::breathing_color(state.activity_clock.elapsed());
    if conversation.width > 0 && conversation.height > 0 {
        update_conversation_viewport(state);
        frame.render_widget(
            Paragraph::new(
                state
                    .conversation_layout
                    .lines
                    .iter()
                    .skip(state.conversation_scroll.offset)
                    .take(state.conversation_scroll.viewport_lines)
                    .map(|line| {
                        let mut rendered = conversation_display_line(line);
                        if state.running
                            && state
                                .conversation
                                .is_group_segment(line.position.entry, state.active_group)
                            && let Some(group) = state.conversation.group(line.position.entry)
                        {
                            group.animate_line(
                                line.position,
                                &mut rendered.spans,
                                &state.activity,
                                state.active_answer.is_some(),
                                activity_color,
                            );
                        }
                        if state.focus == Focus::Activity
                            && state.selected_activity
                                == Some((line.position.entry, line.position.part))
                            && line.position.field == 0
                        {
                            rendered = rendered.style(Style::default().bg(theme::SELECTED));
                        }
                        rendered
                    })
                    .collect::<Vec<_>>(),
            )
            .block(Block::default().padding(Padding::new(2, 2, 1, 1))),
            conversation,
        );
        if state.conversation.is_empty() && conversation.width > 8 && conversation.height > 4 {
            frame.render_widget(
                Paragraph::new(vec![
                    Line::styled(
                        "◇ CodebaseAgent",
                        Style::default()
                            .fg(theme::ACCENT)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Line::raw(""),
                    Line::raw("从一个问题开始，理解这份代码。"),
                    Line::raw(""),
                    Line::styled(
                        "在底部输入问题；/sessions 查看历史会话。",
                        Style::default().fg(theme::MUTED),
                    ),
                ])
                .block(Block::default().padding(Padding::new(2, 2, 1, 1))),
                conversation,
            );
        }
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
                format!("[{} 条新消息 · Ctrl+End 最新]", state.conversation_unread)
            } else {
                "[Ctrl+End 最新]".to_owned()
            };
            let available = conversation.width - 2;
            let label = if label.width() <= usize::from(available) {
                label
            } else {
                "[最新]".to_owned()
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
            "时间线 Enter · 收起详情"
        } else {
            "时间线 Enter · 展开详情"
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
            .title(" 观察记录 ");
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
                ListItem::new(timeline::display(
                    item,
                    &state.conversation.tools,
                    right[0].width.saturating_sub(4),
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
                Paragraph::new("当前会话暂无执行事件。").style(Style::default().fg(theme::MUTED)),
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
        "Select a tool event and press Enter to expand its local details.".to_owned()
    } else if let Some(detail) = state.selected_detail() {
        let (session, call) = state.navigation.timeline
            [state.navigation.selected_timeline.unwrap()]
        .call_id
        .as_ref()
        .unwrap();
        format!(
            "Session: {session}\nCall: {call}\ntool: {}\narguments:\n{}\n\noutput{}:\n{}",
            detail.tool_name,
            detail.arguments.as_deref().unwrap_or("<pending>"),
            if detail.is_error { " (error)" } else { "" },
            detail.output.as_deref().unwrap_or("<pending>")
        )
    } else {
        state
            .navigation
            .selected_timeline
            .and_then(|index| state.navigation.timeline.get(index))
            .map_or_else(
                || "尚未选择记录。".to_owned(),
                |item| {
                    if item.summary.is_none() {
                        format!("记录: {}\n\n此记录没有工具正文。", item.label)
                    } else {
                        "此记录没有工具正文。".to_owned()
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
            format!("{details}\n\n摘要: {summary}\n完整记录: {}", item.label)
        } else {
            format!("{summary}\n完整记录: {}\n\n{details}", item.label)
        }
    } else {
        details
    };
    let wrapped_details = wrap_conversation(&details, right[1].width.saturating_sub(2));
    state.navigation.detail_scroll.set_dimensions(
        wrapped_details.len(),
        usize::from(right[1].height.saturating_sub(2)),
    );
    frame.render_widget(
        Paragraph::new(
            wrapped_details
                .into_iter()
                .skip(state.navigation.detail_scroll.offset)
                .take(state.navigation.detail_scroll.viewport_lines)
                .map(|text| {
                    let style = if text.starts_with("tool:")
                        || text == "arguments:"
                        || text.starts_with("output") && text.ends_with(':')
                    {
                        Style::default()
                            .fg(if text == "output (error):" {
                                theme::ERROR
                            } else {
                                theme::ACCENT
                            })
                            .add_modifier(Modifier::BOLD)
                    } else if text.starts_with("Session:") || text.starts_with("Call:") {
                        Style::default().fg(theme::MUTED)
                    } else {
                        Style::default().fg(theme::TEXT)
                    };
                    Line::styled(text, style)
                })
                .collect::<Vec<_>>(),
        )
        .block(
            Block::default()
                .borders(Borders::TOP | Borders::BOTTOM | Borders::LEFT)
                .padding(Padding::new(0, 1, 0, 0))
                .border_style(focused_border(state.focus == Focus::Detail))
                .title_style(Style::default().fg(theme::MUTED))
                .title(" 详情 · Enter 返回 "),
        )
        .style(Style::default().fg(theme::TEXT).bg(theme::PANEL)),
        right[1],
    );
    draw_timeline_latest(frame, state);
}

pub(super) fn conversation_display_line(line: &ConversationLine) -> Line<'_> {
    if !line.spans.is_empty() {
        return Line::from(line.spans.clone());
    }
    let label = line.position.byte == 0;
    let color = match line.presentation {
        MessagePresentation::Error => theme::ERROR,
        MessagePresentation::Checkpoint | MessagePresentation::System => theme::MUTED,
        MessagePresentation::User if label => theme::MUTED,
        MessagePresentation::Agent if label => theme::ACCENT,
        _ => theme::TEXT,
    };
    let text = if label {
        match line.text.as_str() {
            "You" => "你",
            "Agent" => "◇ Agent",
            "Error" => "错误",
            "System" => "状态",
            _ => &line.text,
        }
    } else {
        &line.text
    };
    let style = Style::default().fg(color);
    let style = if label && !matches!(line.presentation, MessagePresentation::Plain) {
        style.add_modifier(Modifier::BOLD)
    } else {
        style
    };
    if matches!(
        line.presentation,
        MessagePresentation::User | MessagePresentation::Error
    ) {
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
        Paragraph::new("观察面板").style(Style::default().fg(theme::ACCENT)),
        Rect::new(area.x + 2, area.y, area.width.saturating_sub(4), 1),
    );
    let toggle = if state.metadata_expanded {
        "[-] 会话与上下文  F3"
    } else {
        "[+] 会话与上下文  F3"
    };
    frame.render_widget(
        Paragraph::new(toggle).style(Style::default().fg(theme::MUTED)),
        state.metadata_toggle,
    );
    let meta = state.metadata_region;
    if meta.height > 0 {
        let lines = wrap_conversation(&metadata_text(state), meta.width.saturating_sub(2));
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
            .block(Block::default().padding(Padding::horizontal(1)))
            .style(Style::default().fg(theme::MUTED).bg(theme::PANEL)),
            meta,
        );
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
        format!("[{} 条新记录 · End 最新]", state.navigation.timeline_unread)
    } else {
        "[End 最新]".to_owned()
    };
    let label = if label.width() <= usize::from(area.width - 2) {
        label
    } else {
        "[最新]".to_owned()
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
        for character in logical_line.chars() {
            let character_width = UnicodeWidthChar::width(character).unwrap_or(0);
            if !line.is_empty() && line_width.saturating_add(character_width) > width {
                wrapped.push(line);
                line = String::new();
                line_width = 0;
            }
            line.push(character);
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
        .map(ComposerFeedback::text)
        .or_else(|| {
            (!state.running)
                .then(|| state.submission_blocked.clone())
                .flatten()
        })
}

pub(super) fn composer_feedback_lines(state: &TuiState, width: u16) -> Vec<String> {
    composer_feedback_text(state)
        .map(|text| wrap_conversation(&text, width))
        .unwrap_or_default()
}

pub(super) fn draw_input(frame: &mut ratatui::Frame<'_>, area: Rect, state: &mut TuiState) {
    frame.render_widget(
        Block::default().style(Style::default().bg(theme::COMPOSER)),
        Rect::new(
            area.x + 1,
            area.y,
            area.width.saturating_sub(2),
            area.height,
        ),
    );
    let width = area.width.saturating_sub(6);
    let mut feedback_lines = composer_feedback_lines(state, width);
    let feedback_height = feedback_lines
        .len()
        .min(4)
        .min(area.height.saturating_sub(3) as usize) as u16;
    let feedback_area = Rect::new(
        area.x + 4,
        area.bottom().saturating_sub(feedback_height + 1),
        width,
        feedback_height,
    );
    if feedback_lines.len() > usize::from(feedback_height) && feedback_height > 0 {
        feedback_lines.truncate(usize::from(feedback_height));
        *feedback_lines.last_mut().unwrap() = if width >= 14 {
            "… F3 查看完整提示".to_owned()
        } else {
            "… F3".to_owned()
        };
    }
    frame.render_widget(
        Paragraph::new(feedback_lines.join("\n")).style(Style::default().fg(theme::ERROR)),
        feedback_area,
    );
    let height = area.height.saturating_sub(2 + feedback_height).max(1) as usize;
    let rows = state.input.rows(width as usize);
    let (cursor_row, cursor_column) = state.input.position(&rows);
    state.input.viewport_row = state.input.viewport_row.min(cursor_row);
    if cursor_row >= state.input.viewport_row + height {
        state.input.viewport_row = cursor_row + 1 - height;
    }
    state.input.viewport_row = state
        .input
        .viewport_row
        .min(rows.len().saturating_sub(height));
    let empty = state.input.text.is_empty();
    let display = if state.running && !state.delivery.steering_enabled {
        "正在运行 · Esc 取消".to_owned()
    } else if empty && state.running {
        "补充当前任务 · Enter 发送 · F7 排队".to_owned()
    } else if empty {
        "描述问题，或输入 / 查看命令…".to_owned()
    } else {
        rows.iter()
            .skip(state.input.viewport_row)
            .take(height)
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
        Rect::new(area.x + 2, area.y + 1, 2, 1),
    );
    frame.render_widget(
        Paragraph::new(display).style(Style::default().fg(
            if empty || (state.running && !state.delivery.steering_enabled) {
                theme::MUTED
            } else {
                theme::TEXT
            },
        )),
        Rect::new(area.x + 4, area.y + 1, width, height as u16),
    );
    if (!state.running || state.delivery.steering_enabled)
        && rows.len() > height
        && area.height >= 3
    {
        let hint = format!(
            "{}–{} / {} 行",
            state.input.viewport_row + 1,
            (state.input.viewport_row + height).min(rows.len()),
            rows.len()
        );
        if hint.width() + 4 <= usize::from(area.width) {
            frame.render_widget(
                Paragraph::new(hint.clone())
                    .style(Style::default().fg(theme::MUTED).bg(theme::COMPOSER)),
                Rect::new(
                    area.right() - 2 - hint.width() as u16,
                    area.bottom() - 1,
                    hint.width() as u16,
                    1,
                ),
            );
        }
    }
    if (!state.running || state.delivery.steering_enabled)
        && state.management.is_none()
        && state.sessions.is_none()
        && state.models.is_none()
        && state.focus == Focus::Input
        && area.width >= 7
        && area.height >= 3
    {
        frame.set_cursor_position((
            area.x + 4 + (cursor_column as u16).min(width),
            area.y + 1 + (cursor_row - state.input.viewport_row) as u16,
        ));
    }
}

pub(super) fn draw_help(frame: &mut ratatui::Frame<'_>, area: Rect, state: &TuiState) {
    let mode = if !state.slash_suggestions().is_empty() {
        "方向键选择 · Enter 填入 · Esc 关闭"
    } else {
        match state.focus {
            Focus::Input => "Enter 提交 · Ctrl+J 换行 · F6 活动 · PgUp/PgDn 阅读",
            Focus::Timeline => "方向键选择 · Enter 详情 · End 最新",
            Focus::Detail => "方向键/翻页 阅读 · Enter 返回 · End 最新",
            Focus::Metadata => "方向键/翻页 阅读 · F3 收起",
            Focus::Activity => "↑↓ 选择 · ←→ 展开/收起 · F6 输入",
        }
    };
    let candidates = if state.running && state.delivery.steering_enabled {
        vec![
            "Enter 补充 · F7 排队 · Ctrl+J 换行 · Esc 取消".to_owned(),
            "Enter 补充 · F7 排队 · Esc 取消".to_owned(),
            "Enter 补充 · Esc 取消".to_owned(),
            "Esc 取消".to_owned(),
        ]
    } else if state.running {
        vec![
            "Esc 取消 · F2 观察 · Ctrl+C 退出".to_owned(),
            "Esc 取消 · Ctrl+C 退出".to_owned(),
            "Esc 取消".to_owned(),
            "Esc".to_owned(),
        ]
    } else if !state.slash_suggestions().is_empty() {
        vec![
            mode.to_owned(),
            "↑↓ 选择 · Enter 填入 · Esc 关闭".to_owned(),
            "Enter 填入 · Esc 关闭".to_owned(),
            "Enter".to_owned(),
        ]
    } else {
        let short = match state.focus {
            Focus::Input => "Enter 提交 · Ctrl+J 换行 · F2 观察",
            Focus::Timeline => "↑↓ 选择 · Enter 详情 · End 最新",
            Focus::Detail => "↑↓ 阅读 · Enter 返回 · End 最新",
            Focus::Metadata => "↑↓ 阅读 · F3 收起",
            Focus::Activity => "↑↓ 选择 · ←→ 展开/收起 · F6 输入",
        };
        let minimal = match state.focus {
            Focus::Input => "Enter 提交",
            Focus::Timeline => "Enter 详情",
            Focus::Detail => "Enter 返回",
            Focus::Metadata => "F3 收起",
            Focus::Activity => "F6 输入",
        };
        let key = if state.focus == Focus::Metadata {
            "F3"
        } else {
            "Enter"
        };
        let mut candidates = vec![format!("{mode} · F2 观察 · F4 模型 · Ctrl+Q 退出")];
        if state.focus == Focus::Input {
            candidates.push("Enter 提交 · F4 模型 · Ctrl+Q 退出".to_owned());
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
