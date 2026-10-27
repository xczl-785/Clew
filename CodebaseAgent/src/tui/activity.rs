//! Display-only activity state. Execution and persistence remain owned by Agent.
use super::{
    ConversationLine, ConversationPosition, MessagePresentation, ToolDetail, theme,
    wrap_conversation,
};
use codebase_agent::i18n::{LocaleSnapshot, Message, Text, messages};
use codebase_agent::{ToolOutcome, TraceEvent};
use ratatui::{
    style::{Color, Style},
    text::Span,
};
use std::collections::BTreeMap;

// Tool summary source prefixes retain their byte coordinates across disclosure
// changes. Continuation indentation is a visual span, outside those coordinates.
const TOOL_COLLAPSED_PREFIX: &str = "  ▸ ";
const TOOL_EXPANDED_PREFIX: &str = "  ▾ ";
const CONTINUATION_INDENT: &str = "  ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum GroupOutcome {
    Running,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolStatus {
    Queued,
    Running,
    Success,
    Failure,
    Rejected,
    Skipped,
    Aborted,
    Unknown,
}
impl ToolStatus {
    fn marker(self) -> &'static str {
        match self {
            Self::Queued => "○",
            Self::Running => "●",
            Self::Success => "✓",
            Self::Failure => "×",
            Self::Rejected => "!",
            Self::Skipped => "–",
            Self::Aborted | Self::Unknown => "?",
        }
    }

    fn label(self, locale: &LocaleSnapshot) -> String {
        match self {
            Self::Queued => locale.format(&messages::tool_queued()),
            Self::Running => locale.format(&messages::tool_running()),
            Self::Success => String::new(),
            Self::Failure => locale.format(&messages::tool_failure()),
            Self::Rejected => locale.format(&messages::tool_rejected()),
            Self::Skipped => locale.format(&messages::tool_skipped()),
            Self::Aborted => locale.format(&messages::tool_aborted()),
            Self::Unknown => locale.format(&messages::tool_unknown()),
        }
    }
    fn marker_color(self) -> Color {
        match self {
            Self::Success => Color::Rgb(19, 161, 14),
            Self::Failure => Color::Rgb(197, 15, 31),
            Self::Rejected | Self::Aborted | Self::Unknown => Color::Rgb(229, 181, 103),
            Self::Queued | Self::Running | Self::Skipped => Color::Rgb(132, 144, 155),
        }
    }
}
#[derive(Clone)]
pub(super) struct ToolNode {
    pub call_id: u64,
    pub status: ToolStatus,
    pub expanded: bool,
}
impl ToolNode {
    pub fn new(call_id: u64) -> Self {
        Self {
            call_id,
            status: ToolStatus::Queued,
            expanded: false,
        }
    }
    pub fn observe(&mut self, event: &TraceEvent) {
        let state = match event {
            TraceEvent::ToolStarted { .. } => ToolStatus::Running,
            TraceEvent::ToolFinished { outcome, .. } => {
                if *outcome == ToolOutcome::Success {
                    ToolStatus::Success
                } else {
                    ToolStatus::Failure
                }
            }
            TraceEvent::ToolRejected { .. } => ToolStatus::Rejected,
            TraceEvent::ToolSkipped { .. } => ToolStatus::Skipped,
            TraceEvent::ToolAborted { .. } => ToolStatus::Aborted,
            _ => return,
        };
        if matches!(self.status, ToolStatus::Queued | ToolStatus::Running) {
            self.status = state;
        }
    }
}
#[derive(Clone)]
pub(super) enum ActivityNode {
    ProcessMessage {
        message_id: String,
        content: String,
        stream_order: Option<(codebase_agent::ContentScope, u64)>,
    },
    ProcessPreview {
        scope: codebase_agent::ContentScope,
        output_index: u64,
        message_id: Option<String>,
        content: String,
        audit: bool,
    },
    Tool(ToolNode),
    Checkpoint(codebase_agent::i18n::Text),
}
impl ActivityNode {
    fn stream_order(&self) -> Option<(&codebase_agent::ContentScope, u64)> {
        match self {
            Self::ProcessPreview {
                scope,
                output_index,
                ..
            } => Some((scope, *output_index)),
            Self::ProcessMessage {
                stream_order: Some((scope, output_index)),
                ..
            } => Some((scope, *output_index)),
            _ => None,
        }
    }
}
#[derive(Clone)]
pub(super) struct ActivityItem {
    /// Stable across preview reconciliation and retries; never a vector index.
    pub id: usize,
    pub segment: usize,
    pub content: ActivityNode,
}

#[derive(Clone)]
pub(super) struct ActivityGroup {
    pub session_id: String,
    pub turn_id: Option<u64>,
    pub nodes: Vec<ActivityItem>,
    pub segment: usize,
    next_node_id: usize,
    pub expanded: bool,
    pub manual: bool,
    pub outcome: GroupOutcome,
}
impl ActivityGroup {
    pub fn push_node(&mut self, content: ActivityNode) {
        let id = self.next_node_id;
        self.next_node_id += 1;
        self.nodes.push(ActivityItem {
            id,
            segment: self.segment,
            content,
        });
    }

