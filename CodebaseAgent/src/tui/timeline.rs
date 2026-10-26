use super::{TimelineItem, ToolDetail, theme};
use codebase_agent::i18n::{LocaleSnapshot, Text, messages as m};
use codebase_agent::{
    CompactionFailureReason, HistoryOperation, ModelErrorKind, ToolOutcome, TraceEvent,
    TurnFailureKind,
};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use std::collections::BTreeMap;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub(super) fn tool_name(name: &str) -> Text {
    match name {
        "read_file" => m::tool_read_file().into(),
        "list_files" => m::tool_list_files().into(),
        "search_text" => m::tool_search_text().into(),
        "repository_info" => m::tool_repository_info().into(),
        other => other.into(),
    }
}
fn model_error(kind: ModelErrorKind) -> Text {
    match kind {
        ModelErrorKind::Authentication => m::timeline_error_auth(),
        ModelErrorKind::RateLimited => m::timeline_error_rate(),
        ModelErrorKind::RequestRejected => m::timeline_error_rejected(),
        ModelErrorKind::Unavailable => m::timeline_error_unavailable(),
        ModelErrorKind::InvalidResponse => m::timeline_error_invalid(),
        ModelErrorKind::DeadlineExceeded => m::timeline_error_deadline(),
    }
    .into()
}
pub(super) fn summarize(event: &TraceEvent) -> Text {
    match event {
        TraceEvent::TurnStarted => m::timeline_turn_start(),
        TraceEvent::ModelRequested { history_len } => {
            m::timeline_model_request(*history_len as u64)
        }
        TraceEvent::ModelWaitThresholdReached { threshold_millis } => {
            m::timeline_model_wait(*threshold_millis)
        }
        TraceEvent::ModelRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => m::timeline_model_retry(*failed_attempt as u64, *delay_millis, model_error(*kind)),
        TraceEvent::ModelRetryStarted { attempt } => m::timeline_model_restarting(*attempt as u64),
        TraceEvent::ModelReturnedToolCalls { count } => m::timeline_model_tools(*count as u64),
        TraceEvent::ModelReturnedFinalAnswer => m::timeline_model_final(),
        TraceEvent::ModelFailed { kind, .. } => m::timeline_model_failed(model_error(*kind)),
        TraceEvent::ContextTokensMeasured {
            tokens,
            input_capacity_tokens,
            threshold_tokens,
            source,
        } => m::timeline_context(
            *input_capacity_tokens as u64,
            match source {
                codebase_agent::ContextTokenSource::Estimated => m::timeline_source_estimate(),
                codebase_agent::ContextTokenSource::Hybrid => m::timeline_source_hybrid(),
            },
            *threshold_tokens as u64,
            *tokens as u64,
        ),
        TraceEvent::ContextLimitReached {
            limit_bytes,
            actual_bytes,
        } => m::timeline_byte_limit(*actual_bytes as u64, *limit_bytes as u64),
        TraceEvent::ContextTokenLimitReached {
            limit_tokens,
            actual_tokens,
        } => m::timeline_token_limit(*actual_tokens as u64, *limit_tokens as u64),
        TraceEvent::CompactionStarted {
            history_entries, ..
        } => m::timeline_compact_start(*history_entries as u64),
        TraceEvent::CompactionWaitThresholdReached { threshold_millis } => {
            m::timeline_compact_wait(*threshold_millis)
        }
        TraceEvent::CompactionRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => m::timeline_compact_retry(*failed_attempt as u64, *delay_millis, model_error(*kind)),
        TraceEvent::CompactionRetryStarted { attempt } => {
            m::timeline_compact_restarting(*attempt as u64)
        }
        TraceEvent::CompactionSucceeded {
            history_entries_before,
            history_entries_after,
            checkpoint_sequence,
            ..
        } => m::timeline_compact_done(
            *history_entries_after as u64,
            *history_entries_before as u64,
            *checkpoint_sequence,
        ),
        TraceEvent::CompactionFailed { reason, .. } => m::timeline_compact_failed(match reason {
            CompactionFailureReason::RequestFailed => m::timeline_compact_request(),
            CompactionFailureReason::RequestDeadlineExceeded => m::timeline_compact_deadline(),
            CompactionFailureReason::EmptyReplacement => m::timeline_compact_empty(),
            CompactionFailureReason::IneffectiveReplacement => m::timeline_compact_ineffective(),
            CompactionFailureReason::StillOverLimit => m::timeline_compact_limit(),
            CompactionFailureReason::StoreUnavailable => m::timeline_compact_store(),
            CompactionFailureReason::CheckpointPersistenceFailed => m::timeline_compact_save(),
        }),
        TraceEvent::CallIdAllocated { call_id, .. } => m::timeline_call_id(call_id.value()),
        TraceEvent::CallRecorded { call_id } => m::timeline_call_recorded(call_id.value()),
        TraceEvent::ToolQueued {
            call_id,
            batch_position,
            ..
        } => m::timeline_tool_queued(call_id.value(), *batch_position as u64),
        TraceEvent::ToolAdmitted {
            call_id,
            batch_in_flight,
        } => m::timeline_tool_admitted(call_id.value(), *batch_in_flight as u64),
        TraceEvent::ToolStarted {
            call_id,
            tool_name: name,
        } => m::timeline_tool_start(call_id.value(), tool_name(name)),
        TraceEvent::ToolFinished { call_id, outcome } => match outcome {
            ToolOutcome::Success => m::timeline_tool_success(call_id.value()),
            ToolOutcome::Failure => m::timeline_tool_error(call_id.value()),
        },
        TraceEvent::ToolSkipped { call_id } => m::timeline_tool_skipped(call_id.value()),
        TraceEvent::ToolAborted { call_id } => m::timeline_tool_aborted(call_id.value()),
        TraceEvent::ToolRejected { call_id } => m::timeline_tool_rejected(call_id.value()),
        TraceEvent::OutputRecorded { call_id } => m::timeline_output_recorded(call_id.value()),
        TraceEvent::HistoryRejected { operation, .. } => match operation {
            HistoryOperation::RecordCall => m::timeline_history_call(),
            HistoryOperation::RecordOutput => m::timeline_history_output(),
        },
        TraceEvent::TurnCompleted => m::timeline_turn_complete(),
        TraceEvent::SkillsLoaded { count } => m::skills_loaded(*count as u64),
        TraceEvent::TurnCancelled => m::timeline_turn_cancel(),
        TraceEvent::TurnFailed { kind } => m::timeline_turn_failed(match kind {
            TurnFailureKind::Model => m::timeline_failure_model(),
            TurnFailureKind::History => m::timeline_failure_history(),
            TurnFailureKind::Skills => m::skills_failure(),
            TurnFailureKind::ContextLimit => m::timeline_failure_context(),
            TurnFailureKind::Compaction => m::timeline_failure_compact(),
            TurnFailureKind::IneffectiveCompaction => m::timeline_failure_ineffective(),
            TurnFailureKind::ContextLimitAfterCompaction => m::timeline_failure_after(),
        }),
    }
    .into()
}
/// Severity follows event identity, never translated words.
pub(super) fn event_color(event: &TraceEvent) -> ratatui::style::Color {
    match event {
        TraceEvent::ModelFailed { .. }
        | TraceEvent::CompactionFailed { .. }
        | TraceEvent::TurnFailed { .. }
        | TraceEvent::HistoryRejected { .. }
        | TraceEvent::ToolRejected { .. }
        | TraceEvent::ContextLimitReached { .. }
        | TraceEvent::ContextTokenLimitReached { .. }
        | TraceEvent::ToolFinished {
            outcome: ToolOutcome::Failure,
            ..
        } => theme::ERROR,
        TraceEvent::TurnCancelled
        | TraceEvent::ToolAborted { .. }
        | TraceEvent::ToolSkipped { .. } => theme::WARNING,
        _ => theme::TEXT,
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

pub(super) fn display_localized(
    item: &TimelineItem,
    details: &BTreeMap<(String, u64), ToolDetail>,
    width: u16,
    locale: &LocaleSnapshot,
) -> Line<'static> {
    let mut body = locale.text(item.summary.as_ref().unwrap_or(&item.label));
    if let Some(detail) = item.call_id.as_ref().and_then(|key| details.get(key)) {
        if !detail.tool_name.is_empty() {
            let name = locale.text(&tool_name(&detail.tool_name));
            if !body.contains(&name) {
                body.push_str(" · ");
                body.push_str(&name);
            }
        }
    }
    Line::from(Span::styled(
        fit(&body, usize::from(width)),
        Style::default().fg(item.color),
    ))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn event_facts_render_in_each_locale_without_changing_severity() {
        let event = TraceEvent::ModelFailed {
            kind: ModelErrorKind::DeadlineExceeded,
            reason: None,
        };
        let message = summarize(&event);
        assert_eq!(
            LocaleSnapshot::new("zh-Hans").unwrap().text(&message),
            "模型失败 · 请求超时"
        );
        assert_eq!(
            LocaleSnapshot::new("en").unwrap().text(&message),
            "Model failed · Request timed out"
        );
        assert_eq!(event_color(&event), theme::ERROR);
        assert_eq!(event_color(&TraceEvent::TurnCancelled), theme::WARNING);
    }
    #[test]
    fn unicode_crop_respects_terminal_columns_and_one_row() {
        assert_eq!(fit("中文abcd", 5), "中文…");
        assert_eq!(fit("a\nb\tc", 5), "a b c");
        assert_eq!(fit("你好", 0), "");
        assert_eq!(fit("你好", 1), "…");
        assert_eq!(fit("e\u{301}界", 2), "e\u{301}…");
        for id in ["en", "zh-Hans", "zh-Hant"] {
            let locale = LocaleSnapshot::new(id).unwrap();
            let item = TimelineItem {
                label: "raw diagnostic".into(),
                summary: Some(m::timeline_live(m::timeline_tool_aborted(1)).into()),
                call_id: None,
                color: theme::WARNING,
            };
            for width in 0..80 {
                assert!(
                    display_localized(&item, &BTreeMap::new(), width, &locale).width()
                        <= usize::from(width)
                );
            }
        }
    }
}
