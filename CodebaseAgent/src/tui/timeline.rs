use std::collections::BTreeMap;

use codebase_agent::{
    CompactionFailureReason, HistoryOperation, ModelErrorKind, ToolOutcome, TraceEvent,
    TurnFailureKind,
};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use super::{TimelineItem, ToolDetail, theme};

fn tool_name(name: &str) -> &str {
    match name {
        "read_file" => "读取文件",
        "list_files" => "列出文件",
        "search_text" => "搜索文本",
        "repository_info" => "仓库信息",
        other => other,
    }
}

fn model_error(kind: ModelErrorKind) -> &'static str {
    match kind {
        ModelErrorKind::Authentication => "认证失败",
        ModelErrorKind::RateLimited => "请求限流",
        ModelErrorKind::RequestRejected => "请求被拒绝",
        ModelErrorKind::Unavailable => "服务不可用",
        ModelErrorKind::InvalidResponse => "响应无效",
        ModelErrorKind::DeadlineExceeded => "请求超时",
    }
}

/// Presentation only: each observation remains a separate timeline item.
pub(super) fn summarize(event: &TraceEvent) -> String {
    match event {
        TraceEvent::TurnStarted => "开始处理问题".into(),
        TraceEvent::ModelRequested { history_len } => format!("请求模型 · 历史 {history_len} 条"),
        TraceEvent::ModelWaitThresholdReached { threshold_millis } => {
            format!("模型仍在处理 · 已达 {threshold_millis} ms")
        }
        TraceEvent::ModelRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => format!(
            "模型请求失败 · {} · 第 {failed_attempt} 次 · {delay_millis} ms 后重试",
            model_error(*kind)
        ),
        TraceEvent::ModelRetryStarted { attempt } => format!("开始模型重试 · 第 {attempt} 次"),
        TraceEvent::ModelReturnedToolCalls { count } => format!("模型请求 {count} 个工具调用"),
        TraceEvent::ModelReturnedFinalAnswer => "模型已返回回答".into(),
        TraceEvent::ModelFailed { kind, .. } => format!("模型失败 · {}", model_error(*kind)),
        TraceEvent::ContextTokensMeasured {
            tokens,
            input_capacity_tokens,
            threshold_tokens,
            source,
        } => format!(
            "上下文 {tokens}/{input_capacity_tokens} tokens · 压缩阈值 {threshold_tokens} · {}",
            match source {
                codebase_agent::ContextTokenSource::Estimated => "估算",
                codebase_agent::ContextTokenSource::Hybrid => "混合计量",
            }
        ),
        TraceEvent::ContextLimitReached {
            limit_bytes,
            actual_bytes,
        } => format!("上下文超限 · {actual_bytes}/{limit_bytes} bytes"),
        TraceEvent::ContextTokenLimitReached {
            limit_tokens,
            actual_tokens,
        } => format!("上下文超限 · {actual_tokens}/{limit_tokens} tokens"),
        TraceEvent::CompactionStarted {
            history_entries, ..
        } => format!("开始压缩上下文 · 历史 {history_entries} 条"),
        TraceEvent::CompactionWaitThresholdReached { threshold_millis } => {
            format!("上下文仍在压缩 · 已达 {threshold_millis} ms")
        }
        TraceEvent::CompactionRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => format!(
            "压缩请求失败 · {} · 第 {failed_attempt} 次 · {delay_millis} ms 后重试",
            model_error(*kind)
        ),
        TraceEvent::CompactionRetryStarted { attempt } => format!("开始压缩重试 · 第 {attempt} 次"),
        TraceEvent::CompactionSucceeded {
            history_entries_before,
            history_entries_after,
            checkpoint_sequence,
            ..
        } => format!(
            "压缩成功 · 历史 {history_entries_before}→{history_entries_after} 条 · checkpoint #{checkpoint_sequence}"
        ),
        TraceEvent::CompactionFailed { reason, .. } => format!(
            "压缩失败 · {}",
            match reason {
                CompactionFailureReason::RequestFailed => "模型请求失败",
                CompactionFailureReason::RequestDeadlineExceeded => "请求超时",
                CompactionFailureReason::EmptyReplacement => "摘要为空",
                CompactionFailureReason::IneffectiveReplacement => "压缩无效",
                CompactionFailureReason::StillOverLimit => "压缩后仍超限",
                CompactionFailureReason::StoreUnavailable => "存储不可用",
                CompactionFailureReason::CheckpointPersistenceFailed => "checkpoint 保存失败",
            }
        ),
        TraceEvent::CallIdAllocated { call_id, .. } => {
            format!("分配调用编号 · #{}", call_id.value())
        }
        TraceEvent::CallRecorded { call_id } => format!("调用已记录 · #{}", call_id.value()),
        TraceEvent::ToolQueued {
            call_id,
            batch_position,
            ..
        } => format!(
            "工具已入队 · #{} · 批次位置 {batch_position}",
            call_id.value()
        ),
        TraceEvent::ToolAdmitted {
            call_id,
            batch_in_flight,
        } => format!(
            "工具已接纳 · #{} · 批次在途 {batch_in_flight}",
            call_id.value()
        ),
        TraceEvent::ToolStarted {
            call_id,
            tool_name: name,
        } => format!("工具开始 · #{} · {}", call_id.value(), tool_name(name)),
        TraceEvent::ToolFinished { call_id, outcome } => format!(
            "{} · #{}",
            match outcome {
                ToolOutcome::Success => "工具执行成功",
                ToolOutcome::Failure => "工具错误",
            },
            call_id.value()
        ),
        TraceEvent::ToolSkipped { call_id } => format!("取消：工具未启动 · #{}", call_id.value()),
        TraceEvent::ToolAborted { call_id } => {
            format!("结果未确认 · #{} · 已停止等待工具结果", call_id.value())
        }
        TraceEvent::ToolRejected { call_id } => {
            format!("工具被拒绝 · #{} · 执行资源不可用", call_id.value())
        }
        TraceEvent::OutputRecorded { call_id } => format!("结果已记录 · #{}", call_id.value()),
        TraceEvent::HistoryRejected { operation, .. } => format!(
            "历史记录被拒绝 · {}",
            match operation {
                HistoryOperation::RecordCall => "记录调用",
                HistoryOperation::RecordOutput => "记录结果",
            }
        ),
        TraceEvent::TurnCompleted => "问题处理完成".into(),
        TraceEvent::TurnCancelled => "问题处理已取消".into(),
        TraceEvent::TurnFailed { kind } => format!(
            "问题处理失败 · {}",
            match kind {
                TurnFailureKind::Model => "模型失败",
                TurnFailureKind::History => "历史一致性错误",
                TurnFailureKind::ContextLimit => "上下文超限",
                TurnFailureKind::Compaction => "上下文压缩失败",
                TurnFailureKind::IneffectiveCompaction => "上下文压缩无效",
                TurnFailureKind::ContextLimitAfterCompaction => "压缩后上下文仍超限",
            }
        ),
    }
}