    pub fn node_mut(&mut self, id: usize) -> Option<&mut ActivityNode> {
        self.nodes
            .iter_mut()
            .find(|node| node.id == id)
            .map(|node| &mut node.content)
    }
    pub fn has_process_message(&self, id: &str) -> bool {
        self.nodes.iter().any(|node| match &node.content {
            ActivityNode::ProcessMessage { message_id, .. } => message_id == id,
            ActivityNode::ProcessPreview {
                message_id: Some(message_id),
                ..
            } => message_id == id,
            _ => false,
        })
    }
    pub fn has_process_preview(
        &self,
        scope: &codebase_agent::ContentScope,
        message: &codebase_agent::ProcessContent,
    ) -> bool {
        message.message_id.as_deref().is_some_and(|id| self.has_process_message(id)) || self.nodes.iter().any(|node| matches!(&node.content,
            ActivityNode::ProcessPreview { scope: existing, output_index, .. } if existing == scope && *output_index == message.output_index))
    }
    pub fn add_process_message(&mut self, message_id: String, content: String) {
        if content.trim().is_empty()
            || self.nodes.iter().any(|node| matches!(&node.content,
                ActivityNode::ProcessMessage { message_id: existing, .. } if existing == &message_id))
        {
            return;
        }
        let stream_order = self.nodes.iter().find_map(|node| match &node.content {
            ActivityNode::ProcessPreview {
                scope,
                output_index,
                message_id: Some(existing),
                ..
            } if existing == &message_id => Some((scope.clone(), *output_index)),
            _ => None,
        });
        let committed = ActivityNode::ProcessMessage {
            message_id: message_id.clone(),
            content,
            stream_order,
        };
        if let Some(node) = self.nodes.iter_mut().find(|node| matches!(&node.content,
            ActivityNode::ProcessPreview { message_id: Some(existing), .. } if existing == &message_id)) {
            node.content = committed;
        } else {
            self.push_node(committed);
        }
    }
    pub fn reconcile_process_preview(
        &mut self,
        scope: &codebase_agent::ContentScope,
        messages: &[codebase_agent::ProcessContent],
    ) {
        // Snapshots are authoritative for this attempt, including an empty
        // terminal replacement. Never let a discarded candidate become Audit.
        self.nodes.retain(|node| {
            !matches!(&node.content,
            ActivityNode::ProcessPreview { scope: existing, output_index, audit: false, .. }
            if existing == scope && !messages.iter().any(|message|
                message.output_index == *output_index && !message.content.trim().is_empty()))
        });
    }
    pub fn update_process_preview(
        &mut self,
        scope: &codebase_agent::ContentScope,
        message: codebase_agent::ProcessContent,
    ) {
        if message.content.trim().is_empty() || message.message_id.as_ref().is_some_and(|id|
            self.nodes.iter().any(|node| matches!(&node.content, ActivityNode::ProcessMessage { message_id, .. } if message_id == id))) {
            return;
        }
        if let Some(node) = self.nodes.iter_mut().find(|node| {
            matches!(&node.content,
            ActivityNode::ProcessPreview { scope: existing, output_index, audit: false, .. }
            if existing == scope && *output_index == message.output_index)
        }) {
            if let ActivityNode::ProcessPreview {
                content,
                message_id,
                ..
            } = &mut node.content
            {
                *content = message.content;
                *message_id = message.message_id;
            }
        } else {
            self.push_node(ActivityNode::ProcessPreview {
                scope: scope.clone(),
                output_index: message.output_index,
                message_id: message.message_id,
                content: message.content,
                audit: false,
            });
        }
    }
    pub fn finish_process_preview(&mut self, discard: bool) {
        if discard {
            self.nodes.retain(|node| {
                !matches!(
                    &node.content,
                    ActivityNode::ProcessPreview { audit: false, .. }
                )
            });
        } else {
            for node in &mut self.nodes {
                if let ActivityNode::ProcessPreview { audit, .. } = &mut node.content {
                    *audit = true;
                }
            }
        }
    }
    pub fn new(session_id: String, turn_id: Option<u64>) -> Self {
        Self {
            session_id,
            turn_id,
            nodes: Vec::new(),
            segment: 0,
            next_node_id: 0,
            expanded: true,
            manual: false,
            outcome: GroupOutcome::Running,
        }
    }
    pub fn add_tool(&mut self, call_id: u64) -> &mut ToolNode {
        let index = self
            .nodes
            .iter()
            .position(
                |node| matches!(&node.content, ActivityNode::Tool(tool) if tool.call_id == call_id),
            )
            .unwrap_or_else(|| {
                self.push_node(ActivityNode::Tool(ToolNode::new(call_id)));
                self.nodes.len() - 1
            });
        match &mut self.nodes[index].content {
            ActivityNode::Tool(tool) => tool,
            _ => unreachable!(),
        }
    }
    pub fn set_expanded(&mut self, expanded: bool) {
        self.expanded = expanded;
        self.manual = true;
    }
    pub fn finish(&mut self, outcome: GroupOutcome, reading: bool) {
        self.outcome = outcome;
        for node in &mut self.nodes {
            if let ActivityNode::Tool(tool) = &mut node.content
                && matches!(tool.status, ToolStatus::Queued | ToolStatus::Running)
            {
                tool.status = ToolStatus::Unknown;
            }
        }
        if !self.manual && !reading {
            self.expanded = outcome != GroupOutcome::Completed;
        }
    }
    #[cfg(test)]
    pub fn lines(
        &self,
        entry: usize,
        width: u16,
        tools: &BTreeMap<(String, u64), ToolDetail>,
        activity: Option<&RunActivity>,
        preview_active: bool,
    ) -> Vec<ConversationLine> {
        self.lines_localized(
            entry,
            width,
            tools,
            activity,
            preview_active,
            &LocaleSnapshot::new("zh-Hans").unwrap(),
        )
    }
    pub fn lines_localized(
        &self,
        entry: usize,
        width: u16,
        tools: &BTreeMap<(String, u64), ToolDetail>,
        activity: Option<&RunActivity>,
        preview_active: bool,
        locale: &LocaleSnapshot,
    ) -> Vec<ConversationLine> {
        let segment_empty = !self.nodes.iter().any(|node| node.segment == entry);
        if segment_empty && (self.outcome != GroupOutcome::Running || entry != self.segment) {
            return Vec::new();
        }
        let status = activity.map(|activity| activity.transient_status(preview_active));
        let label = match self.outcome {
            GroupOutcome::Running if preview_active => {
                locale.format(&messages::activity_answering())
            }
            GroupOutcome::Running => status
                .as_ref()
                .and_then(|status| status.text(locale))
                .unwrap_or_else(|| {
                    activity.map_or_else(
                        || locale.format(&messages::activity_preparing()),
                        |activity| activity.summary(locale),
                    )
                }),
            GroupOutcome::Completed => locale.format(&messages::activity_completed()),
            GroupOutcome::Failed => locale.format(&messages::activity_failed()),
            GroupOutcome::Cancelled => locale.format(&messages::activity_cancelled()),
            GroupOutcome::Interrupted => locale.format(&messages::activity_interrupted()),
        };
        if segment_empty {
            return rows(
                entry,
                super::display_messages::STATUS_PART,
                0,
                &label,
                width,
                theme::MUTED,
            );
        }
        let count = self
            .nodes
            .iter()
            .filter(|n| n.segment == entry && matches!(&n.content, ActivityNode::Tool(_)))
            .count();
        let title = locale.format(&messages::activity_group_title(
            if self.expanded { "▾" } else { "▸" },
            count as u64,
        ));
        let mut lines = rows(entry, 0, 0, &title, width, theme::MUTED);
        for line in &mut lines {
            let skip = "\u{25b8} "
                .len()
                .saturating_sub(line.position.byte)
                .min(line.text.len());
            line.copy = if skip == line.text.len() {
                super::copy_text::CopyRow::default()
            } else {
                super::copy_text::CopyRow::plain(&line.text[skip..], line.position.byte > 0)
                    .shift(unicode_width::UnicodeWidthStr::width(&line.text[..skip]) as u16)
            };
        }
        if !self.expanded {
            return lines;
        }
        // Presentation order may become known after the first snapshot. Keep the
        // stable node identity as the source anchor while ordering each response's messages.
        let mut ordered: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| node.segment == entry)
            .map(|node| (node.id, &node.content))
            .collect();
        for chunk in ordered.chunk_by_mut(|(_, left), (_, right)| {
            matches!((left.stream_order(), right.stream_order()), (Some((a, _)), Some((b, _))) if a == b)
        }) {
            chunk.sort_by_key(|(_, node)| node.stream_order().map(|(_, index)| index));
        }
        for (index, node) in ordered {
            let part = index + 1;
            match node {
                ActivityNode::ProcessMessage { content, .. }
                | ActivityNode::ProcessPreview { content, .. } => {
                    if matches!(node, ActivityNode::ProcessPreview { audit: true, .. }) {
                        lines.extend(rows(
                            entry,
                            part,
                            0,
                            &locale.format(&messages::activity_unconfirmed()),
                            width,
                            theme::MUTED,
                        ));
                    }
                    // Each committed message owns a stable node and source byte range.
                    // It shares the group's lifetime, but never a tool's disclosure state.
                    for line in super::markdown::render(content, width.saturating_sub(2).max(1)) {
                        let mut spans = vec![Span::raw("  ")];
                        spans.extend(line.spans);
                        lines.push(ConversationLine {
                            copy: line.copy.shift(2),
                            decoration: super::MessageDecoration::default(),
                            is_header: false,
                            text: spans.iter().map(|span| span.content.as_ref()).collect(),
                            spans,
                            position: ConversationPosition {
                                entry,
                                part,
                                field: 1,
                                byte: line.byte,
                            },
                            presentation: MessagePresentation::Plain,
                        });
                    }
                }
                ActivityNode::Checkpoint(text) => lines.extend(rows(
                    entry,
                    part,
                    0,
                    &locale.text(text),
                    width,
                    theme::MUTED,
                )),
                ActivityNode::Tool(tool) => {
                    let detail = tools.get(&(self.session_id.clone(), tool.call_id));
                    let (name, argument) = detail.map_or_else(
                        || {
                            (
                                locale.format(&messages::tool_call_fallback(tool.call_id)),
                                None,
                            )
                        },
                        |detail| describe(detail, locale),
                    );
                    let mut spans = vec![
                        Span::styled(
                            if tool.expanded {
                                TOOL_EXPANDED_PREFIX
                            } else {
                                TOOL_COLLAPSED_PREFIX
                            },
                            Style::default().fg(Color::Rgb(90, 96, 104)),
                        ),
                        Span::styled(
                            format!("{} ", tool.status.marker()),
                            Style::default().fg(tool.status.marker_color()),
                        ),
                        Span::styled(name, Style::default().fg(theme::TEXT)),
                    ];
                    if let Some(argument) = argument {
                        spans.push(Span::styled(
                            format!("  {argument}"),
                            Style::default().fg(theme::TEXT),
                        ));
                    }
                    if !tool.status.label(locale).is_empty() {
                        spans.push(Span::styled(
                            format!(" · {}", tool.status.label(locale)),
                            Style::default().fg(theme::TEXT),
                        ));
                    }
                    lines.extend(indented_rows(entry, part, 0, spans, width, true));
                    if tool.expanded
                        && let Some(detail) = detail
                    {
                        let content = locale.format(&messages::tool_details(
                            detail
                                .arguments
                                .clone()
                                .unwrap_or_else(|| locale.format(&messages::tool_not_recorded())),
                            detail
                                .output
                                .clone()
                                .unwrap_or_else(|| locale.format(&messages::tool_no_result())),
                        ));
                        lines.extend(indented_rows(
                            entry,
                            part,
                            1,
                            vec![Span::styled(content, Style::default().fg(theme::MUTED))],
                            width,
                            false,
                        ));
                    }
                }
            }
        }
        if self.outcome == GroupOutcome::Running
            && entry == self.segment
            && !preview_active
            && let Some(label) = status.as_ref().and_then(|status| status.text(locale))
        {
            let indent = width.saturating_sub(1).min(2);
            let mut status = rows(
                entry,
                super::display_messages::STATUS_PART,
                0,
                &label,
                width.saturating_sub(indent),
                theme::MUTED,
            );
            // Decoration is outside the source byte range, including wrapped rows.
            for line in &mut status {
                let padding = " ".repeat(usize::from(indent));
                line.copy = std::mem::take(&mut line.copy).shift(indent);
                line.text.insert_str(0, &padding);
                line.spans.insert(0, Span::raw(padding));
            }
            lines.extend(status);
        }
        lines
    }
}
fn describe(detail: &ToolDetail, locale: &LocaleSnapshot) -> (String, Option<String>) {
    let name = match detail.tool_name.as_str() {
        "read_file" => locale.format(&messages::tool_read_file()),
        "search_text" => locale.format(&messages::tool_search_text()),
        "list_files" => locale.format(&messages::tool_list_files()),
        "find_files" => locale.format(&messages::tool_find_files()),
        "repository_info" => locale.format(&messages::tool_repository_info()),
        name => name.to_owned(),
    };
    let argument = detail
        .arguments
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| {
            let query = if matches!(detail.tool_name.as_str(), "search_text" | "find_files") {
                v.get("query")
                    .and_then(|v| v.as_str())
                    .filter(|s| !s.is_empty())
            } else {
                None
            };
            query
                .or_else(|| v.get("path").and_then(|v| v.as_str()))
                .map(str::to_owned)
        });
    (name.to_owned(), argument)
}

