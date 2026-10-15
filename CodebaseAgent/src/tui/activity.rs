//! Display-only activity state. Execution and persistence remain owned by Agent.
use super::{
    ConversationLine, ConversationPosition, MessagePresentation, ToolDetail, theme,
    wrap_conversation,
};
use codebase_agent::{ToolOutcome, TraceEvent};
use ratatui::{style::Style, text::Span};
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
    fn label(self) -> (&'static str, ratatui::style::Color) {
        match self {
            Self::Queued => ("○ 等待执行", theme::MUTED),
            Self::Running => ("◌ 执行中", theme::WARNING),
            Self::Success => ("● 成功", theme::SUCCESS),
            Self::Failure => ("● 失败", theme::ERROR),
            Self::Rejected => ("● 未执行：被拒绝", theme::ERROR),
            Self::Skipped => ("● 未执行：已取消", theme::WARNING),
            Self::Aborted => ("● 已停止等待：结果未确认", theme::WARNING),
            Self::Unknown => ("● 结果未知", theme::WARNING),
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
    Tool(ToolNode),
    Checkpoint(String),
}
pub(super) struct ActivityGroup {
    pub session_id: String,
    pub turn_id: Option<u64>,
    pub nodes: Vec<ActivityNode>,
    pub expanded: bool,
    pub manual: bool,
    pub outcome: GroupOutcome,
}
impl ActivityGroup {
    pub fn new(session_id: String, turn_id: Option<u64>) -> Self {
        Self {
            session_id,
            turn_id,
            nodes: Vec::new(),
            expanded: true,
            manual: false,
            outcome: GroupOutcome::Running,
        }
    }
    pub fn add_tool(&mut self, call_id: u64) -> &mut ToolNode {
        let index = self
            .nodes
            .iter()
            .position(|node| matches!(node, ActivityNode::Tool(tool) if tool.call_id == call_id))
            .unwrap_or_else(|| {
                self.nodes.push(ActivityNode::Tool(ToolNode::new(call_id)));
                self.nodes.len() - 1
            });
        match &mut self.nodes[index] {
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
            if let ActivityNode::Tool(tool) = node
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
        if self.nodes.is_empty() && self.outcome != GroupOutcome::Running {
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
        if self.nodes.is_empty() {
            return rows(entry, 0, 0, label, width, theme::MUTED);
        }
        let count = self
            .nodes
            .iter()
            .filter(|n| matches!(n, ActivityNode::Tool(_)))
            .count();
        let issues = self.nodes.iter().any(|n| matches!(n,ActivityNode::Tool(t) if !matches!(t.status,ToolStatus::Queued|ToolStatus::Running|ToolStatus::Success)));
        let checkpoint = self
            .nodes
            .iter()
            .any(|n| matches!(n, ActivityNode::Checkpoint(_)));
        let title = format!(
            "{} 工作过程 · {} 次工具调用 · {}{}{}",
            if self.expanded { "▾" } else { "▸" },
            count,
            label,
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
        for (index, node) in self.nodes.iter().enumerate() {
            let part = index + 1;
            match node {
                ActivityNode::Checkpoint(text) => {
                    lines.extend(rows(entry, part, 0, text, width, theme::MUTED))
                }
                ActivityNode::Tool(tool) => {
                    let detail = tools.get(&(self.session_id.clone(), tool.call_id));
                    let name = detail.map_or_else(|| format!("调用 #{}", tool.call_id), describe);
                    let (status, color) = tool.status.label();
                    lines.extend(rows(
                        entry,
                        part,
                        0,
                        &format!(
                            "  {} {status} · {name}",
                            if tool.expanded { "▾" } else { "▸" }
                        ),
                        width,
                        color,
                    ));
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
            && !preview_active
            && let Some(activity) = activity
            && (!matches!(activity.phase, RunPhase::Tools)
                || activity.executing.is_empty()
                || activity.cancellation_requested)
        {
            lines.extend(rows(
                entry,
                self.nodes.len() + 1,
                0,
                activity.summary(),
                width,
                theme::MUTED,
            ));
        }
        lines
    }
}
fn describe(detail: &ToolDetail) -> String {
    let name = match detail.tool_name.as_str() {
        "read_file" => "读取文件",
        "search_text" => "搜索文本",
        "list_files" => "列出文件",
        "repository_info" => "仓库信息",
        name => name,
    };
    let argument = detail
        .arguments
        .as_deref()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(s).ok())
        .and_then(|v| {
            v.get(if detail.tool_name == "search_text" {
                "query"
            } else {
                "path"
            })
            .and_then(|v| v.as_str())
            .map(str::to_owned)
        });
    match argument {
        Some(value) => format!("{name} · {value}"),
        None => name.to_owned(),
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
    // Source offsets are scoped to each stable node, independent of preceding node expansion.
    let clean: String = text
        .chars()
        .filter(|c| *c == '\n' || *c == '\t' || !c.is_control())
        .collect();
    let mut byte = 0;
    let mut result = Vec::new();
    for line in clean.split('\n') {
        let mut offset = 0;
        for wrapped in wrap_conversation(line, width.max(1)) {
            result.push(ConversationLine {
                text: wrapped.clone(),
                position: ConversationPosition {
                    entry,
                    part,
                    field,
                    byte: byte + offset,
                },
                presentation: MessagePresentation::Plain,
                spans: vec![Span::styled(wrapped.clone(), Style::default().fg(color))],
            });
            offset += wrapped.len();
        }
        byte += line.len() + 1;
    }
    result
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
    fn automatic_close_respects_manual_choice_and_reading() {
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.finish(GroupOutcome::Completed, false);
        assert!(!group.expanded);
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.set_expanded(true);
        group.finish(GroupOutcome::Completed, false);
        assert!(group.expanded);
        let mut group = ActivityGroup::new("s".into(), Some(1));
        group.finish(GroupOutcome::Completed, true);
        assert!(group.expanded);
        group.set_expanded(false);
        group.finish(GroupOutcome::Failed, false);
        assert!(!group.expanded);
    }
}
