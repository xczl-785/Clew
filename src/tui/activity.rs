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
    RecordedOpen,
    Running,
    Completed,
    Failed,
    Cancelled,
    Interrupted,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ToolStatus {
    Unrecorded,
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
            Self::Aborted | Self::Unknown | Self::Unrecorded => "?",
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
            Self::Unrecorded => locale.format(&messages::agents_unrecorded()),
        }
    }
    fn marker_color(self) -> Color {
        match self {
            Self::Success => Color::Rgb(19, 161, 14),
            Self::Failure => Color::Rgb(197, 15, 31),
            Self::Rejected | Self::Aborted | Self::Unknown | Self::Unrecorded => {
                Color::Rgb(229, 181, 103)
            }
            Self::Queued | Self::Running | Self::Skipped => Color::Rgb(132, 144, 155),
        }
    }
}
#[derive(Clone)]
pub(super) struct ToolNode {
    pub call_id: u64,
    pub status: ToolStatus,
    pub expanded: bool,
    pub reviewing: bool,
}
impl ToolNode {
    pub fn new(call_id: u64) -> Self {
        Self {
            call_id,
            status: ToolStatus::Queued,
            expanded: false,
            reviewing: false,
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
        self.reviewing = false;
        if matches!(self.status, ToolStatus::Queued | ToolStatus::Running) {
            self.status = state;
        }
    }

    fn display_status(&self, detail: Option<&ToolDetail>) -> ToolStatus {
        use codebase_agent::approvals::ApprovalError;
        if let Some(detail) = detail.filter(|detail| detail.tool_name == "run_command") {
            use codebase_agent::command_activity::CommandActivityState as S;
            if let Some(activity) = &detail.command_activity {
                return match activity.state {
                    S::Running | S::Stopping => ToolStatus::Running,
                    S::Unknown => ToolStatus::Unknown,
                    S::Exited if !activity.resources_reclaimed => ToolStatus::Unknown,
                    S::Exited
                        if activity.exit_code == Some(0) && activity.stop_reason.is_none() =>
                    {
                        ToolStatus::Success
                    }
                    S::Exited => ToolStatus::Failure,
                };
            }
            if pending_command(detail) {
                return if detail.command_state_unknown {
                    ToolStatus::Unknown
                } else {
                    ToolStatus::Running
                };
            }
        }
        if matches!(self.status, ToolStatus::Rejected | ToolStatus::Failure) {
            match detail
                .and_then(|detail| detail.approval.as_ref())
                .and_then(|receipt| receipt.failure.as_ref())
            {
                Some(ApprovalError::ReviewFailed | ApprovalError::TimedOut) => {
                    return ToolStatus::Failure;
                }
                Some(ApprovalError::Forbidden | ApprovalError::Denied) => {
                    return ToolStatus::Rejected;
                }
                _ => {}
            }
        }
        self.status
    }

    fn display_label(&self, detail: Option<&ToolDetail>, locale: &LocaleSnapshot) -> String {
        use codebase_agent::approvals::ApprovalError;
        if self.status == ToolStatus::Queued && self.reviewing {
            return locale.format(&messages::tool_reviewing());
        }
        if matches!(self.status, ToolStatus::Rejected | ToolStatus::Failure) {
            match detail
                .and_then(|detail| detail.approval.as_ref())
                .and_then(|receipt| receipt.failure.as_ref())
            {
                Some(ApprovalError::ReviewFailed) => {
                    return locale.format(&messages::tool_approval_review_failed());
                }
                Some(ApprovalError::TimedOut) => {
                    return locale.format(&messages::tool_approval_review_timed_out());
                }
                Some(ApprovalError::Forbidden) => {
                    return locale.format(&messages::tool_policy_denied());
                }
                _ => {}
            }
        }
        self.display_status(detail).label(locale)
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
            if let ActivityNode::Tool(tool) = &mut node.content {
                tool.reviewing = false;
                if matches!(tool.status, ToolStatus::Queued | ToolStatus::Running) {
                    tool.status = ToolStatus::Unknown;
                }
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
            GroupOutcome::RecordedOpen => locale.format(&messages::agents_unrecorded()),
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
        let background_only = !self.expanded && !self.manual;
        if !self.expanded && self.manual {
            return lines;
        }
        // Presentation order may become known after the first snapshot. Keep the
        // stable node identity as the source anchor while ordering each response's messages.
        let mut ordered: Vec<_> = self
            .nodes
            .iter()
            .filter(|node| node.segment == entry)
            .filter(|node| {
                !background_only
                    || matches!(&node.content, ActivityNode::Tool(tool)
                if tools.get(&(self.session_id.clone(), tool.call_id)).is_some_and(|detail|
                    detail.command_activity.is_some() || pending_command(detail)))
            })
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
                    let display_status = tool.display_status(detail);
                    let display_label = tool.display_label(detail, locale);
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
                            format!("{} ", display_status.marker()),
                            Style::default().fg(display_status.marker_color()),
                        ),
                        Span::styled(name, Style::default().fg(theme::TEXT)),
                    ];
                    if let Some(argument) = argument {
                        spans.push(Span::styled(
                            format!("  {argument}"),
                            Style::default().fg(theme::TEXT),
                        ));
                    }
                    if !display_label.is_empty() {
                        spans.push(Span::styled(
                            format!(" · {display_label}"),
                            Style::default().fg(theme::TEXT),
                        ));
                    }
                    lines.extend(indented_rows(entry, part, 0, spans, width, true));
                    if tool.expanded
                        && let Some(detail) = detail
                    {
                        let raw_content = locale.format(&messages::tool_details(
                            detail
                                .arguments
                                .clone()
                                .unwrap_or_else(|| locale.format(&messages::tool_not_recorded())),
                            detail
                                .output
                                .clone()
                                .unwrap_or_else(|| locale.format(&messages::tool_no_result())),
                        ));
                        let mut content = super::patch_details::formatted(detail, locale)
                            .map(|formatted| format!("{formatted}\n\n{raw_content}"))
                            .unwrap_or(raw_content);
                        if let Some(receipt) = &detail.approval {
                            content.push_str("\n\n");
                            content.push_str(&locale.format(&messages::approval_record()));
                            content.push('\n');
                            content.push_str(
                                &serde_json::to_string_pretty(receipt)
                                    .expect("approval receipt serializes"),
                            );
                        }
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
fn pending_command(detail: &ToolDetail) -> bool {
    detail.tool_name == "run_command"
        && detail
            .output
            .as_deref()
            .and_then(|output| serde_json::from_str::<serde_json::Value>(output).ok())
            .is_some_and(|value| {
                value
                    .get("process_id")
                    .and_then(serde_json::Value::as_str)
                    .is_some()
                    && matches!(
                        value.get("state").and_then(serde_json::Value::as_str),
                        Some("running" | "stopping")
                    )
            })
}

fn describe(detail: &ToolDetail, locale: &LocaleSnapshot) -> (String, Option<String>) {
    if let Some(summary) = super::patch_details::summary(detail, locale) {
        return summary;
    }
    let name = match detail.tool_name.as_str() {
        "read_file" => locale.format(&messages::tool_read_file()),
        "search_text" => locale.format(&messages::tool_search_text()),
        "list_files" => locale.format(&messages::tool_list_files()),
        "find_files" => locale.format(&messages::tool_find_files()),
        "repository_info" => locale.format(&messages::tool_repository_info()),
        "run_command" => locale.format(&messages::tool_run_command()),
        "poll_command" => locale.format(&messages::tool_poll_command()),
        "stop_command" => locale.format(&messages::tool_stop_command()),
        "wait_command" => locale.format(&messages::tool_wait_command()),
        "web_search" => locale.format(&messages::tool_web_search()),
        "web_open" => locale.format(&messages::tool_web_open()),
        "web_find" => locale.format(&messages::tool_web_find()),
        name => name.to_owned(),
    };
    if matches!(
        detail.tool_name.as_str(),
        "run_command" | "poll_command" | "stop_command" | "wait_command"
    ) {
        if detail.tool_name == "run_command"
            && let Some(activity) = &detail.command_activity
        {
            use codebase_agent::command_activity::{
                CommandActivityState as S, CommandContinuation as C,
            };
            let state = match activity.state {
                S::Running if activity.continuation == C::Resume => {
                    messages::command_background_resume()
                }
                S::Running => messages::command_background_running(),
                S::Stopping => messages::command_process_stopping(),
                S::Exited if activity.resources_reclaimed => messages::command_process_exited(),
                S::Exited | S::Unknown => messages::command_process_unknown(),
            };
            let suffix = activity
                .exit_code
                .map(|code| format!(" · exit={code}"))
                .unwrap_or_default();
            return (
                name,
                Some(format!(
                    "{} · {}{}",
                    activity.process_id,
                    locale.format(&state),
                    suffix
                )),
            );
        }
        if detail.command_state_unknown && pending_command(detail) {
            let value: serde_json::Value =
                serde_json::from_str(detail.output.as_deref().unwrap()).unwrap();
            return (
                name,
                Some(format!(
                    "{} · {}",
                    value["process_id"].as_str().unwrap(),
                    locale.format(&messages::command_process_unknown())
                )),
            );
        }
        let output = detail
            .output
            .as_deref()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
        let arguments = detail
            .arguments
            .as_deref()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(text).ok());
        let process_id = output
            .as_ref()
            .and_then(|value| value.get("process_id"))
            .and_then(|value| value.as_str())
            .or_else(|| {
                arguments
                    .as_ref()
                    .and_then(|value| value.get("process_id"))
                    .and_then(|value| value.as_str())
            });
        let state = output
            .as_ref()
            .and_then(|value| value.get("state"))
            .and_then(|value| value.as_str())
            .and_then(|state| match state {
                "starting" => Some(messages::command_process_starting()),
                "running" => Some(messages::command_process_running()),
                "stopping" => Some(messages::command_process_stopping()),
                "exited" => Some(messages::command_process_exited()),
                _ => None,
            });
        let argument = process_id.map(|id| match state {
            Some(state) => format!("{id} · {}", locale.format(&state)),
            None => id.to_owned(),
        });
        return (name, argument);
    }
    let argument = detail
        .arguments
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| {
            let keys: &[&str] = match detail.tool_name.as_str() {
                "search_text" | "find_files" | "web_search" => &["query", "path"],
                "web_open" => &["url", "doc_ref"],
                "web_find" => &["pattern", "doc_ref"],
                _ => &["path"],
            };
            keys.iter()
                .find_map(|key| {
                    v.get(*key)
                        .and_then(|value| value.as_str())
                        .filter(|text| !text.is_empty())
                })
                .map(str::to_owned)
        });
    (name.to_owned(), argument)
}

#[cfg(test)]
mod command_tests {
    use super::*;

