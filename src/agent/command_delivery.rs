//! Agent single-writer side of the command activity handoff.
use super::*;
use crate::command_activity::{CommandActivity, CommandActivityHandle, CommandContinuation};
use std::collections::{BTreeMap, VecDeque};

#[derive(Default)]
pub(super) struct CommandDeliveries {
    admitted: BTreeMap<String, Admitted>,
    pending: VecDeque<CommandActivity>,
    stopped_through: u64,
}

#[derive(Default)]
struct Admitted {
    projected: Option<CommandActivity>,
    direct_delivery: bool,
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn command_session_id(&self) -> &str {
        self.identity.session_id.as_str()
    }

    pub fn command_activity_handle(&self) -> Option<CommandActivityHandle> {
        self.tool_executor.command_activity_handle()
    }

    pub fn reconcile_command_activity(&mut self) -> Result<(), TurnError> {
        if self.persistence_failed {
            return Err(TurnError::SessionUnavailableAfterPersistenceFailure);
        }
        let Some(handle) = self.command_activity_handle() else {
            return Ok(());
        };
        for mut activity in handle.snapshot(
            self.identity.thread_id.as_str(),
            self.identity.session_id.as_str(),
        ) {
            let id = &activity.process_id;
            if activity.origin_turn <= self.command_deliveries.stopped_through {
                activity.continuation = CommandContinuation::Notify;
            }
            let Some(admitted) = self.command_deliveries.admitted.get_mut(id) else {
                // Execution may win the race against its initial Call/Output.
                // Only the latter commits that a real continuation was exposed.
                continue;
            };
            if admitted.projected.as_ref() == Some(&activity) {
                continue;
            }
            if let Some(store) = self.thread_store.as_mut()
                && let Err(error) = store.append_command_activity(activity.clone())
            {
                if store.requires_recovery() {
                    self.persistence_failed = true;
                    return Err(TurnError::ThreadStore(error));
                }
                tracing::warn!(
                    event = "command_activity_not_saved",
                    ?error,
                    "command display update could not be saved; execution continues"
                );
            }
            admitted.projected = Some(activity.clone());
            let direct = admitted.direct_delivery;
            let terminal = activity.is_terminal();
            if terminal {
                if !direct && activity.origin_turn > self.command_deliveries.stopped_through {
                    self.command_deliveries.pending.push_back(activity.clone());
                }
                self.command_deliveries.admitted.remove(id);
                handle.forget_terminal(&activity);
            }
            self.observe_run(RunObservation::CommandActivity { activity });
        }
        Ok(())
    }

    pub(crate) fn has_pending_child_command_delivery(&self) -> bool {
        !self.command_deliveries.admitted.is_empty() || !self.command_deliveries.pending.is_empty()
    }

    pub fn has_command_followup(&self) -> bool {
        !self.persistence_failed
            && self.command_deliveries.pending.iter().any(|fact| {
                fact.continuation == CommandContinuation::Resume
                    && fact.origin_turn > self.command_deliveries.stopped_through
            })
    }

    pub async fn run_command_completion_turn(
        &mut self,
        cancellation: &TurnCancellation,
    ) -> Result<FinalAnswer, TurnError> {
        self.reconcile_command_activity()?;
        if !self.has_command_followup() {
            return Err(TurnError::Cancelled);
        }
        let result = self
            .run_regular_task(
                tasks::RegularTask::CommandCompletion,
                cancellation,
                &mut tasks::TurnExecutionReceipt::default(),
            )
            .await;
        if result.is_err() {
            self.fence_command_followups(self.next_turn_id.saturating_sub(1));
        }
        result
    }

    pub(super) fn fence_command_followups(&mut self, turn: u64) {
        self.command_deliveries.stopped_through = self.command_deliveries.stopped_through.max(turn);
        self.command_deliveries
            .pending
            .retain(|fact| fact.origin_turn > self.command_deliveries.stopped_through);
    }

    pub(super) fn command_tool_output_committed(&mut self, tool: &str, content: &str) {
        if !matches!(
            tool,
            "run_command" | "wait_command" | "poll_command" | "stop_command"
        ) {
            return;
        }
        let Ok(payload) = serde_json::from_str::<serde_json::Value>(content) else {
            return;
        };
        let Some(id) = payload["process_id"].as_str() else {
            return;
        };
        if tool == "stop_command" {
            for fact in self
                .command_deliveries
                .pending
                .iter_mut()
                .filter(|fact| fact.process_id == id)
            {
                fact.continuation = CommandContinuation::Notify;
            }
        }
        if tool == "run_command" && payload["status"] == "running" {
            self.command_deliveries
                .admitted
                .entry(id.into())
                .or_default();
        } else if payload["resources_reclaimed"] == true && payload["status"] == "completed" {
            if let Some(entry) = self.command_deliveries.admitted.get_mut(id) {
                entry.direct_delivery = true;
            }
            self.command_deliveries
                .pending
                .retain(|fact| fact.process_id != id);
        }
    }

    pub(super) async fn record_command_completions(
        &mut self,
        turn_id: TurnId,
    ) -> Result<bool, TurnError> {
        self.reconcile_command_activity()?;
        if self.command_deliveries.pending.is_empty() {
            return Ok(false);
        }
        // Make the structured model fact authoritative in the same journal used
        // for Call/Output. A writer failure does not acknowledge this batch.
        let commands: Vec<_> = self.command_deliveries.pending.iter().cloned().collect();
        self.persist_event(
            turn_id,
            None,
            ThreadEvent::CommandCompletions {
                commands: commands.clone(),
            },
        )
        .await?;
        self.history.append_command_completions(commands);
        self.command_deliveries.pending.clear();
        Ok(true)
    }
}
