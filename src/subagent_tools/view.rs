//! Parent-bound display access. This facade cannot restore or control a child.
use super::*;
use clew::subagent_catalog::SubagentCatalogEntry;
use clew::subagents::{SubagentInfo, SubagentState};
use clew::{JsonlThreadStore, ThreadDisplaySnapshot};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChildViewState {
    Creating,
    Running,
    Idle,
    Failed,
    Closing,
    Unloaded,
    Unavailable,
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ChildViewEntry {
    pub id: String,
    pub name: String,
    pub state: ChildViewState,
    pub task: Option<String>,
    pub model: Option<String>,
    pub reason: Option<String>,
}

#[derive(Clone, Debug)]
pub(crate) struct ChildViewSnapshot {
    pub child: ChildViewEntry,
    pub history: ThreadDisplaySnapshot,
}

#[derive(Clone)]
pub(crate) struct CollaborationView {
    session: Arc<SubagentSession>,
    #[cfg(test)]
    read_pauses: Arc<tokio::sync::Mutex<std::collections::VecDeque<ReadPause>>>,
}

#[cfg(test)]
struct ReadPause {
    entered: tokio::sync::oneshot::Sender<()>,
    release: tokio::sync::oneshot::Receiver<()>,
}

#[derive(Clone)]
struct ReadSource {
    resident: bool,
    handle: Option<clew::ThreadReadHandle>,
}
impl ReadSource {
    fn same_writer(&self, other: &Self) -> bool {
        self.resident == other.resident
            && match (&self.handle, &other.handle) {
                (Some(left), Some(right)) => left.same_writer(right),
                (None, None) => true,
                _ => false,
            }
    }
}

#[derive(Default, Clone)]
pub(super) struct ChildDetails {
    pub task: Option<String>,
    pub task_inspected: bool,
    reason: Option<String>,
}
impl ChildDetails {
    pub(super) fn clear_diagnostic(&mut self) {
        self.reason = None;
    }
}

/// Both the tool protocol and UI consume this merge; neither reparses the other's JSON.
pub(super) struct ListedChild {
    pub child: ChildViewEntry,
    pub loaded: bool,
    pub last_notification_delivered: Option<bool>,
    pub unavailable_reason: Option<&'static str>,
}

pub(super) fn merge_children(
    live: &[SubagentInfo],
    records: &[SubagentCatalogEntry],
    details: &BTreeMap<String, ChildDetails>,
) -> Vec<ListedChild> {
    let mut result = Vec::new();
    for child in live {
        let stored = records
            .iter()
            .find(|record| record.thread_id == child.thread_id);
        let detail = details.get(&child.thread_id);
        result.push(ListedChild {
            child: ChildViewEntry {
                id: child.thread_id.clone(),
                name: child.name.clone(),
                state: match child.state {
                    SubagentState::Creating => ChildViewState::Creating,
                    SubagentState::Running => ChildViewState::Running,
                    SubagentState::Idle => ChildViewState::Idle,
                    SubagentState::Failed => ChildViewState::Failed,
                    SubagentState::Closing => ChildViewState::Closing,
                },
                task: detail.and_then(|detail| detail.task.clone()),
                model: stored.and_then(saved_model),
                // A history diagnosis is not a live execution-state transition.
                reason: detail
                    .and_then(|detail| detail.reason.clone())
                    .or_else(|| stored.and_then(record_reason)),
            },
            loaded: true,
            last_notification_delivered: child.last_notification_delivered,
            unavailable_reason: None,
        });
    }
    for record in records {
        if live.iter().any(|child| child.thread_id == record.thread_id) {
            continue;
        }
        let detail = details.get(&record.thread_id);
        let reason = detail
            .and_then(|detail| detail.reason.clone())
            .or_else(|| record_reason(record));
        let state = match record.state {
            SubagentRecordState::Closed => ChildViewState::Closed,
            SubagentRecordState::Restorable if reason.is_none() => ChildViewState::Unloaded,
            _ => ChildViewState::Unavailable,
        };
        result.push(ListedChild {
            child: ChildViewEntry {
                id: record.thread_id.clone(),
                name: record.name.clone(),
                state,
                task: detail.and_then(|detail| detail.task.clone()),
                model: saved_model(record),
                reason,
            },
            loaded: false,
            last_notification_delivered: None,
            unavailable_reason: match record.state {
                SubagentRecordState::Legacy => Some("LegacyLifecycleUnknown"),
                SubagentRecordState::Unavailable(_) => Some("InvalidSubagentHistory"),
                _ => None,
            },
        });
    }
    result
}

fn saved_model(record: &SubagentCatalogEntry) -> Option<String> {
    record
        .model
        .as_ref()
        .map(|model| format!("{} · {}", model.profile_name, model.model))
}

fn record_reason(record: &SubagentCatalogEntry) -> Option<String> {
    match &record.state {
        SubagentRecordState::Legacy => Some("LegacyLifecycleUnknown".into()),
        SubagentRecordState::Unavailable(reason) => Some(reason.clone()),
        _ => None,
    }
}

impl CollaborationView {
    pub(super) fn new(session: Arc<SubagentSession>) -> Self {
        Self {
            session,
            #[cfg(test)]
            read_pauses: Default::default(),
        }
    }

    pub async fn list(&self) -> Result<Vec<ChildViewEntry>, String> {
        let live = self.session.children.lock().await.list();
        let catalog = SubagentCatalog::new(&self.session.catalog);
        let parent = self.session.parent.clone();
        let records = tokio::task::spawn_blocking(move || catalog.list_for_view(&parent))
            .await
            .map_err(|_| "SubagentDiscoveryFailed".to_owned())?;
        let (records, discovery_error) = match records {
            Ok(records) => (records, None),
            Err(error) if !live.is_empty() => (Vec::new(), Some(error)),
            Err(error) => return Err(error),
        };
        // Recover initial dispatch text once for historical children. Subsequent
        // list refreshes read only directory/header/lifecycle facts; no transcript
        // cache or replacement History is introduced.
        let unknown = {
            let details = self.session.view_details.lock().unwrap();
            records
                .iter()
                .filter(|record| {
                    !matches!(
                        record.state,
                        SubagentRecordState::Closed | SubagentRecordState::Unavailable(_)
                    ) && !details
                        .get(&record.thread_id)
                        .is_some_and(|detail| detail.task_inspected)
                })
                .cloned()
                .collect::<Vec<_>>()
        };
        for record in unknown {
            let task = self
                .read_bound_snapshot(&record.thread_id)
                .await
                .map(|(_, history, _)| history.initial_task);
            let mut details = self.session.view_details.lock().unwrap();
            let detail = details.entry(record.thread_id).or_default();
            match task {
                Ok(task) => {
                    detail.task_inspected = true;
                    if task.is_some() {
                        detail.task = task;
                    }
                    detail.reason = None;
                }
                Err(error) => {
                    detail.task_inspected = false;
                    detail.reason = Some(error);
                }
            }
        }
        let live = self.session.children.lock().await.list();
        let details = {
            let mut details = self.session.view_details.lock().unwrap();
            for id in live
                .iter()
                .map(|child| &child.thread_id)
                .chain(records.iter().map(|record| &record.thread_id))
            {
                details.entry(id.clone()).or_default();
            }
            details.clone()
        };
        Ok(merge_children(&live, &records, &details)
            .into_iter()
            .filter(|entry| entry.child.state != ChildViewState::Closed)
            .map(|mut entry| {
                if let Some(error) = &discovery_error {
                    entry.child.reason = Some(error.clone());
                }
                entry.child
            })
            .collect())
    }

    pub async fn read(&self, id: String) -> Result<ChildViewSnapshot, String> {
        let result = self.read_child(&id).await;
        if let Err(error) = &result {
            // Only a known child may acquire cached diagnostics; arbitrary input
            // cannot create a discoverable relationship or a filesystem target.
            if let Some(detail) = self.session.view_details.lock().unwrap().get_mut(&id) {
                detail.reason = Some(error.clone());
                detail.task_inspected = false;
            }
        }
        result
    }

    async fn read_bound_snapshot(
        &self,
        id: &str,
    ) -> Result<
        (
            SubagentCatalogEntry,
            ThreadDisplaySnapshot,
            Vec<SubagentInfo>,
        ),
        String,
    > {
        for _ in 0..2 {
            let source = {
                let children = self.session.children.lock().await;
                ReadSource {
                    resident: children.list().iter().any(|child| child.thread_id == id),
                    handle: children.read_handle(id),
                }
            };
            #[cfg(test)]
            {
                let pause = self.read_pauses.lock().await.pop_front();
                if let Some(pause) = pause {
                    let _ = pause.entered.send(());
                    let _ = pause.release.await;
                }
            }
            let catalog = SubagentCatalog::new(&self.session.catalog);
            let parent = self.session.parent.clone();
            let target = id.to_owned();
            let repository = self.session.catalog.repository().clone();
            let reading = source.clone();
            let result = tokio::task::spawn_blocking(move || {
                let record = catalog.lookup_for_view(&parent, &target)?;
                let history = if let Some(handle) = reading.handle {
                    handle.snapshot()
                } else if reading.resident {
                    return Err("SubagentHistoryNotReady".to_owned());
                } else {
                    JsonlThreadStore::read_display_snapshot(&record.path)
                }
                .map_err(|error| format!("SubagentHistoryReadFailed: {error:?}"))?;
                validate_snapshot(&history, &record, &parent, &repository)?;
                Ok((record, history))
            })
            .await
            .map_err(|_| "SubagentHistoryReadFailed".to_owned())?;
            let children = self.session.children.lock().await;
            let live = children.list();
            let current = ReadSource {
                resident: live.iter().any(|child| child.thread_id == id),
                handle: children.read_handle(id),
            };
            if source.same_writer(&current) {
                return result.map(|(record, history)| (record, history, live));
            }
            // A newly resident/replaced writer supersedes both offline results
            // and frozen older handles. Retry once; repeated changes are a
            // transient UI read result, never an unbounded storage retry.
        }
        Err("SubagentHistoryChanged".into())
    }

    async fn read_child(&self, id: &str) -> Result<ChildViewSnapshot, String> {
        let (record, history, live) = self.read_bound_snapshot(id).await?;
        {
            let mut details = self.session.view_details.lock().unwrap();
            let detail = details.entry(id.to_owned()).or_default();
            detail.task = history.initial_task.clone();
            detail.task_inspected = true;
            detail.reason = None;
        }
        let details = self.session.view_details.lock().unwrap().clone();
        let child = merge_children(&live, &[record], &details)
            .into_iter()
            .find(|entry| entry.child.id == id)
            .ok_or("UnknownSubagent")?
            .child;
        Ok(ChildViewSnapshot { child, history })
    }
}

fn validate_snapshot(
    history: &ThreadDisplaySnapshot,
    record: &SubagentCatalogEntry,
    parent: &str,
    repository: &RepositoryBinding,
) -> Result<(), String> {
    let origin = history
        .subagent_origin
        .as_ref()
        .ok_or("not a child thread")?;
    if history.thread_id != record.thread_id
        || (&history.repository != repository
            && !clew::worktrees::binding_belongs_to(
                &history.repository,
                repository,
                &record.thread_id,
            ))
        || origin.parent_thread_id() != parent
        || origin.name() != record.name
    {
        return Err("child identity, parent or repository mismatch".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::tests::Fixture;
    use super::*;
    use clew::{Agent, AgentLimits, Model, ModelError, ModelRequest, ModelResponse};
    use std::io::Write;
    use std::path::PathBuf;

    struct Reply;
    impl Model for Reply {
        async fn sample(&mut self, _: ModelRequest) -> Result<ModelResponse, ModelError> {
            Ok(ModelResponse::final_text("child result"))
        }
    }

    async fn stored_child(
        catalog: &ConversationCatalog,
        model: &ModelSnapshot,
        id: &str,
        parent: &str,
    ) -> PathBuf {
        let directory = catalog.workspace_dir().join("subagents");
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join(format!("{id}.jsonl"));
        let background = vec![clew::HistoryEntry::UserMessage(
            "inherited parent task".into(),
        )];
        let origin =
            SubagentOrigin::from_history(parent, "reader", ForkHistory::All, &background).unwrap();
        let store =
            JsonlThreadStore::create_subagent(&path, id, catalog.repository(), origin).unwrap();
        clew::ThreadPermissionStore::create(&store, clew::approvals::ApprovalMode::Ask).unwrap();
        let mut agent = Agent::new(
            Reply,
            AgentLimits::new(1, 100_000).unwrap(),
            SessionIdentity::new(id, "old-session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        agent.run_turn("child's own initial task").await.unwrap();
        drop(agent);
        SubagentCatalog::new(catalog)
            .register(parent, id, "reader", model.saved_identity())
            .unwrap();
        path
    }

    async fn load_child(
        session: &SubagentSession,
        catalog: &ConversationCatalog,
        model: &ModelSnapshot,
        session_id: &str,
    ) {
        session
            .children
            .lock()
            .await
            .restore_with_inbox(
                "reader",
                SessionIdentity::new("child", session_id).unwrap(),
                |identity, inbox| {
                    let child_identity = identity.clone();
                    session
                        .factory
                        .lock()
                        .unwrap()
                        .reopen_subagent(catalog, "parent", identity, model)
                        .map(|prepared| {
                            prepared
                                .agent
                                .map_tool_executor(|repository_tools| ChildTools {
                                    repository_tools,
                                    identity: child_identity,
                                    parent: "parent".into(),
                                    parent_inbox: session.inbox(),
                                    inbox,
                                })
                        })
                        .map_err(|error| error.to_string())
                },
            )
            .unwrap();
    }

    async fn pause_next_read(
        view: &CollaborationView,
    ) -> (
        tokio::sync::oneshot::Receiver<()>,
        tokio::sync::oneshot::Sender<()>,
    ) {
        let (entered, waiting) = tokio::sync::oneshot::channel();
        let (release, released) = tokio::sync::oneshot::channel();
        view.read_pauses.lock().await.push_back(ReadPause {
            entered,
            release: released,
        });
        (waiting, release)
    }

    #[tokio::test]
    async fn offline_to_resident_race_rechecks_watermark_for_list_and_detail() {
        for list in [true, false] {
            let fixture = Fixture::new();
            let (_, model, _, catalog, session, _) =
                fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
            let path = stored_child(&catalog, &model, "child", "parent").await;
            let view = CollaborationView::new(session.clone());
            let (waiting, release) = pause_next_read(&view).await;
            let reading = tokio::spawn({
                let view = view.clone();
                async move {
                    if list {
                        let rows = view.list().await?;
                        Ok::<_, String>((
                            rows[0].state,
                            rows[0].task.clone(),
                            rows[0].reason.clone(),
                        ))
                    } else {
                        let snapshot = view.read("child".into()).await?;
                        Ok((
                            snapshot.child.state,
                            snapshot.child.task,
                            snapshot.child.reason,
                        ))
                    }
                }
            });
            waiting.await.unwrap();
            // The read captured an offline source. A resident writer appears
            // before disk access; its unpublished bytes are not display facts.
            load_child(&session, &catalog, &model, "new-writer").await;
            std::fs::OpenOptions::new()
                .append(true)
                .open(&path)
                .unwrap()
                .write_all(b"unpublished-complete-bad-line\n")
                .unwrap();
            let before = std::fs::read(&path).unwrap();
            release.send(()).unwrap();
            let (state, task, reason) = reading.await.unwrap().unwrap();
            assert_eq!(state, ChildViewState::Idle);
            assert_eq!(task.as_deref(), Some("child's own initial task"));
            assert!(reason.is_none());
            assert_eq!(before, std::fs::read(&path).unwrap());
            session.shutdown().await;
        }
    }

    #[tokio::test]
    async fn replaced_resident_writer_supersedes_a_frozen_old_handle() {
        let fixture = Fixture::new();
        let (_, model, _, catalog, session, _) = fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let path = stored_child(&catalog, &model, "child", "parent").await;
        load_child(&session, &catalog, &model, "first-writer").await;
        let old = session.children.lock().await.read_handle("child").unwrap();
        let old_sequence = old.snapshot().unwrap().sequence;
        let view = CollaborationView::new(session.clone());
        let (waiting, release) = pause_next_read(&view).await;
        let reading = tokio::spawn({
            let view = view.clone();
            async move { view.read("child".into()).await }
        });
        waiting.await.unwrap();
        // Runtime-only unload: no permanent-close sidecar is written. This is
        // an owner transition, never an action exposed by the read-only facade.
        session.children.lock().await.close("child").await.unwrap();
        let mut writer = Agent::new(
            Reply,
            AgentLimits::new(1, 100_000).unwrap(),
            SessionIdentity::new("child", "intermediate-writer").unwrap(),
        )
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
        writer.run_turn("later durable input").await.unwrap();
        drop(writer);
        load_child(&session, &catalog, &model, "replacement-writer").await;
        let current = session.children.lock().await.read_handle("child").unwrap();
        assert!(!old.same_writer(&current));
        let expected = current.snapshot().unwrap().sequence;
        assert!(expected > old_sequence);
        release.send(()).unwrap();
        let snapshot = reading.await.unwrap().unwrap();
        assert_eq!(snapshot.history.sequence, expected);
        assert_eq!(snapshot.child.state, ChildViewState::Idle);
        session.shutdown().await;
    }

    #[tokio::test]
    async fn repeated_writer_changes_return_transient_error_instead_of_retrying_forever() {
        let fixture = Fixture::new();
        let (_, model, _, catalog, session, _) = fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        stored_child(&catalog, &model, "child", "parent").await;
        let view = CollaborationView::new(session.clone());
        let (first_wait, first_release) = pause_next_read(&view).await;
        let (second_wait, second_release) = pause_next_read(&view).await;
        let reading = tokio::spawn({
            let view = view.clone();
            async move { view.read("child".into()).await }
        });
        first_wait.await.unwrap();
        load_child(&session, &catalog, &model, "first-writer").await;
        first_release.send(()).unwrap();
        second_wait.await.unwrap();
        session.children.lock().await.close("child").await.unwrap();
        load_child(&session, &catalog, &model, "second-writer").await;
        second_release.send(()).unwrap();
        assert_eq!(
            reading.await.unwrap().unwrap_err(),
            "SubagentHistoryChanged"
        );
        assert!(view.read("child".into()).await.is_ok());
        session.shutdown().await;
    }

    #[tokio::test]
    async fn lifecycle_diagnostic_is_specific_in_view_but_tool_protocol_remains_stable() {
        let fixture = Fixture::new();
        let (_, model, _, catalog, session, _) = fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let path = stored_child(&catalog, &model, "child", "parent").await;
        let sidecar = path.with_extension("lifecycle.json");
        let mut metadata: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&sidecar).unwrap()).unwrap();
        metadata["name"] = json!("wrong-name");
        std::fs::write(sidecar, metadata.to_string()).unwrap();
        let view = CollaborationView::new(session.clone());
        let rows = view.list().await.unwrap();
        assert_eq!(rows[0].state, ChildViewState::Unavailable);
        assert!(
            rows[0]
                .reason
                .as_ref()
                .unwrap()
                .contains("child lifecycle identity mismatch")
        );
        let snapshot = view.read("child".into()).await.unwrap();
        assert!(
            snapshot
                .child
                .reason
                .unwrap()
                .contains("child lifecycle identity mismatch")
        );
        let protocol: serde_json::Value =
            serde_json::from_str(session.list_with_history().await.content()).unwrap();
        assert_eq!(
            protocol["agents"][0]["unavailable_reason"],
            "InvalidSubagentHistory"
        );
    }

    #[tokio::test]
    async fn unloaded_view_reads_own_task_without_loading_repairing_or_consuming_inbox() {
        let fixture = Fixture::new();
        let (_, model, _, catalog, session, _) = fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let path = stored_child(&catalog, &model, "child", "parent").await;
        stored_child(&catalog, &model, "foreign", "other-parent").await;
        let before = std::fs::read(&path).unwrap();
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        session
            .inbox
            .send(CollaborationMessage {
                id: "pending".into(),
                source: CollaborationSource {
                    thread_id: "child".into(),
                    session_id: "old-session".into(),
                    turn_id: Some(1),
                },
                kind: CollaborationKind::Message,
                content: "unconsumed result".into(),
                trigger_ids: Vec::new(),
            })
            .unwrap();
        let view = CollaborationView::new(session.clone());
        let listed = view.list().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].state, ChildViewState::Unloaded);
        assert_eq!(listed[0].task.as_deref(), Some("child's own initial task"));
        assert!(
            listed[0]
                .model
                .as_ref()
                .unwrap()
                .contains(&model.model.model)
        );
        let read = view.read("child".into()).await.unwrap();
        assert_eq!(
            read.history.initial_task.as_deref(),
            Some("child's own initial task")
        );
        assert_eq!(read.child.task, read.history.initial_task);
        assert!(view.read("foreign".into()).await.is_err());
        assert!(view.read("../child".into()).await.is_err());
        assert!(session.children.lock().await.list().is_empty());
        assert!(session.inbox.has_pending());
        assert_eq!(before, std::fs::read(&path).unwrap());
        assert_eq!(
            modified,
            std::fs::metadata(&path).unwrap().modified().unwrap()
        );
    }

    #[tokio::test]
    async fn damaged_body_is_visible_as_relationship_and_read_only_prefix_warning() {
        let fixture = Fixture::new();
        let (_, model, _, catalog, session, _) = fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let path = stored_child(&catalog, &model, "child", "parent").await;
        let valid = std::fs::read(&path).unwrap();
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"not-json\n")
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let view = CollaborationView::new(session.clone());
        assert_eq!(
            view.list().await.unwrap()[0].state,
            ChildViewState::Unloaded
        );
        let read = view.read("child".into()).await.unwrap();
        assert_eq!(read.child.state, ChildViewState::Unloaded);
        assert_eq!(
            read.history.initial_task.as_deref(),
            Some("child's own initial task")
        );
        assert!(read.history.compatibility_warning);
        assert!(read.history.partial_tail);
        assert_eq!(
            view.list().await.unwrap()[0].state,
            ChildViewState::Unloaded
        );
        // Discovery sees a valid relationship without granting recovery or taking the writer.
        assert!(session.children.lock().await.list().is_empty());
        assert_eq!(before, std::fs::read(&path).unwrap());
        // Once corrected, the read-only warning must not become a permanent cached state.
        std::fs::write(&path, valid).unwrap();
        let recovered = view.list().await.unwrap();
        assert_eq!(recovered[0].state, ChildViewState::Unloaded);
        assert!(recovered[0].reason.is_none());
        let repaired = view.read("child".into()).await.unwrap();
        assert!(!repaired.history.compatibility_warning);
        assert!(!repaired.history.partial_tail);
        assert_eq!(
            recovered[0].task.as_deref(),
            Some("child's own initial task")
        );
    }

    #[tokio::test]
    async fn live_view_uses_committed_handle_despite_unpublished_bad_tail() {
        let fixture = Fixture::new();
        let (_, model, _, catalog, session, _) = fixture.setup("127.0.0.1:9".parse().unwrap(), 2);
        let path = stored_child(&catalog, &model, "child", "parent").await;
        {
            let mut children = session.children.lock().await;
            children
                .restore_with_inbox(
                    "reader",
                    SessionIdentity::new("child", "loaded-session").unwrap(),
                    |identity, inbox| {
                        let child_identity = identity.clone();
                        session
                            .factory
                            .lock()
                            .unwrap()
                            .reopen_subagent(&catalog, "parent", identity, &model)
                            .map(|prepared| {
                                prepared
                                    .agent
                                    .map_tool_executor(|repository_tools| ChildTools {
                                        repository_tools,
                                        identity: child_identity,
                                        parent: "parent".into(),
                                        parent_inbox: session.inbox(),
                                        inbox,
                                    })
                            })
                            .map_err(|error| error.to_string())
                    },
                )
                .unwrap();
        }
        std::fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"unpublished-bad-record\n")
            .unwrap();
        let before = std::fs::read(&path).unwrap();
        let view = CollaborationView::new(session.clone());
        assert_eq!(view.list().await.unwrap()[0].state, ChildViewState::Idle);
        let read = view.read("child".into()).await.unwrap();
        assert_eq!(read.child.state, ChildViewState::Idle);
        assert_eq!(
            read.history.initial_task.as_deref(),
            Some("child's own initial task")
        );
        assert!(!read.history.partial_tail);
        assert_eq!(session.children.lock().await.list().len(), 1);
        assert_eq!(before, std::fs::read(&path).unwrap());
        session.shutdown().await;
    }

    #[test]
    fn typed_merge_preserves_same_names_ids_and_live_state_over_storage_diagnostic() {
        let live = vec![SubagentInfo {
            parent_thread_id: "parent".into(),
            thread_id: "live".into(),
            name: "same".into(),
            state: SubagentState::Closing,
            last_notification_delivered: Some(false),
        }];
        let records = vec![
            SubagentCatalogEntry {
                thread_id: "live".into(),
                name: "same".into(),
                state: SubagentRecordState::Unavailable("damaged".into()),
                model: None,
                path: PathBuf::new(),
            },
            SubagentCatalogEntry {
                thread_id: "stored".into(),
                name: "same".into(),
                state: SubagentRecordState::Restorable,
                model: None,
                path: PathBuf::new(),
            },
        ];
        let merged = merge_children(&live, &records, &BTreeMap::new());
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].child.state, ChildViewState::Closing);
        assert!(merged[0].child.reason.is_some());
        assert!(merged[0].loaded);
        assert_eq!(merged[0].last_notification_delivered, Some(false));
        assert_eq!(merged[1].child.state, ChildViewState::Unloaded);
        assert_ne!(merged[0].child.id, merged[1].child.id);
    }
}
