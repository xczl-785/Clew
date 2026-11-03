//! Read-only relationship discovery and explicit rehydration of direct children.
use super::*;
use codebase_agent::subagent_catalog::{
    SubagentCatalog, SubagentCatalogEntry, SubagentRecordState,
};
use codebase_agent::subagents::SubagentInfo;

pub(super) enum ChildTarget {
    Live(SubagentInfo),
    Stored(SubagentCatalogEntry),
}

impl SubagentSession {
    pub(super) fn records(&self) -> Result<Vec<SubagentCatalogEntry>, ToolResult> {
        SubagentCatalog::new(&self.catalog)
            .list(&self.parent)
            .map_err(|_| failed("SubagentDiscoveryFailed"))
    }

    pub(super) fn resolve_child(
        &self,
        children: &Children,
        target: &str,
    ) -> Result<ChildTarget, ToolResult> {
        let live = children.list();
        if let Some(child) = live.iter().find(|child| child.thread_id == target) {
            return Ok(ChildTarget::Live(child.clone()));
        }
        let stored = self.records()?;
        if let Some(entry) = stored.iter().find(|entry| entry.thread_id == target) {
            return Ok(ChildTarget::Stored(entry.clone()));
        }
        let mut matches: Vec<_> = live
            .iter()
            .filter(|child| child.name == target)
            .cloned()
            .map(ChildTarget::Live)
            .collect();
        matches.extend(
            stored
                .into_iter()
                .filter(|entry| {
                    entry.name == target
                        && entry.state != SubagentRecordState::Closed
                        && !live.iter().any(|child| child.thread_id == entry.thread_id)
                })
                .map(ChildTarget::Stored),
        );
        match matches.len() {
            0 => Err(failed("UnknownSubagent")),
            1 => Ok(matches.pop().unwrap()),
            _ => Err(failed("AmbiguousSubagentUseId")),
        }
    }

    pub(super) fn list_with_history(&self, children: &Children) -> ToolResult {
        let live = children.list();
        let records = match self.records() {
            Ok(records) => records,
            Err(error) => return error,
        };
        let mut agents: Vec<_> = live
            .iter()
            .map(|child| {
                json!({
                    "agent_id":child.thread_id,"task_name":child.name,
                    "state":format!("{:?}",child.state),"loaded":true,
                    "last_notification_delivered":child.last_notification_delivered,
                })
            })
            .collect();
        for entry in records {
            if live.iter().any(|child| child.thread_id == entry.thread_id)
                || entry.state == SubagentRecordState::Closed
            {
                continue;
            }
            let (state, reason) = match &entry.state {
                SubagentRecordState::Restorable => ("Unloaded", None),
                SubagentRecordState::Legacy => ("Unavailable", Some("LegacyLifecycleUnknown")),
                SubagentRecordState::Unavailable(_) => {
                    ("Unavailable", Some("InvalidSubagentHistory"))
                }
                SubagentRecordState::Closed => unreachable!(),
            };
            agents.push(json!({"agent_id":entry.thread_id,"task_name":entry.name,
                "state":state,"loaded":false,"unavailable_reason":reason,
                "last_notification_delivered":null}));
        }
        ToolResult::success(json!({"agents":agents}).to_string())
    }

    pub(super) fn restore_child(
        &self,
        children: &mut Children,
        entry: SubagentCatalogEntry,
        settings: &AppConfig,
        accounts_root: std::path::PathBuf,
    ) -> Result<(String, Option<serde_json::Value>), ToolResult> {
        ensure_restorable(&entry)?;
        let saved = entry
            .model
            .ok_or_else(|| failed("InvalidSubagentHistory"))?;
        let configured = settings
            .resolve_model(Some(&saved.profile_name))
            .map_err(|_| failed("SubagentModelUnavailable"))?;
        if configured.service_id != saved.service_id
            || configured.model != saved.model
            || configured.access_settings().1 != saved.protocol
        {
            return Err(failed("SubagentModelChanged"));
        }
        // The child's effective policy may have come from a UI preference rather
        // than the base profile. Restore that frozen policy, never today's parent/default.
        let model = settings
            .resolve_model_with_reasoning(&saved.profile_name, &saved.reasoning)
            .map(|model| model.with_accounts_root(accounts_root))
            .and_then(|model| {
                ModelSnapshot::prepare(model).map_err(|text| {
                    codebase_agent::i18n::LocaleSnapshot::new("en")
                        .unwrap()
                        .text(&text)
                })
            })
            .map_err(|_| failed("SubagentModelUnavailable"))?;
        if model.saved_identity() != saved {
            return Err(failed("SubagentModelChanged"));
        }
        let identity = SessionIdentity::new(&entry.thread_id, crate::new_runtime_id("session"))
            .map_err(|_| failed("InvalidSubagentHistory"))?;
        let parent_inbox = self.inbox();
        let mut instruction_truncation = None;
        children
            .restore_with_inbox(entry.name, identity, |identity, inbox| {
                let child_identity = identity.clone();
                self.factory
                    .lock()
                    .unwrap()
                    .reopen_subagent(&self.catalog, &self.parent, identity, &model)
                    .map(|prepared| {
                        prepared.agent.map_tool_executor(|repository_tools| {
                            instruction_truncation =
                                instruction_truncation_metadata(&repository_tools);
                            ChildTools {
                                repository_tools,
                                identity: child_identity,
                                parent: self.parent.clone(),
                                parent_inbox,
                                inbox,
                            }
                        })
                    })
                    .map_err(|error| error.to_string())
            })
            .map_err(|error| {
                use codebase_agent::subagents::SubagentCreationError::*;
                failed(match error {
                    CapacityReached => "SubagentCapacityReached",
                    DuplicateIdentity | DuplicateName => "DuplicateSubagent",
                    _ => "SubagentRestoreFailed",
                })
            })?;
        Ok((entry.thread_id, instruction_truncation))
    }
}

pub(super) fn ensure_restorable(entry: &SubagentCatalogEntry) -> Result<(), ToolResult> {
    match entry.state {
        SubagentRecordState::Restorable => Ok(()),
        SubagentRecordState::Closed => Err(failed("SubagentClosed")),
        SubagentRecordState::Legacy => Err(failed("LegacyLifecycleUnknown")),
        SubagentRecordState::Unavailable(_) => Err(failed("InvalidSubagentHistory")),
    }
}
