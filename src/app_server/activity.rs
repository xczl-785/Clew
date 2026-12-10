//! Display-only metadata. No trace payload or receipt becomes authority.
use clew::command_activity::{CommandActivity, CommandActivityState, CommandContinuation};
use clew::{ThreadDisplayEntry, ToolOutcome, TraceEvent};
use serde_json::{Value, json};

pub(super) fn command_activity(activity: &CommandActivity) -> Value {
    json!({
        "type":"command_activity", "thread":activity.thread_id, "session":activity.session_id,
        "turn":activity.origin_turn, "source_turn":activity.origin_turn, "source_step":activity.origin_step,
        "source_call_id":activity.origin_call, "process_id":activity.process_id, "state":activity.state,
        "exit_code":activity.exit_code,"stop_reason":activity.stop_reason,
        "resources_reclaimed":activity.resources_reclaimed,"continuation":activity.continuation,
    })
}

pub(super) fn enrich_trace(data: &mut Value, event: &TraceEvent) {
    match event {
        TraceEvent::ModelWaitThresholdReached { threshold_millis }
        | TraceEvent::CompactionWaitThresholdReached { threshold_millis } => {
            data["threshold_millis"] = json!(threshold_millis)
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
            data["failed_attempt"] = json!(failed_attempt);
            data["delay_millis"] = json!(delay_millis);
        }
        TraceEvent::ModelRetryStarted { attempt }
        | TraceEvent::CompactionRetryStarted { attempt } => data["attempt"] = json!(attempt),
        TraceEvent::ToolFinished { outcome, .. } => {
            data["outcome"] = json!(if *outcome == ToolOutcome::Success {
                "success"
            } else {
                "failure"
            })
        }
        _ => {}
    }
}

pub(crate) fn history_page(entries: &[ThreadDisplayEntry], from: usize, end: usize) -> Vec<Value> {
    let mut values = (from..end)
        .map(|i| crate::desktop_data::display(i, &entries[i]))
        .collect::<Vec<_>>();
    let commands: std::collections::HashMap<_, _> = entries
        .iter()
        .filter_map(|entry| {
            let ThreadDisplayEntry::CommandActivity(activity) = entry else {
                return None;
            };
            Some((
                (
                    activity.session_id.as_str(),
                    activity.origin_turn,
                    activity.origin_step,
                    activity.origin_call,
                ),
                activity,
            ))
        })
        .collect();
    // The display page may start mid-turn. A previously persisted scope is the
    // only authority for associating an answer's timing with its tool rows.
    let mut scope = entries[..from]
        .iter()
        .rev()
        .find_map(turn_boundary)
        .flatten();
    // Completion may fall just outside a page. Read its durable boundary, not
    // the next turn or an estimated wall clock. Only the last delivered answer.
    for (offset, value) in values.iter_mut().enumerate() {
        let i = from + offset;
        if let ThreadDisplayEntry::ToolCall(tool) = &entries[i]
            && tool.tool_name == "run_command"
            && let Some(step) = tool.step_id
            && let Some(found) =
                commands.get(&(tool.session_id.as_str(), tool.turn_id, step, tool.call_id))
        {
            let mut activity = (**found).clone();
            // This is read-only cold history, not a claim that this Session is alive.
            if !activity.resources_reclaimed {
                activity.state = CommandActivityState::Unknown;
                activity.continuation = CommandContinuation::Notify;
            }
            value["activity"]["command"] = command_activity(&activity);
        }
        if let Some(boundary) = turn_boundary(&entries[i]) {
            scope = boundary;
        }
        if matches!(entries[i], ThreadDisplayEntry::PeerThreadMessage(_))
            && let Some((session, turn)) = scope
        {
            value["turnKey"] = json!(json!([session, turn]).to_string());
        }
        if !matches!(
            entries[i],
            ThreadDisplayEntry::AssistantMessage {
                delivered: true,
                ..
            }
        ) {
            continue;
        }
        for following in &entries[i + 1..] {
            match following {
                ThreadDisplayEntry::TurnCompleted { elapsed_ms } => {
                    if let Some(ms) = elapsed_ms {
                        value["elapsedMs"] = json!(ms);
                        if let Some((session, turn)) = scope {
                            value["turnKey"] = json!(json!([session, turn]).to_string());
                        }
                    }
                    break;
                }
                ThreadDisplayEntry::AssistantMessage {
                    delivered: true, ..
                }
                | ThreadDisplayEntry::TurnStarted { .. }
                | ThreadDisplayEntry::SessionBoundary { .. }
                | ThreadDisplayEntry::TurnFailed { .. }
                | ThreadDisplayEntry::TurnCancelled
                | ThreadDisplayEntry::Interrupted => break,
                _ => {}
            }
        }
    }
    values
}

