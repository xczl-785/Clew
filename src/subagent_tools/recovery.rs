//! Read-only relationship discovery and explicit rehydration of direct children.
use super::*;
use clew::subagent_catalog::{SubagentCatalog, SubagentCatalogEntry, SubagentRecordState};
use clew::subagents::SubagentInfo;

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

    pub(super) async fn list_with_history(&self) -> ToolResult {
        // Observe storage without holding the live registry. Take loaded and
        // same-group delivery facts in one snapshot after that I/O.
        let catalog = SubagentCatalog::new(&self.catalog);
        let parent = self.parent.clone();
        let records = match tokio::task::spawn_blocking(move || catalog.list(&parent)).await {
            Ok(Ok(records)) => records,
            _ => return failed("SubagentDiscoveryFailed"),
        };
        let (live, unloaded) = {
            let children = self.children.lock().await;
            let unloaded = records
                .iter()
                .filter_map(|record| {
                    children
                        .unloaded_notification(&record.thread_id)
                        .map(|delivered| (record.thread_id.as_str(), delivered))
                })
                .collect::<std::collections::BTreeMap<_, _>>();
            (children.list(), unloaded)
        };
        let agents = view::merge_children(&live, &records, &Default::default())
            .into_iter()
            .filter(|entry| entry.child.state != view::ChildViewState::Closed)
            .map(|entry| {
                let mut value = json!({
                    "agent_id":entry.child.id, "task_name":entry.child.name,
                    "state":format!("{:?}",entry.child.state), "loaded":entry.loaded,
                    "last_notification_delivered":entry.last_notification_delivered
                        .or_else(|| unloaded.get(entry.child.id.as_str()).copied()),
                });
                if !entry.loaded {
                    value["unavailable_reason"] = json!(entry.unavailable_reason);
                }
                value
            })
            .collect::<Vec<_>>();
        ToolResult::success(json!({"agents":agents}).to_string())
    }

    pub(super) async fn restore_child(
        &self,
        children: &mut Children,
        entry: SubagentCatalogEntry,
        settings: &AppConfig,
        accounts_root: std::path::PathBuf,
        cancellation: &TurnCancellation,
    ) -> Result<(String, Option<serde_json::Value>, Option<String>), ToolResult> {
        ensure_restorable(&entry)?;
        let saved = entry
            .model
            .ok_or_else(|| failed("InvalidSubagentHistory"))?;
        let model = crate::model_runtime::resolve_thread_working_model(settings, None, &saved)
            .map(|model| {
                self.factory
                    .lock()
                    .unwrap()
                    .bind_model_source(model.with_accounts_root(accounts_root))
            })
            .and_then(ModelSnapshot::prepare)
            .map_err(|_| model_reselection_required())?;
        let identity = SessionIdentity::new(&entry.thread_id, crate::new_runtime_id("session"))
            .map_err(|_| failed("InvalidSubagentHistory"))?;
        let parent_inbox = self.inbox();
        let mut instruction_truncation = None;
        let mut session_notice = None;
        let mut initial_task = None;
        let mut incompatible_history = false;
        children.make_room_for_child_turn().await.map_err(|error| {
            use clew::subagents::SubagentCreationError::*;
            failed(match error {
                CapacityReached => "SubagentCapacityReached",
                ResidentsPinned => "SubagentResidentsPinned",
                _ => "SubagentRestoreFailed",
            })
        })?;
        if cancellation.is_cancelled() {
            return Err(failed("ToolCancelled"));
        }
        if self.closed.load(Ordering::SeqCst) {
            return Err(failed("SubagentSessionClosed"));
        }
        children
            .restore_with_inbox(entry.name, identity, |identity, inbox| {
                let child_identity = identity.clone();
                self.factory
                    .lock()
                    .unwrap()
                    .reopen_subagent(&self.catalog, &self.parent, identity, &model)
                    .map(|prepared| {
                        session_notice = prepared
                            .instruction_notice
                            .as_ref()
                            .map(|text| clew::i18n::LocaleSnapshot::new("en").unwrap().text(text));
                        initial_task = prepared
                            .agent
                            .restored_session_view()
                            .conversation
                            .into_iter()
                            .find_map(|entry| {
                                if let clew::RestoredConversationEntry::UserMessage(content) = entry
                                {
                                    Some(content)
                                } else {
                                    None
                                }
                            });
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
                    .map_err(|error| {
                        incompatible_history = matches!(
                            error,
                            crate::model_runtime::SessionPreparationError::History(_)
                        );
                        error.to_string()
                    })
            })
            .map_err(|error| {
                if incompatible_history {
                    return model_reselection_required();
                }
                use clew::subagents::SubagentCreationError::*;
                failed(match error {
                    CapacityReached => "SubagentCapacityReached",
                    DuplicateIdentity | DuplicateName => "DuplicateSubagent",
                    _ => "SubagentRestoreFailed",
                })
            })?;
        {
            let mut details = self.view_details.lock().unwrap();
            let detail = details.entry(entry.thread_id.clone()).or_default();
            detail.task = initial_task;
            detail.task_inspected = true;
            detail.clear_diagnostic();
        }
        Ok((entry.thread_id, instruction_truncation, session_notice))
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

fn model_reselection_required() -> ToolResult {
    ToolResult::failure(json!({"error": {
        "code": "SubagentModelUnavailable",
        "message": "The saved child history remains available for read-only inspection. Restore its profile or select a compatible model before resuming; no history was changed."
    }}).to_string())
}