fn rows(
    entry: usize,
    part: usize,
    field: u8,
    text: &str,
    width: u16,
    color: ratatui::style::Color,
) -> Vec<ConversationLine> {
    styled_rows(
        entry,
        part,
        field,
        vec![Span::styled(text.to_owned(), Style::default().fg(color))],
        width,
    )
}
fn styled_rows(
    entry: usize,
    part: usize,
    field: u8,
    spans: Vec<Span<'static>>,
    width: u16,
) -> Vec<ConversationLine> {
    styled_rows_with_indent(entry, part, field, spans, width, 0, false)
}

fn indented_rows(
    entry: usize,
    part: usize,
    field: u8,
    spans: Vec<Span<'static>>,
    width: u16,
    first_has_source_indent: bool,
) -> Vec<ConversationLine> {
    let indent = if width >= 4 {
        CONTINUATION_INDENT.len() as u16
    } else {
        0
    };
    styled_rows_with_indent(
        entry,
        part,
        field,
        spans,
        width,
        indent,
        first_has_source_indent,
    )
}

fn styled_rows_with_indent(
    entry: usize,
    part: usize,
    field: u8,
    spans: Vec<Span<'static>>,
    width: u16,
    indent: u16,
    first_has_source_indent: bool,
) -> Vec<ConversationLine> {
    // Wrap one source string, then intersect each row with the original style ranges.
    // Byte offsets remain scoped to the stable node, including wrapped summaries.
    let spans = spans
        .into_iter()
        .map(|span| {
            Span::styled(
                span.content
                    .chars()
                    .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
                    .collect::<String>(),
                span.style,
            )
        })
        .collect::<Vec<_>>();
    let skip_copy = if first_has_source_indent {
        spans.iter().take(2).map(|s| s.content.len()).sum()
    } else {
        0
    };
    let clean = spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect::<String>();
    let mut byte = 0;
    let mut result = Vec::new();
    for line in clean.split('\n') {
        let mut offset = 0;
        let wrapped_rows = if result.is_empty() && first_has_source_indent && indent > 0 {
            let mut full_width = wrap_conversation(line, width.max(1));
            let first = full_width.remove(0);
            let mut wrapped = vec![first.clone()];
            if first.len() < line.len() {
                wrapped.extend(wrap_conversation(
                    &line[first.len()..],
                    width.saturating_sub(indent).max(1),
                ));
            }
            wrapped
        } else {
            wrap_conversation(line, width.saturating_sub(indent).max(1))
        };
        for wrapped in wrapped_rows {
            let padding = if result.is_empty() && first_has_source_indent {
                0
            } else {
                indent
            };
            let start = byte + offset;
            let end = start + wrapped.len();
            let mut span_start = 0;
            let mut row_spans = Vec::new();
            if padding > 0 {
                row_spans.push(Span::raw(CONTINUATION_INDENT));
            }
            for span in &spans {
                let span_end = span_start + span.content.len();
                let from = start.max(span_start);
                let to = end.min(span_end);
                if from < to {
                    row_spans.push(Span::styled(clean[from..to].to_owned(), span.style));
                }
                span_start = span_end;
            }
            let skip = skip_copy.saturating_sub(start).min(wrapped.len());
            let copy = if skip == wrapped.len() && !wrapped.is_empty() {
                super::copy_text::CopyRow::default()
            } else {
                super::copy_text::CopyRow::plain(&wrapped[skip..], offset > 0)
                    .shift(padding + unicode_width::UnicodeWidthStr::width(&wrapped[..skip]) as u16)
            };
            result.push(ConversationLine {
                copy,
                decoration: super::MessageDecoration::default(),
                is_header: false,
                text: wrapped.clone(),
                position: ConversationPosition {
                    entry,
                    part,
                    field,
                    byte: start,
                },
                presentation: MessagePresentation::Plain,
                spans: row_spans,
            });
            offset += wrapped.len();
        }
        byte += line.len() + 1;
    }
    result
}
// Locate the marker by its source byte offset, never by user-controlled path text.
fn tool_status_span(position: ConversationPosition, spans: &[Span<'_>]) -> Option<usize> {
    let mut byte = position.byte;
    for (index, span) in spans.iter().enumerate() {
        // Continuation indentation is presentation only, outside source offsets.
        if index == 0
            && position.byte > 0
            && span.content == CONTINUATION_INDENT
            && span.style == Style::default()
        {
            continue;
        }
        if byte == TOOL_COLLAPSED_PREFIX.len() {
            return Some(index);
        }
        byte += span.content.len();
    }
    None
}
pub(super) use super::display_messages::breathing_color;
impl ActivityGroup {
    pub(super) fn has_breathing_line(
        &self,
        position: ConversationPosition,
        spans: &[Span<'_>],
        activity: &RunActivity,
        preview_active: bool,
    ) -> bool {
        if self.outcome != GroupOutcome::Running || position.field != 0 {
            return false;
        }
        (activity.transient_status(preview_active).breathing()
            && (self.nodes.is_empty()
                || (self.expanded && position.part == super::display_messages::STATUS_PART)))
            || (self.expanded
                && position.part > 0
                && matches!(self.nodes.iter().find(|node| node.id == position.part-1).map(|node| &node.content),Some(ActivityNode::Tool(tool)) if tool.status==ToolStatus::Running)
                && tool_status_span(position, spans).is_some())
    }
    pub(super) fn animate_line(
        &self,
        position: ConversationPosition,
        spans: &mut [Span<'_>],
        activity: &RunActivity,
        preview_active: bool,
        color: Color,
    ) {
        if self.outcome != GroupOutcome::Running || position.field != 0 {
            return;
        }
        let thinking = activity.transient_status(preview_active).breathing();
        if thinking
            && (self.nodes.is_empty()
                || (self.expanded && position.part == super::display_messages::STATUS_PART))
        {
            super::display_messages::animate_spans(spans, color);
        } else if self.expanded
            && position.part > 0
            && let Some(ActivityNode::Tool(tool)) = self
                .nodes
                .iter()
                .find(|node| node.id == position.part - 1)
                .map(|node| &node.content)
            && tool.status == ToolStatus::Running
            && let Some(index) = tool_status_span(position, spans)
        {
            spans[index].style = spans[index].style.fg(color);
        }
    }
}

#[derive(Clone, Default)]
pub(super) enum RunPhase {
    #[default]
    Idle,
    Processing(Message),
    Request {
        compaction: bool,
        attempt: u8,
        waiting: bool,
    },
    Retry {
        compaction: bool,
        attempt: u8,
        delay_millis: u64,
    },
    Tools,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Clone, Default)]
pub(super) struct RunActivity {
    pub(super) phase: RunPhase,
    // Observed call lifecycle, not physical workers or execution-domain capacity.
    pub(super) executing: std::collections::BTreeSet<u64>,
    pub(super) cancellation_requested: bool,
}

impl RunActivity {
    pub(super) fn thinking(&self) -> bool {
        !self.cancellation_requested
            && self.executing.is_empty()
            && matches!(
                self.phase,
                RunPhase::Request {
                    compaction: false,
                    ..
                }
            )
    }
    /// Adapt Agent facts to the common withdrawable status slot; no parallel lifecycle cache.
    pub(super) fn transient_status(
        &self,
        preview_active: bool,
    ) -> super::display_messages::TransientStatus {
        let mut status = super::display_messages::TransientStatus::default();
        if preview_active
            || self.terminal()
            || (!self.executing.is_empty() && !self.cancellation_requested)
        {
            status.withdraw();
            return status;
        }
        status.replace(self.status_text(), self.thinking());
        status
    }
    pub(super) fn summary(&self, locale: &LocaleSnapshot) -> String {
        let mut status = super::display_messages::TransientStatus::default();
        status.replace(self.status_text(), false);
        status.text(locale).unwrap_or_default()
    }
    fn status_text(&self) -> Text {
        if self.cancellation_requested && !self.terminal() {
            return messages::activity_cancelling().into();
        }
        let text = match &self.phase {
            RunPhase::Idle => messages::activity_ready(),
            RunPhase::Processing(text) => text.clone(),
            RunPhase::Request {
                compaction: true, ..
            } => messages::activity_compacting(),
            RunPhase::Request { .. } => messages::activity_thinking(),
            RunPhase::Retry {
                compaction: true, ..
            } => messages::activity_compact_retry(),
            RunPhase::Retry { .. } => messages::activity_retry(),
            RunPhase::Tools if self.executing.is_empty() => messages::activity_results(),
            RunPhase::Tools => messages::activity_tools(),
            RunPhase::Completed => messages::activity_completed(),
            RunPhase::Cancelled => messages::activity_cancelled(),
            RunPhase::Failed => messages::activity_failed(),
        };
        text.into()
    }

    pub(super) fn terminal(&self) -> bool {
        matches!(
            self.phase,
            RunPhase::Completed | RunPhase::Cancelled | RunPhase::Failed
        )
    }

    pub(super) fn finish(&mut self, phase: RunPhase) {
        self.phase = phase;
        self.executing.clear();
        self.cancellation_requested = false;
    }

    pub(super) fn observe(&mut self, event: &TraceEvent) {
        if self.terminal() {
            return;
        }
        match event {
            TraceEvent::TurnStarted => {
                self.phase = RunPhase::Processing(messages::activity_running())
            }
            TraceEvent::ModelRequested { .. } => {
                self.phase = RunPhase::Request {
                    compaction: false,
                    attempt: 1,
                    waiting: false,
                }
            }
            TraceEvent::CompactionStarted { .. } => {
                self.phase = RunPhase::Request {
                    compaction: true,
                    attempt: 1,
                    waiting: false,
                }
            }
            TraceEvent::ModelWaitThresholdReached { .. }
            | TraceEvent::CompactionWaitThresholdReached { .. } => {
                // A wait notice may arrive during backoff; it must not erase the retry fact.
                if let RunPhase::Request { waiting, .. } = &mut self.phase {
                    *waiting = true;
                }
            }
            TraceEvent::ModelRetryScheduled {
                failed_attempt,
                delay_millis,
                ..
            }
            | TraceEvent::CompactionRetryScheduled {
                failed_attempt,
                delay_millis,
                ..
            } => {
                self.phase = RunPhase::Retry {
                    compaction: matches!(event, TraceEvent::CompactionRetryScheduled { .. }),
                    attempt: failed_attempt.saturating_add(1),
                    delay_millis: *delay_millis,
                };
            }
            TraceEvent::ModelRetryStarted { attempt }
            | TraceEvent::CompactionRetryStarted { attempt } => {
                self.phase = RunPhase::Request {
                    compaction: matches!(event, TraceEvent::CompactionRetryStarted { .. }),
                    attempt: *attempt,
                    waiting: false,
                };
            }
            TraceEvent::ModelReturnedToolCalls { .. } => self.phase = RunPhase::Tools,
            TraceEvent::ToolStarted { call_id, .. } => {
                self.executing.insert(call_id.value());
                self.phase = RunPhase::Tools;
            }
            TraceEvent::ToolFinished { call_id, .. }
            | TraceEvent::ToolAborted { call_id }
            | TraceEvent::ToolSkipped { call_id }
            | TraceEvent::ToolRejected { call_id } => {
                self.executing.remove(&call_id.value());
            }
            TraceEvent::ModelReturnedFinalAnswer => {
                self.phase = RunPhase::Processing(messages::activity_committing())
            }
            TraceEvent::CompactionSucceeded { .. } => {
                self.phase = RunPhase::Processing(messages::activity_compact_completed())
            }
            TraceEvent::CompactionFailed { .. } => {
                self.phase = RunPhase::Processing(messages::activity_compact_failed())
            }
            TraceEvent::ModelFailed { .. } => {
                self.phase = RunPhase::Processing(messages::activity_request_failed())
            }
            TraceEvent::TurnCompleted => self.finish(RunPhase::Completed),
            TraceEvent::TurnCancelled => self.finish(RunPhase::Cancelled),
            TraceEvent::TurnFailed { .. } => self.finish(RunPhase::Failed),
            _ => {}
        }
    }

    pub(super) fn label(&self, locale: &LocaleSnapshot) -> String {
        if self.cancellation_requested && !self.terminal() {
            return locale.format(&messages::activity_cancelling_detail());
        }
        match &self.phase {
            RunPhase::Idle => locale.format(&messages::activity_ready()),
            RunPhase::Processing(text) => locale.format(text),
            RunPhase::Request {
                compaction,
                attempt,
                waiting,
            } => locale.format(&messages::activity_request_detail(
                *attempt as u64,
                match (*compaction, *waiting) {
                    (true, true) => locale.format(&messages::activity_compact_wait()),
                    (true, false) => locale.format(&messages::activity_compact_active()),
                    (false, true) => locale.format(&messages::activity_model_wait()),
                    (false, false) => locale.format(&messages::activity_model_request()),
                },
            )),
            RunPhase::Retry {
                compaction,
                attempt,
                delay_millis,
            } => locale.format(&messages::activity_retry_detail(
                *attempt as u64,
                *delay_millis,
                if *compaction {
                    locale.format(&messages::activity_compact_retry_wait())
                } else {
                    locale.format(&messages::activity_retry_wait())
                },
            )),
            RunPhase::Tools => {
                locale.format(&messages::activity_tools_detail(self.executing.len() as u64))
            }
            RunPhase::Completed => locale.format(&messages::activity_completed()),
            RunPhase::Cancelled => locale.format(&messages::activity_cancelled()),
            RunPhase::Failed => locale.format(&messages::activity_failed()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_tool_wrap_omits_disclosure_status_and_continuation_padding() {
        let spans = vec![
            Span::raw(TOOL_EXPANDED_PREFIX),
            Span::raw("* "),
            Span::raw("read_file path/to/file - running"),
        ];
        for width in [1, 4, 12, 80] {
            let lines = indented_rows(1, 1, 0, spans.clone(), width, true);
            let copied = lines
                .iter()
                .filter(|line| line.copy.present)
                .map(|line| line.copy.text.as_str())
                .collect::<String>();
            assert_eq!(copied, "read_file path/to/file - running", "width {width}");
            for line in lines
                .iter()
                .skip(1)
                .filter(|line| !line.copy.cells.is_empty())
            {
                if width >= 4 {
                    assert!(line.copy.cells[0].0 >= 2);
                }
            }
        }
        let lines = indented_rows(
            1,
            1,
            1,
            vec![Span::raw("arguments:\n  source indent\n\noutput")],
            12,
            false,
        );
        let mut copied = String::new();
        for (index, line) in lines.iter().enumerate() {
            if index > 0 && !line.copy.joined {
                copied.push('\n');
            }
            copied.push_str(&line.copy.text);
        }
        assert_eq!(copied, "arguments:\n  source indent\n\noutput");
    }

    use ratatui::style::Modifier;

    #[test]
    fn tool_states_have_distinct_shapes_and_muted_details() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for (status, marker) in [
                (ToolStatus::Queued, "○"),
                (ToolStatus::Running, "●"),
                (ToolStatus::Success, "✓"),
                (ToolStatus::Failure, "×"),
                (ToolStatus::Rejected, "!"),
                (ToolStatus::Skipped, "–"),
                (ToolStatus::Aborted, "?"),
                (ToolStatus::Unknown, "?"),
            ] {
                let mut group = ActivityGroup::new("s".into(), Some(1));
                let tool = group.add_tool(1);
                tool.status = status;
                tool.expanded = true;
                let tools = BTreeMap::from([(
                    ("s".into(), 1),
                    ToolDetail {
                        tool_name: "read_file".into(),
                        arguments: Some(r#"{"path":"src/main.rs"}"#.into()),
                        output: Some("raw output".into()),
                        is_error: status == ToolStatus::Failure,
                    },
                )]);
                let lines = group.lines_localized(0, 100, &tools, None, false, &locale);
                let summary = lines
                    .iter()
                    .find(|line| line.position.part == 1 && line.position.field == 0)
                    .unwrap();
                assert!(
                    summary.text.starts_with(&format!("  ▾ {marker} ")),
                    "{}",
                    summary.text
                );
                assert_eq!(
                    status.label(&locale).is_empty(),
                    status == ToolStatus::Success
                );
                assert!(summary.spans.iter().skip(2).all(|span| {
                    span.style.fg == Some(theme::TEXT)
                        && !span.style.add_modifier.contains(Modifier::BOLD)
                }));
                for line in lines.iter().filter(|line| line.position.field == 1) {
                    assert!(
                        line.spans
                            .iter()
                            .filter(|span| !span.content.trim().is_empty())
                            .all(|span| span.style.fg == Some(theme::MUTED))
                    );
                }
            }
        }
    }

    #[test]
    fn group_title_is_neutral_and_contains_only_disclosure_and_count() {
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for outcome in [
                GroupOutcome::Running,
                GroupOutcome::Completed,
                GroupOutcome::Failed,
                GroupOutcome::Cancelled,
                GroupOutcome::Interrupted,
            ] {
                for expanded in [false, true] {
                    let mut group = ActivityGroup::new("fixture".into(), Some(1));
                    group.add_tool(1).status = ToolStatus::Failure;
                    group.finish(outcome, false);
                    group.set_expanded(expanded);
                    let lines =
                        group.lines_localized(0, 100, &BTreeMap::new(), None, false, &locale);
                    let arrow = if expanded { "▾" } else { "▸" };
                    let label = match language {
                        "zh-Hans" => "工作过程 · 1 次工具调用",
                        "zh-Hant" => "工作過程 · 1 次工具呼叫",
                        _ => "Work · 1 tool call",
                    };
                    assert_eq!(lines[0].text, format!("{arrow} {label}"));
                    assert!(
                        lines[0]
                            .spans
                            .iter()
                            .all(|span| span.style.fg == Some(theme::MUTED))
                    );
                }
            }
        }
    }
    use unicode_width::UnicodeWidthStr;
    #[test]
    fn expanded_wait_is_single_and_tool_spans_preserve_chinese_offsets() {
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.segment = 1;
        group.add_tool(1).status = ToolStatus::Success;
        let detail = ToolDetail {
            tool_name: "find_files".into(),
            arguments: Some(r#"{"query":"中文路径🦀","path":"src"}"#.into()),
            ..ToolDetail::default()
        };
        let tools = BTreeMap::from([(("s".into(), 1), detail)]);
        let activity = RunActivity {
            phase: RunPhase::Request {
                compaction: false,
                attempt: 1,
                waiting: false,
            },
            ..RunActivity::default()
        };
        let lines = group.lines(1, 80, &tools, Some(&activity), false);
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.text.contains("正在思考中"))
                .count(),
            1
        );
        assert!(!lines[0].text.contains("正在思考中"));
        assert!(lines.last().unwrap().text.starts_with("  正在思考中"));
        for language in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let status = group
                .lines_localized(1, 8, &tools, Some(&activity), false, &locale)
                .into_iter()
                .filter(|line| line.position.part == super::super::display_messages::STATUS_PART)
                .collect::<Vec<_>>();
            let label = activity.summary(&locale);
            assert_eq!(
                status
                    .iter()
                    .map(|line| &line.text[2..])
                    .collect::<String>(),
                label
            );
            for line in status {
                assert!(line.text.starts_with("  "));
                assert!(line.text.width() <= 8);
                assert!(label[line.position.byte..].starts_with(&line.text[2..]));
            }
        }
        let summary = lines.iter().find(|l| l.position.part == 1).unwrap();
        assert!(summary.text.contains("查找文件  中文路径🦀"));
        assert!(!summary.text.contains("成功"));
        assert!(summary.spans.iter().any(|s| s.content == "查找文件"
            && s.style.fg == Some(theme::TEXT)
            && !s.style.add_modifier.contains(Modifier::BOLD)));
        assert!(
            summary.spans.iter().any(
                |s| s.content == "✓ " && s.style.fg == Some(ToolStatus::Success.marker_color())
            )
        );
        for width in [1, 3, 7, 14] {
            let wrapped = group
                .lines(1, width, &tools, Some(&activity), false)
                .into_iter()
                .filter(|l| l.position.part == 1)
                .collect::<Vec<_>>();
            assert_eq!(
                wrapped.iter().map(|l| l.text.as_str()).collect::<String>(),
                summary.text
            );
            for line in wrapped {
                let decoration_spans = usize::from(width >= 4 && line.position.byte > 0);
                if decoration_spans > 0 {
                    assert_eq!(line.spans[0].content, "  ");
                    assert_eq!(line.spans[0].style, Style::default());
                }
                let text = line
                    .spans
                    .iter()
                    .skip(decoration_spans)
                    .map(|s| s.content.as_ref())
                    .collect::<String>();
                assert_eq!(text, line.text);
                assert!(summary.text.is_char_boundary(line.position.byte));
                assert!(summary.text[line.position.byte..].starts_with(&line.text));
            }
        }
        group.set_expanded(false);
        assert_eq!(
            group.lines(1, 80, &tools, Some(&activity), false)[0].text,
            "▸ 工作过程 · 1 次工具调用"
        );
        group.set_expanded(true);
        group.add_tool(1).status = ToolStatus::Failure;
        assert!(
            group
                .lines(1, 80, &tools, Some(&activity), false)
                .iter()
                .any(|l| l.text.contains(" · 失败"))
        );
    }
    #[test]
    fn breathing_changes_only_wait_text_or_running_dot_without_disappearing() {
        use std::time::Duration;
        assert_eq!(breathing_color(Duration::ZERO), Color::Rgb(132, 132, 132));
        assert_eq!(
            breathing_color(Duration::from_millis(1400)),
            Color::Rgb(216, 216, 216)
        );
        assert_eq!(
            breathing_color(Duration::from_millis(2800)),
            Color::Rgb(132, 132, 132)
        );
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.segment = 1;
        group.add_tool(1).status = ToolStatus::Running;
        let activity = RunActivity {
            phase: RunPhase::Tools,
            executing: std::collections::BTreeSet::from([1]),
            ..RunActivity::default()
        };
        let mut lines = group.lines(1, 80, &BTreeMap::new(), Some(&activity), false);
        assert!(!lines.iter().any(|l| l.text.contains("正在思考中")));
        let line = lines.iter_mut().find(|l| l.position.part == 1).unwrap();
        let original = line.spans.clone();
        group.animate_line(
            line.position,
            &mut line.spans,
            &activity,
            false,
            Color::White,
        );
        for (before, after) in original.iter().zip(&line.spans) {
            assert_eq!(before.content, after.content);
            if before.content.trim() == "●" {
                assert_eq!(after.style.fg, Some(Color::White));
            } else {
                assert_eq!(before.style, after.style);
            }
        }
        assert_eq!(
            ToolStatus::Skipped.label(&LocaleSnapshot::new("zh-Hans").unwrap()),
            "未执行：已取消"
        );
        assert_eq!(
            ToolStatus::Unknown.label(&LocaleSnapshot::new("zh-Hans").unwrap()),
            "结果未知"
        );
    }
    #[test]
    fn tool_indentation_preserves_source_and_running_dot_across_widths() {
        for marker in ["○", "●", "✓", "×", "!", "–", "?"] {
            let source = format!("  ▸ {marker} read_file  中文/●✓.rs");
            for width in [2, 3, 4, 5, 8, 30] {
                let spans = vec![
                    Span::styled("  ▸ ", Style::default().fg(theme::MUTED)),
                    Span::styled(format!("{marker} "), Style::default().fg(theme::MUTED)),
                    Span::styled("read_file  中文/●✓.rs", Style::default().fg(theme::TEXT)),
                ];
                let lines = indented_rows(1, 1, 0, spans, width, true);
                assert_eq!(
                    lines
                        .iter()
                        .map(|line| line.text.as_str())
                        .collect::<String>(),
                    source
                );
                let mut offset = 0;
                let mut dots = 0;
                for (index, line) in lines.iter().enumerate() {
                    assert_eq!(line.position.byte, offset);
                    offset += line.text.len();
                    let visible = ratatui::text::Line::from(line.spans.clone());
                    assert!(visible.width() <= usize::from(width));
                    if width >= 4 && index > 0 {
                        assert_eq!(line.spans[0].content, "  ");
                    }
                    if let Some(dot) = tool_status_span(line.position, &line.spans) {
                        assert!(line.spans[dot].content.starts_with(marker));
                        dots += 1;
                    }
                }
                assert_eq!(dots, 1);
            }
        }
    }

    #[test]
    fn tool_detail_indentation_is_outside_source_bytes() {
        let source = "参数：{}\n结果：中文 abc";
        for width in [3, 4, 8, 30] {
            let lines = indented_rows(
                1,
                1,
                1,
                vec![Span::styled(source, Style::default().fg(theme::TEXT))],
                width,
                false,
            );
            for line in lines {
                assert!(source[line.position.byte..].starts_with(&line.text));
                let visible = ratatui::text::Line::from(line.spans.clone());
                assert!(visible.width() <= usize::from(width));
                if width >= 4 {
                    assert_eq!(line.spans[0].content, "  ");
                }
                assert_eq!(line.position.field, 1);
            }
        }
    }

    #[test]
    fn automatic_close_respects_manual_choice_and_reading() {
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.segment = 1;
        group.finish(GroupOutcome::Completed, false);
        assert!(!group.expanded);
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.segment = 1;
        group.set_expanded(true);
        group.finish(GroupOutcome::Completed, false);
        assert!(group.expanded);
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.segment = 1;
        group.finish(GroupOutcome::Completed, true);
        assert!(group.expanded);
        group.set_expanded(false);
        group.finish(GroupOutcome::Failed, false);
        assert!(!group.expanded);
    }
}