    #[test]
    fn web_activity_names_and_arguments_are_localized() {
        for (language, names) in [
            ("zh-Hans", ["搜索网页", "读取网页", "查找网页内容"]),
            ("zh-Hant", ["搜尋網頁", "讀取網頁", "尋找網頁內容"]),
            ("en", ["Search web", "Read web page", "Find in page"]),
        ] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for (name, arguments, summary) in [
                ("web_search", r#"{"query":"Rust async"}"#, "Rust async"),
                (
                    "web_open",
                    r#"{"url":"https://example.com/doc"}"#,
                    "https://example.com/doc",
                ),
                (
                    "web_find",
                    r#"{"doc_ref":"web:session:1","pattern":"尾部"}"#,
                    "尾部",
                ),
                (
                    "web_open",
                    r#"{"doc_ref":"web:session:1","offset":6000}"#,
                    "web:session:1",
                ),
            ] {
                let detail = ToolDetail {
                    tool_name: name.into(),
                    arguments: Some(arguments.into()),
                    ..ToolDetail::default()
                };
                let (label, argument) = describe(&detail, &locale);
                let index = match name {
                    "web_search" => 0,
                    "web_open" => 1,
                    "web_find" => 2,
                    _ => unreachable!(),
                };
                assert_eq!(label, names[index]);
                assert_eq!(argument.as_deref(), Some(summary));
            }
        }
    }