fn turn_boundary(entry: &ThreadDisplayEntry) -> Option<Option<(&str, u64)>> {
    match entry {
        ThreadDisplayEntry::TurnStarted {
            session_id,
            turn_id,
            ..
        } => Some(Some((session_id, *turn_id))),
        ThreadDisplayEntry::SessionBoundary { .. }
        | ThreadDisplayEntry::TurnCompleted { .. }
        | ThreadDisplayEntry::TurnFailed { .. }
        | ThreadDisplayEntry::TurnCancelled
        | ThreadDisplayEntry::Interrupted => Some(None),
        _ => None,
    }
}

/// Keep structured patch facts even when the separate raw output is clipped.
pub(crate) fn patch_details(tool: &str, output: &str) -> Option<Value> {
    if !matches!(tool, "apply_patch" | "get_turn_diff") {
        return None;
    }
    let value: Value = serde_json::from_str(output).ok()?;
    if value["operation"] != tool {
        return None;
    }
    let exact = value.get("exact")?.as_bool()?;
    let diff = value.get("diff")?;
    if !diff.is_null() && !diff.is_string() {
        return None;
    }
    let turn_exact = if tool == "apply_patch" {
        value.get("turn_diff_exact")?.as_bool()?
    } else {
        exact
    };
    let turn_diff = if tool == "apply_patch" {
        value.get("turn_diff")?
    } else {
        &Value::Null
    };
    if !turn_diff.is_null() && !turn_diff.is_string() {
        return None;
    }
    let paths = value["paths"]
        .as_array()
        .map(|ps| {
            ps.iter()
                .filter_map(Value::as_str)
                .take(256)
                .map(|p| crate::desktop_data::clip(p, 1024))
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let truncated = value["truncated"] == true
        || diff.as_str().is_some_and(|v| v.len() > 16384)
        || turn_diff.as_str().is_some_and(|v| v.len() > 16384)
        || value["paths"].as_array().is_some_and(|v| {
            v.len() > 256 || v.iter().any(|p| p.as_str().is_some_and(|p| p.len() > 1024))
        });
    Some(
        json!({"confirmed":true,"paths":paths,"diff":diff.as_str().map(|v|crate::desktop_data::clip(v,16384)),"exact":exact,"turnDiff":turn_diff.as_str().map(|v|crate::desktop_data::clip(v,16384)),"turnExact":turn_exact,"truncated":truncated}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn original_command_card_uses_the_correct_session_and_cold_retention_is_honest() {
        let mut tool = clew::ThreadToolCall {
            sequence: 1,
            session_id: "first".into(),
            turn_id: 1,
            step_id: Some(1),
            call_id: 1,
            tool_name: "run_command".into(),
            arguments: "{}".into(),
            output: Some(r#"{"status":"running","process_id":"command-1"}"#.into()),
            is_error: false,
            outcome_unknown: false,
            approval: None,
        };
        let fact = CommandActivity {
            thread_id: "thread".into(),
            session_id: "first".into(),
            origin_turn: 1,
            origin_step: 1,
            origin_call: 1,
            process_id: "command-1".into(),
            state: CommandActivityState::Exited,
            exit_code: Some(7),
            stop_reason: None,
            resources_reclaimed: true,
            continuation: CommandContinuation::Resume,
        };
        let mut rows = vec![
            ThreadDisplayEntry::ToolCall(tool.clone()),
            ThreadDisplayEntry::CommandActivity(fact.clone()),
        ];
        tool.session_id = "second".into();
        let mut other = fact;
        other.session_id = "second".into();
        other.exit_code = None;
        other.state = CommandActivityState::Running;
        other.resources_reclaimed = false;
        rows.extend([
            ThreadDisplayEntry::ToolCall(tool),
            ThreadDisplayEntry::CommandActivity(other),
        ]);
        let oldest = history_page(&rows, 0, 1);
        assert_eq!(oldest[0]["activity"]["command"]["session"], "first");
        assert_eq!(oldest[0]["activity"]["command"]["state"], "exited");
        assert_eq!(oldest[0]["activity"]["command"]["exit_code"], 7);
        let cold = history_page(&rows, 2, 3);
        assert_eq!(cold[0]["activity"]["command"]["session"], "second");
        assert_eq!(cold[0]["activity"]["command"]["state"], "unknown");
        assert_eq!(cold[0]["activity"]["command"]["continuation"], "notify");
        assert!(cold[0]["activity"]["command"]["exit_code"].is_null());
    }

    #[test]
    fn elapsed_is_only_recorded_success_last_answer_even_at_page_edge() {
        use ThreadDisplayEntry::*;
        let rows = vec![
            AssistantMessage {
                content: "first".into(),
                delivered: true,
            },
            AssistantMessage {
                content: "last".into(),
                delivered: true,
            },
            TurnCompleted {
                elapsed_ms: Some(123),
            },
        ];
        let page = history_page(&rows, 0, 2);
        assert!(page[0].get("elapsedMs").is_none());
        assert_eq!(page[1]["elapsedMs"], 123);
        assert!(page[1].get("turnKey").is_none());
        let rows = vec![
            AssistantMessage {
                content: "partial".into(),
                delivered: true,
            },
            TurnCancelled,
        ];
        assert!(history_page(&rows, 0, 1)[0].get("elapsedMs").is_none());
    }
    #[test]
    fn paged_completed_answer_receives_persisted_turn_scope_not_nearby_tool_scope() {
        use ThreadDisplayEntry::*;
        let rows = [
            TurnStarted {
                session_id: "actual-session".into(),
                turn_id: 9,
                task_kind: clew::TaskKind::Regular,
            },
            AssistantProcessMessage {
                session_id: "actual-session".into(),
                turn_id: 9,
                message_id: "progress".into(),
                content: "verified scope".into(),
            },
            AssistantMessage {
                content: "answer".into(),
                delivered: true,
            },
            TurnCompleted {
                elapsed_ms: Some(310),
            },
            AssistantMessage {
                content: "legacy answer without scope".into(),
                delivered: true,
            },
            TurnCompleted {
                elapsed_ms: Some(420),
            },
        ];
        let page = history_page(&rows, 2, 5);
        assert_eq!(page[0]["turnKey"], r#"["actual-session",9]"#);
        assert_eq!(page[0]["elapsedMs"], 310);
        assert!(page[2].get("turnKey").is_none());
        assert_eq!(page[2]["elapsedMs"], 420);
    }
    #[test]
    fn compaction_attempt_projection_carries_numbers_without_error_payloads() {
        for (event, expected) in [
            (
                TraceEvent::CompactionWaitThresholdReached {
                    threshold_millis: 30000,
                },
                json!({"threshold_millis":30000}),
            ),
            (
                TraceEvent::CompactionRetryScheduled {
                    failed_attempt: 1,
                    kind: clew::ModelErrorKind::Unavailable,
                    delay_millis: 1000,
                },
                json!({"failed_attempt":1,"delay_millis":1000}),
            ),
            (
                TraceEvent::CompactionRetryStarted { attempt: 2 },
                json!({"attempt":2}),
            ),
        ] {
            let mut data = json!({});
            enrich_trace(&mut data, &event);
            assert_eq!(data, expected);
        }
    }

    #[test]
    fn trace_projection_exposes_only_selected_numbers() {
        let mut value = json!({"type":"model_retry_scheduled"});
        enrich_trace(
            &mut value,
            &TraceEvent::ModelRetryScheduled {
                failed_attempt: 1,
                kind: clew::ModelErrorKind::Unavailable,
                delay_millis: 500,
            },
        );
        assert_eq!(
            value,
            json!({"type":"model_retry_scheduled","failed_attempt":1,"delay_millis":500})
        );
    }
}

#[cfg(test)]
mod display_tests {
    use super::*;
    #[test]
    fn saved_tools_preserve_receipts_unknown_status_and_bounded_structured_patches() {
        use clew::approvals::{ApprovalMode, ApprovalSource, Decision, Receipt};
        let mut receipt = Receipt::new(ApprovalMode::Ask, 4, Decision::Denied);
        receipt.source = ApprovalSource::User;
        let output=json!({"operation":"apply_patch","paths":["actual.md"],"diff":"x".repeat(17000),"exact":true,"turn_diff":null,"turn_diff_exact":false}).to_string();
        let tool = clew::ThreadToolCall {
            sequence: 1,
            session_id: "original".into(),
            turn_id: 2,
            step_id: Some(1),
            call_id: 1,
            tool_name: "apply_patch".into(),
            arguments: "{}".into(),
            output: Some(output),
            is_error: true,
            outcome_unknown: true,
            approval: Some(receipt),
        };
        let row = crate::desktop_data::display(0, &ThreadDisplayEntry::ToolCall(tool));
        assert_eq!(row["activity"]["state"], "unknown");
        assert_eq!(row["activity"]["approval"]["source"], "user");
        assert_eq!(row["activity"]["approval"]["start_admitted"], false);
        assert_eq!(row["patch"]["paths"], json!(["actual.md"]));
        assert_eq!(row["patch"]["truncated"], true);
        assert_eq!(row["patch"]["turnExact"], false);
        assert_eq!(row["turnKey"], r#"["original",2]"#);
        assert!(row["patch"]["diff"].as_str().unwrap().len() < 17100);
    }
    #[test]
    fn unknown_patch_shape_is_not_execution_evidence() {
        for output in [
            "raw",
            r#"{"operation":"apply_patch","future":true}"#,
            r#"{"operation":"get_turn_diff","diff":null}"#,
        ] {
            assert!(patch_details("apply_patch", output).is_none());
        }
        assert!(
            patch_details(
                "run_command",
                r#"{"operation":"run_command","exact":true,"diff":"+text"}"#
            )
            .is_none()
        );
    }
}
