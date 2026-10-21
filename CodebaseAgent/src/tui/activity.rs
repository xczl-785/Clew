//! Display-only activity state. Execution and persistence remain owned by Agent.
use super::{
    ConversationLine, ConversationPosition, MessagePresentation, ToolDetail, theme,
    wrap_conversation,
};
use codebase_agent::{ToolOutcome, TraceEvent};
use ratatui::{
    style::{Color, Modifier, Style},
    text::Span,
};
use std::collections::BTreeMap;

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
    fn label(self) -> &'static str {
        match self {
            Self::Queued => "等待执行",
            Self::Running | Self::Success => "",
            Self::Failure => "失败",
            Self::Rejected => "未执行：被拒绝",
            Self::Skipped => "未执行：已取消",
            Self::Aborted => "已停止等待：结果未确认",
            Self::Unknown => "结果未知",
        }
    }
    fn color(self) -> Color {
        match self {
            Self::Success => Color::Rgb(19, 161, 14),
            Self::Failure | Self::Rejected => theme::ERROR,
            Self::Skipped | Self::Aborted | Self::Unknown => theme::WARNING,
            Self::Queued | Self::Running => theme::MUTED,
        }
    }
}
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
    Checkpoint(String),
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
pub(super) struct ActivityItem {
    /// Stable across preview reconciliation and retries; never a vector index.
    pub id: usize,
    pub segment: usize,
    pub content: ActivityNode,
}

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
    pub fn lines(
        &self,
        entry: usize,
        width: u16,
        tools: &BTreeMap<(String, u64), ToolDetail>,
        activity: Option<&RunActivity>,
        preview_active: bool,
    ) -> Vec<ConversationLine> {
        let segment_empty = !self.nodes.iter().any(|node| node.segment == entry);
        if segment_empty && (self.outcome != GroupOutcome::Running || entry != self.segment) {
            return Vec::new();
        }
        let label = match self.outcome {
            GroupOutcome::Running if preview_active => "正在生成回答",
            GroupOutcome::Running => activity.map_or("准备处理", RunActivity::summary),
            GroupOutcome::Completed => "已完成",
            GroupOutcome::Failed => "本轮失败",
            GroupOutcome::Cancelled => "已取消",
            GroupOutcome::Interrupted => "已中断",
        };
        if segment_empty {
            return rows(entry, 0, 0, label, width, theme::MUTED);
        }
        let count = self
            .nodes
            .iter()
            .filter(|n| n.segment == entry && matches!(&n.content, ActivityNode::Tool(_)))
            .count();
        let issues = self.nodes.iter().any(|n| n.segment == entry && matches!(&n.content,ActivityNode::Tool(t) if !matches!(t.status,ToolStatus::Queued|ToolStatus::Running|ToolStatus::Success)));
        let checkpoint = self
            .nodes
            .iter()
            .any(|n| n.segment == entry && matches!(&n.content, ActivityNode::Checkpoint(_)));
        let title = format!(
            "{} 工作过程 · {} 次工具调用{}{}{}",
            if self.expanded { "▾" } else { "▸" },
            count,
            if self.expanded && self.outcome == GroupOutcome::Running {
                String::new()
            } else {
                format!(" · {label}")
            },
            if issues { " · 含异常调用" } else { "" },
            if checkpoint {
                " · 含上下文边界"
            } else {
                ""
            }
        );
        let mut lines = rows(
            entry,
            0,
            0,
            &title,
            width,
            if issues { theme::WARNING } else { theme::MUTED },
        );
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
                            "  未确认的过程内容",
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
                ActivityNode::Checkpoint(text) => {
                    lines.extend(rows(entry, part, 0, text, width, theme::MUTED))
                }
                ActivityNode::Tool(tool) => {
                    let detail = tools.get(&(self.session_id.clone(), tool.call_id));
                    let (name, argument) =
                        detail.map_or_else(|| (format!("调用 #{}", tool.call_id), None), describe);
                    let mut spans = vec![
                        Span::styled(
                            format!("  {} ", if tool.expanded { "▾" } else { "▸" }),
                            Style::default().fg(Color::Rgb(90, 96, 104)),
                        ),
                        Span::styled(
                            "● ",
                            Style::default().fg(if tool.status == ToolStatus::Failure {
                                Color::Rgb(197, 15, 31)
                            } else {
                                tool.status.color()
                            }),
                        ),
                        Span::styled(
                            name,
                            Style::default()
                                .fg(theme::TEXT)
                                .add_modifier(Modifier::BOLD),
                        ),
                    ];
                    if let Some(argument) = argument {
                        spans.push(Span::styled(
                            format!("  {argument}"),
                            Style::default().fg(theme::MUTED),
                        ));
                    }
                    if !tool.status.label().is_empty() {
                        spans.push(Span::styled(
                            format!(" · {}", tool.status.label()),
                            Style::default().fg(tool.status.color()),
                        ));
                    }
                    lines.extend(styled_rows(entry, part, 0, spans, width));
                    if tool.expanded
                        && let Some(detail) = detail
                    {
                        let content = format!(
                            "参数：{}\n结果：{}",
                            detail.arguments.as_deref().unwrap_or("未记录"),
                            detail.output.as_deref().unwrap_or("尚无结果")
                        );
                        lines.extend(rows(entry, part, 1, &content, width, theme::TEXT));
                    }
                }
            }
        }
        if self.outcome == GroupOutcome::Running
            && entry == self.segment
            && !preview_active
            && let Some(activity) = activity
            && (activity.executing.is_empty() || activity.cancellation_requested)
        {
            lines.extend(rows(
                entry,
                self.next_node_id + 1,
                0,
                activity.summary(),
                width,
                theme::MUTED,
            ));
        }
        lines
    }
}
fn describe(detail: &ToolDetail) -> (String, Option<String>) {
    let name = match detail.tool_name.as_str() {
        "read_file" => "读取文件",
        "search_text" => "搜索文本",
        "list_files" => "列出文件",
        "find_files" => "查找文件",
        "repository_info" => "仓库信息",
        name => name,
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
    let clean = spans
        .iter()
        .map(|span| span.content.as_ref())
        .collect::<String>();
    let mut byte = 0;
    let mut result = Vec::new();
    for line in clean.split('\n') {
        let mut offset = 0;
        for wrapped in wrap_conversation(line, width.max(1)) {
            let start = byte + offset;
            let end = start + wrapped.len();
            let mut span_start = 0;
            let mut row_spans = Vec::new();
            for span in &spans {
                let span_end = span_start + span.content.len();
                let from = start.max(span_start);
                let to = end.min(span_end);
                if from < to {
                    row_spans.push(Span::styled(clean[from..to].to_owned(), span.style));
                }
                span_start = span_end;
            }
            result.push(ConversationLine {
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
fn tool_dot_span(position: ConversationPosition, spans: &[Span<'_>]) -> Option<usize> {
    let mut byte = position.byte;
    for (index, span) in spans.iter().enumerate() {
        if byte == "  ▸ ".len() && span.content.starts_with('●') {
            return Some(index);
        }
        byte += span.content.len();
    }
    None
}
/// UI-only luminance; no text movement, hidden phase, or lifecycle mutation.
pub(super) fn breathing_color(elapsed: std::time::Duration) -> Color {
    let phase = elapsed.as_secs_f64() % 2.8 / 2.8;
    let amount = (1.0 - (phase * std::f64::consts::TAU).cos()) / 2.0;
    let level = (132.0 + amount * 84.0).round() as u8;
    Color::Rgb(level, level, level)
}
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
        (activity.thinking()
            && !preview_active
            && (self.nodes.is_empty() || (self.expanded && position.part == self.next_node_id + 1)))
            || (self.expanded
                && position.part > 0
                && matches!(self.nodes.iter().find(|node| node.id == position.part-1).map(|node| &node.content),Some(ActivityNode::Tool(tool)) if tool.status==ToolStatus::Running)
                && tool_dot_span(position, spans).is_some())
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
        let thinking = activity.thinking() && !preview_active;
        if thinking
            && (self.nodes.is_empty() || (self.expanded && position.part == self.next_node_id + 1))
        {
            for span in spans {
                span.style = span.style.fg(color);
            }
        } else if self.expanded
            && position.part > 0
            && let Some(ActivityNode::Tool(tool)) = self
                .nodes
                .iter()
                .find(|node| node.id == position.part - 1)
                .map(|node| &node.content)
            && tool.status == ToolStatus::Running
        {
            if let Some(index) = tool_dot_span(position, spans) {
                spans[index].style = spans[index].style.fg(color);
            }
        }
    }
}

#[derive(Default)]
pub(super) enum RunPhase {
    #[default]
    Idle,
    Processing(&'static str),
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

#[derive(Default)]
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
    pub(super) fn summary(&self) -> &'static str {
        if self.cancellation_requested && !self.terminal() {
            return "取消中";
        }
        match &self.phase {
            RunPhase::Idle => "就绪",
            RunPhase::Processing(text) => text,
            RunPhase::Request {
                compaction: true, ..
            } => "正在整理上下文",
            RunPhase::Request {
                compaction: false, ..
            } => "正在思考中",
            RunPhase::Retry {
                compaction: true, ..
            } => "整理上下文：等待重试",
            RunPhase::Retry { .. } => "等待重试",
            RunPhase::Tools if self.executing.is_empty() => "正在处理结果",
            RunPhase::Tools => "工具执行中",
            RunPhase::Completed => "已完成",
            RunPhase::Cancelled => "已取消",
            RunPhase::Failed => "本轮失败",
        }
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
            TraceEvent::TurnStarted => self.phase = RunPhase::Processing("运行中"),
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
            TraceEvent::ModelReturnedFinalAnswer => self.phase = RunPhase::Processing("提交回答中"),
            TraceEvent::CompactionSucceeded { .. } => self.phase = RunPhase::Processing("压缩完成"),
            TraceEvent::CompactionFailed { .. } => self.phase = RunPhase::Processing("压缩失败"),
            TraceEvent::ModelFailed { .. } => self.phase = RunPhase::Processing("请求失败"),
            TraceEvent::TurnCompleted => self.finish(RunPhase::Completed),
            TraceEvent::TurnCancelled => self.finish(RunPhase::Cancelled),
            TraceEvent::TurnFailed { .. } => self.finish(RunPhase::Failed),
            _ => {}
        }
    }

    pub(super) fn label(&self) -> String {
        if self.cancellation_requested && !self.terminal() {
            return "取消中 · 等待本轮收尾".to_owned();
        }
        match &self.phase {
            RunPhase::Idle => "就绪".to_owned(),
            RunPhase::Processing(text) => (*text).to_owned(),
            RunPhase::Request {
                compaction,
                attempt,
                waiting,
            } => format!(
                "{} · 第{attempt}次",
                match (*compaction, *waiting) {
                    (true, true) => "压缩等待",
                    (true, false) => "压缩中",
                    (false, true) => "等待模型",
                    (false, false) => "请求模型",
                }
            ),
            RunPhase::Retry {
                compaction,
                attempt,
                delay_millis,
            } => format!(
                "{} · 第{attempt}次 · 退避{delay_millis}ms",
                if *compaction {
                    "压缩重试等待"
                } else {
                    "重试等待"
                }
            ),
            RunPhase::Tools => format!("工具执行中 {}", self.executing.len()),
            RunPhase::Completed => "已完成".to_owned(),
            RunPhase::Cancelled => "已取消".to_owned(),
            RunPhase::Failed => "本轮失败".to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
        let summary = lines.iter().find(|l| l.position.part == 1).unwrap();
        assert!(summary.text.contains("查找文件  中文路径🦀"));
        assert!(!summary.text.contains("成功"));
        assert!(summary.spans.iter().any(|s| s.content == "查找文件"
            && s.style.fg == Some(theme::TEXT)
            && s.style.add_modifier.contains(Modifier::BOLD)));
        assert!(
            summary
                .spans
                .iter()
                .any(|s| s.content == "● " && s.style.fg == Some(Color::Rgb(19, 161, 14)))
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
                let text = line
                    .spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>();
                assert_eq!(text, line.text);
                assert!(summary.text.is_char_boundary(line.position.byte));
            }
        }
        group.set_expanded(false);
        assert!(
            group.lines(1, 80, &tools, Some(&activity), false)[0]
                .text
                .contains("正在思考中")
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
        assert_eq!(ToolStatus::Skipped.label(), "未执行：已取消");
        assert_eq!(ToolStatus::Unknown.label(), "结果未知");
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
