//! Keep whole-turn counters across compaction without retaining tool bodies or prompts.
use clew::{ObservationDeliveryError, RunObservation, RunObserver};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};

#[derive(Default, Clone)]
pub(super) struct Facts {
    pub calls: usize,
    pub outputs: usize,
    pub successes: usize,
    pub denied: usize,
    pub tool_names: BTreeSet<String>,
    pub process_ids: BTreeSet<String>,
    pub command_exits: Vec<i64>,
    pub command_helper_unavailable: bool,
    pub count_checks: Vec<bool>,
    pending_count_checks: BTreeMap<String, Vec<bool>>,
    pub reads: BTreeSet<(String, u64, u64)>,
    names: BTreeMap<u64, String>,
}
impl Facts {
    pub(super) fn command_output(&mut self, value: &Value) {
        self.command_helper_unavailable |=
            value["error"]["code"] == "RestrictedExecutionHelperUnavailable";
        let markers = ["stdout", "stderr"]
            .into_iter()
            .flat_map(|stream| value[stream].as_str().unwrap_or("").lines())
            .filter_map(|line| match line.trim() {
                "CLEW_EVAL_COUNT_CHECKS_V1=PASS" => Some(true),
                "CLEW_EVAL_COUNT_CHECKS_V1=FAIL" => Some(false),
                _ => None,
            })
            .collect::<Vec<_>>();
        let code = value["exit_code"].as_i64();
        let completed = if let Some(id) = value["process_id"].as_str() {
            self.process_ids.insert(id.into());
            self.pending_count_checks
                .entry(id.into())
                .or_default()
                .extend(markers);
            code.and_then(|_| self.pending_count_checks.remove(id))
        } else {
            code.map(|_| markers)
        };
        if let Some(code) = code {
            self.command_exits.push(code);
            if let Some(markers) = completed {
                // A compound command may run failure, repair, success; its final
                // test result must agree with the actual completed command exit.
                if markers.last().copied() == Some(code == 0) {
                    self.count_checks.extend(markers);
                }
            }
        }
    }
}
#[derive(Default, Clone)]
pub(super) struct Observe(pub Arc<Mutex<Facts>>);
impl RunObserver for Observe {
    fn observe(&mut self, event: &RunObservation) -> Result<(), ObservationDeliveryError> {
        let mut facts = self.0.lock().unwrap();
        match event {
            RunObservation::ToolInvocation {
                call_id, tool_name, ..
            } => {
                facts.calls += 1;
                facts.tool_names.insert(tool_name.clone());
                facts.names.insert(call_id.value(), tool_name.clone());
            }
            RunObservation::ToolOutput {
                call_id,
                content,
                is_error,
                ..
            } => {
                facts.outputs += 1;
                facts.successes +=
                    usize::from(super::report::successful_output(content, *is_error));
                let name = facts.names.remove(&call_id.value());
                if let Ok(value) = serde_json::from_str::<Value>(content) {
                    if value["error"]["code"] == "ApprovalRejected" {
                        facts.denied += 1;
                    }
                    if !*is_error
                        && name.as_deref() == Some("read_file")
                        && let (Some(path), Some(start), Some(end)) = (
                            value["path"].as_str(),
                            value["start_line"].as_u64(),
                            value["end_line"].as_u64(),
                        )
                    {
                        facts.reads.insert((path.into(), start, end));
                    }
                    if name.is_some_and(|name| {
                        matches!(
                            name.as_str(),
                            "run_command" | "wait_command" | "poll_command" | "stop_command"
                        )
                    }) {
                        facts.command_output(&value);
                    }
                }
            }
            RunObservation::CommandActivity { activity } if activity.resources_reclaimed => {
                if let Some(code) = activity.exit_code {
                    facts.command_output(
                        &json!({"process_id":activity.process_id,"exit_code":code}),
                    );
                }
            }
            _ => {}
        }
        Ok(())
    }
}