/// Crop by terminal columns; control characters never create extra rows.
fn fit(text: &str, width: usize) -> String {
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    if UnicodeWidthStr::width(text.as_str()) <= width {
        return text;
    }
    if width == 0 {
        return String::new();
    }
    let mut result = String::new();
    let mut columns = 0;
    for ch in text.chars() {
        let next = UnicodeWidthChar::width(ch).unwrap_or(0);
        if columns + next > width - 1 {
            break;
        }
        result.push(ch);
        columns += next;
    }
    result.push('…');
    result
}

pub(super) fn display(
    item: &TimelineItem,
    details: &BTreeMap<(String, u64), ToolDetail>,
    width: u16,
) -> Line<'static> {
    let text = item.summary.as_deref().unwrap_or(&item.label);
    let mut body = text.to_owned();
    if let Some(detail) = item.call_id.as_ref().and_then(|key| details.get(key)) {
        if item.summary.is_some() && tool_name(&detail.tool_name) != detail.tool_name {
            body = body.replace(&detail.tool_name, tool_name(&detail.tool_name));
        }
        // This flag describes the Output only, never an earlier queue/start event.
        if body.contains("结果已记录") && detail.is_error {
            body = body.replace("结果已记录", "工具错误：结果已记录");
        }
        if !detail.tool_name.is_empty() && !body.contains(tool_name(&detail.tool_name)) {
            body.push_str(" · ");
            body.push_str(tool_name(&detail.tool_name));
        }
        if item.summary.is_some() && !detail.tool_name.is_empty() {
            let name = tool_name(&detail.tool_name);
            let mut fields = body.split(" · ").collect::<Vec<_>>();
            if let Some(index) = fields.iter().position(|field| *field == name) {
                let name = fields.remove(index);
                let target = fields
                    .iter()
                    .position(|field| field.starts_with('#'))
                    .map_or(2.min(fields.len()), |index| index + 1);
                fields.insert(target, name);
                body = fields.join(" · ");
            }
        }
    }
    let (source, body) = ["实时", "历史", "恢复"]
        .into_iter()
        .find_map(|source| {
            body.strip_prefix(source)
                .map(|tail| (source, tail.trim_start_matches([' ', '·']).to_owned()))
        })
        .unwrap_or(("", body));
    let color = if item.summary.is_none() {
        theme::TEXT
    } else if body.contains("未知") || body.contains("未确认") || body.contains("未记录结果")
    {
        theme::WARNING
    } else if body.contains("失败")
        || body.contains("错误")
        || body.contains("拒绝")
        || body.contains("超限")
    {
        theme::ERROR
    } else if body.contains("取消") || body.contains("中断") || body.contains("中止") {
        theme::WARNING
    } else {
        theme::TEXT
    };
    let prefix = if source.is_empty() {
        String::new()
    } else {
        format!("{source} · ")
    };
    let available = usize::from(width);
    let prefix = fit(&prefix, available);
    let body_width = available.saturating_sub(UnicodeWidthStr::width(prefix.as_str()));
    Line::from(vec![
        Span::styled(prefix, Style::default().fg(theme::MUTED)),
        Span::styled(fit(&body, body_width), Style::default().fg(color)),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(summary: &str) -> TimelineItem {
        TimelineItem {
            label: "full diagnostic".into(),
            summary: Some(summary.into()),
            call_id: None,
        }
    }

    #[test]
    fn model_failure_and_cancellation_are_distinct_facts() {
        assert_eq!(
            summarize(&TraceEvent::ModelFailed {
                kind: ModelErrorKind::DeadlineExceeded,
                reason: None
            }),
            "模型失败 · 请求超时"
        );
        assert_eq!(summarize(&TraceEvent::TurnCancelled), "问题处理已取消");
        assert_eq!(
            summarize(&TraceEvent::ModelRetryStarted { attempt: 2 }),
            "开始模型重试 · 第 2 次"
        );
        assert_eq!(tool_name("read_file"), "读取文件");
    }

    #[test]
    fn unicode_crop_respects_terminal_columns_and_one_row() {
        assert_eq!(fit("中文abcd", 5), "中文…");
        assert_eq!(fit("a\nb\tc", 5), "a b c");
        assert_eq!(fit("你好", 0), "");
        assert_eq!(fit("你好", 1), "…");
        assert_eq!(fit("e\u{301}界", 2), "e\u{301}…");
        for width in 0..30 {
            assert!(
                display(
                    &item("实时 · 结果未确认 · 超长工具名称和详细作用域"),
                    &BTreeMap::new(),
                    width
                )
                .width()
                    <= usize::from(width)
            );
        }
    }

    #[test]
    fn narrow_rows_keep_source_and_uncertain_result_before_tool_name() {
        let row = display(
            &item("恢复 · 结果未知 · #3 · 很长的工具名称"),
            &BTreeMap::new(),
            20,
        );
        assert!(row.to_string().starts_with("恢复 · 结果未知"));
        assert_eq!(row.spans[1].style.fg, Some(theme::WARNING));
        for source in ["实时", "历史", "恢复"] {
            assert!(
                display(
                    &item(&format!("{source} · 工具错误 · #1")),
                    &BTreeMap::new(),
                    20
                )
                .to_string()
                .starts_with(source)
            );
        }
    }

    #[test]
    fn output_error_does_not_rewrite_prior_start_event() {
        let key = ("session".into(), 1);
        let details = BTreeMap::from([(
            key.clone(),
            ToolDetail {
                tool_name: "read_file".into(),
                is_error: true,
                ..ToolDetail::default()
            },
        )]);
        let mut event = item("实时 · 结果已记录 · #1");
        event.call_id = Some(key);
        let row = display(&event, &details, 60);
        assert!(row.to_string().contains("工具错误：结果已记录"));
        assert!(row.to_string().contains("读取文件"));
        assert_eq!(row.spans[1].style.fg, Some(theme::ERROR));
        event.summary = Some("实时 · 工具开始 · #1".into());
        assert!(
            !display(&event, &details, 60)
                .to_string()
                .contains("工具错误")
        );
    }
}