    #[test]
    fn command_activity_names_and_process_facts_are_localized() {
        for (language, names, states) in [
            (
                "zh-Hans",
                ["运行命令", "读取命令输出", "停止命令"],
                ["等待进程启动", "进程运行中", "正在停止进程", "进程已结束"],
            ),
            (
                "zh-Hant",
                ["執行命令", "讀取命令輸出", "停止命令"],
                ["等待程序啟動", "程序執行中", "正在停止程序", "程序已結束"],
            ),
            (
                "en",
                ["Run command", "Read command output", "Stop command"],
                [
                    "Waiting for process start",
                    "Process running",
                    "Process stopping",
                    "Process exited",
                ],
            ),
        ] {
            let locale = LocaleSnapshot::new(language).unwrap();
            for (index, tool_name) in ["run_command", "poll_command", "stop_command"]
                .into_iter()
                .enumerate()
            {
                for (state, expected_state) in ["starting", "running", "stopping", "exited"]
                    .into_iter()
                    .zip(states)
                {
                    let detail = ToolDetail {
                        tool_name: tool_name.into(),
                        output: Some(serde_json::json!({"process_id":"command-17", "state":state, "stdout":"step output", "resources_reclaimed":state == "exited"}).to_string()),
                        ..ToolDetail::default()
                    };
                    let (name, argument) = describe(&detail, &locale);
                    assert_eq!(name, names[index]);
                    assert_eq!(
                        argument.as_deref(),
                        Some(format!("command-17 · {expected_state}").as_str())
                    );
                }
            }
        }
    }

    #[test]
    fn explicit_command_wait_is_named_without_showing_a_raw_tool_id() {
        let detail = ToolDetail {
            tool_name: "wait_command".into(),
            arguments: Some(r#"{"process_id":"command-17"}"#.into()),
            ..ToolDetail::default()
        };
        let locale = LocaleSnapshot::new("zh-Hans").unwrap();
        assert_eq!(
            describe(&detail, &locale),
            ("等待命令结束".into(), Some("command-17".into()))
        );
    }

    #[test]
    fn pending_or_rejected_command_lookup_keeps_requested_process_identity() {
        let locale = LocaleSnapshot::new("en").unwrap();
        for output in [None, Some(r#"{"error":{"code":"UnknownProcess"}}"#.into())] {
            let detail = ToolDetail {
                tool_name: "poll_command".into(),
                arguments: Some(r#"{"process_id":"command-17","yield_time_ms":1000}"#.into()),
                output,
                ..ToolDetail::default()
            };
            assert_eq!(describe(&detail, &locale).1.as_deref(), Some("command-17"));
        }
    }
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
impl ActivityGroup {
    pub(super) fn has_animated_line(
        &self,
        position: ConversationPosition,
        activity: &RunActivity,
        preview_active: bool,
    ) -> bool {
        self.outcome == GroupOutcome::Running
            && position.field == 0
            && activity.transient_status(preview_active).animated()
            && (self.nodes.is_empty()
                || (self.expanded && position.part == super::display_messages::STATUS_PART))
    }
}

#[derive(Clone, Default)]
pub(super) enum RunPhase {
    #[default]
    Idle,
    Processing(Message),
    Request {
        compaction: bool,
    },
    Retry {
        compaction: bool,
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
    fn request_active(&self) -> bool {
        !self.cancellation_requested
            && self.executing.is_empty()
            && matches!(self.phase, RunPhase::Request { .. })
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
        status.replace(self.status_text(), self.request_active());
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
            TraceEvent::TurnStarted { task_kind } => {
                self.phase = if *task_kind == codebase_agent::TaskKind::Compact {
                    RunPhase::Request { compaction: true }
                } else {
                    RunPhase::Processing(messages::activity_running())
                }
            }
            TraceEvent::ModelRequested { .. } => {
                self.phase = RunPhase::Request { compaction: false }
            }
            TraceEvent::CompactionStarted { .. } => {
                self.phase = RunPhase::Request { compaction: true }
            }
            TraceEvent::ModelRetryScheduled { .. }
            | TraceEvent::CompactionRetryScheduled { .. } => {
                self.phase = RunPhase::Retry {
                    compaction: matches!(event, TraceEvent::CompactionRetryScheduled { .. }),
                };
            }
            TraceEvent::ModelRetryStarted { .. } | TraceEvent::CompactionRetryStarted { .. } => {
                self.phase = RunPhase::Request {
                    compaction: matches!(event, TraceEvent::CompactionRetryStarted { .. }),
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approval_result_labels_use_receipt_facts_and_keep_review_distinct_from_execution() {
        use codebase_agent::approvals::{ApprovalError, ApprovalMode, ApprovalSource, Receipt};
        for language in ["zh-Hans", "zh-Hant", "en"] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let mut node = ToolNode::new(1);
            node.reviewing = true;
            assert_eq!(node.status, ToolStatus::Queued);
            assert_eq!(
                node.display_label(None, &locale),
                locale.format(&messages::tool_reviewing())
            );
            assert_eq!(node.display_status(None), ToolStatus::Queued);
            node.status = ToolStatus::Running;
            assert_eq!(
                node.display_label(None, &locale),
                locale.format(&messages::tool_running())
            );
            for (failure, status, message) in [
                (
                    ApprovalError::Denied,
                    ToolStatus::Rejected,
                    messages::tool_rejected(),
                ),
                (
                    ApprovalError::ReviewFailed,
                    ToolStatus::Failure,
                    messages::tool_approval_review_failed(),
                ),
                (
                    ApprovalError::TimedOut,
                    ToolStatus::Failure,
                    messages::tool_approval_review_timed_out(),
                ),
                (
                    ApprovalError::Forbidden,
                    ToolStatus::Rejected,
                    messages::tool_policy_denied(),
                ),
            ] {
                let mut receipt = Receipt::from_error(ApprovalMode::Auto, 1, failure);
                receipt.source = ApprovalSource::Automatic;
                let detail = ToolDetail {
                    approval: Some(receipt),
                    output: Some("ORIGINAL OUTPUT".into()),
                    ..Default::default()
                };
                for recorded_status in [ToolStatus::Rejected, ToolStatus::Failure] {
                    node.status = recorded_status;
                    assert_eq!(node.display_status(Some(&detail)), status);
                    assert_eq!(
                        node.display_label(Some(&detail), &locale),
                        locale.format(&message)
                    );
                }
                assert_eq!(detail.output.as_deref(), Some("ORIGINAL OUTPUT"));
            }
            let detail = ToolDetail {
                output: Some("Forbidden ReviewFailed".into()),
                ..Default::default()
            };
            node.status = ToolStatus::Rejected;
            assert_eq!(
                node.display_label(Some(&detail), &locale),
                locale.format(&messages::tool_rejected())
            );
        }
    }

    fn patch_fixture(
        output: serde_json::Value,
    ) -> (ActivityGroup, BTreeMap<(String, u64), ToolDetail>) {
        let mut group = ActivityGroup::new("patch-session".into(), Some(4));
        let tool = group.add_tool(1);
        tool.status = ToolStatus::Failure;
        tool.expanded = true;
        let tools = BTreeMap::from([(
            ("patch-session".into(), 1),
            ToolDetail {
                tool_name: "apply_patch".into(),
                arguments: Some(serde_json::json!({"patch": "*** Begin Patch\n*** Update File: 中文/main.rs\n@@\n-old\n+new\n*** End Patch"}).to_string()),
                output: Some(output.to_string()),
                is_error: true,
                approval: None,
                ..ToolDetail::default()
            },
        )]);
        (group, tools)
    }

    fn copy_detail(lines: &[ConversationLine]) -> String {
        let mut copied = String::new();
        for line in lines
            .iter()
            .filter(|line| line.position.field == 1 && line.copy.present)
        {
            if !copied.is_empty() && !line.copy.joined {
                copied.push('\n');
            }
            copied.push_str(&line.copy.text);
        }
        copied
    }

    #[test]
    fn patch_activity_summary_uses_actual_paths_and_pending_patch_targets() {
        let (_, tools) = patch_fixture(serde_json::json!({
            "operation": "apply_patch", "paths": ["中文/实际.rs", "tests/check.rs"]
        }));
        for (language, label) in [
            ("zh-Hans", "应用补丁"),
            ("zh-Hant", "套用修補"),
            ("en", "Apply patch"),
        ] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let detail = tools.values().next().unwrap();
            let (name, paths) = describe(detail, &locale);
            assert_eq!(name, label);
            assert_eq!(paths.as_deref(), Some("中文/实际.rs, tests/check.rs"));
            let pending = ToolDetail {
                output: None,
                ..detail.clone()
            };
            assert_eq!(
                describe(&pending, &locale).1.as_deref(),
                Some("中文/main.rs")
            );
        }
    }

    #[test]
    fn patch_activity_details_preserve_partial_diff_and_localized_scope_at_narrow_widths() {
        let diff = "--- a/中文/main.rs\n+++ b/中文/main.rs\n@@ -1 +1 @@\n-old\n+new\n";
        let output = serde_json::json!({
            "operation": "apply_patch", "status": "failed", "paths": ["中文/main.rs"],
            "exact": true, "diff": diff, "turn_diff": null, "turn_diff_exact": false,
            "truncated": true, "error": {"code": "Io", "message": "second file write failed"},
            "scope": {"session_id": "patch-session", "turn_id": 4}
        });
        let (group, tools) = patch_fixture(output.clone());
        for (language, current, unavailable) in [
            ("zh-Hans", "本次修改", "累计差异不可用"),
            ("zh-Hant", "本次變更", "累計差異無法使用"),
            ("en", "This edit", "Turn diff unavailable"),
        ] {
            let locale = LocaleSnapshot::new(language).unwrap();
            let wide = group.lines_localized(0, 240, &tools, None, false, &locale);
            let expected = copy_detail(&wide);
            assert!(expected.contains(current), "{expected}");
            assert!(expected.contains(unavailable), "{expected}");
            assert!(expected.contains(diff), "{expected}");
            assert!(expected.contains("second file write failed"));
            assert!(
                expected.contains(&output.to_string()),
                "raw result remains inspectable"
            );
            for width in [1, 4, 12, 36] {
                let lines = group.lines_localized(0, width, &tools, None, false, &locale);
                assert_eq!(copy_detail(&lines), expected, "{language}, width {width}");
            }
        }
    }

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
                        approval: None,
                        ..ToolDetail::default()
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
            phase: RunPhase::Request { compaction: false },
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
    fn running_tool_marker_is_static_and_does_not_schedule_animation() {
        assert_eq!(
            ToolStatus::Skipped.label(&LocaleSnapshot::new("zh-Hans").unwrap()),
            "未执行：已取消"
        );
        assert_eq!(
            ToolStatus::Unknown.label(&LocaleSnapshot::new("zh-Hans").unwrap()),
            "结果未知"
        );
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.segment = 1;
        group.add_tool(1).status = ToolStatus::Running;
        let activity = RunActivity {
            phase: RunPhase::Tools,
            ..RunActivity::default()
        };
        for line in group.lines(1, 80, &BTreeMap::new(), Some(&activity), false) {
            assert!(!group.has_animated_line(line.position, &activity, false));
        }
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
                for (index, line) in lines.iter().enumerate() {
                    assert_eq!(line.position.byte, offset);
                    offset += line.text.len();
                    let visible = ratatui::text::Line::from(line.spans.clone());
                    assert!(visible.width() <= usize::from(width));
                    if width >= 4 && index > 0 {
                        assert_eq!(line.spans[0].content, "  ");
                    }
                }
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
