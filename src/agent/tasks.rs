//! Session workflows share one lifecycle; Agent remains the sole state owner.
use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskKind {
    #[default]
    Regular,
    Compact,
}

impl TaskKind {
    pub(crate) fn is_regular(&self) -> bool {
        *self == Self::Regular
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompactionOutcome {
    Compacted(crate::thread_store::CompactionReceipt),
    NothingToCompact,
}

pub(super) struct TaskContext<'a> {
    pub(super) turn_id: TurnId,
    pub(super) cancellation: &'a TurnCancellation,
    pub(super) active: &'a turn_input::ActiveTurnInput,
    pub(super) steerable: bool,
    pub(super) peer_dispatch_id: Option<&'a str>,
    pub(super) receipt: &'a mut TurnExecutionReceipt,
}

/// Facts from the Agent's current invocation, not a second lifecycle or
/// durable record. The caller can read them even if the future unwinds.
#[derive(Default)]
pub(crate) struct TurnExecutionReceipt {
    started: Option<TurnId>,
    #[cfg(test)]
    pub(super) model_request_prepared: bool,
    pub(super) model_sampling_started: bool,
    pub(super) last_persisted_tool_step: Option<StepId>,
    calls: Vec<CallReceipt>,
}

#[derive(serde::Serialize)]
struct CallReceipt {
    step: u64,
    call_id: u64,
    tool: String,
    status: &'static str,
    execution: &'static str,
}

impl TurnExecutionReceipt {
    /// Record once, while this batch's committed outputs are still present.
    /// A subsequent compaction must not change the outcome sent to the parent.
    pub(super) fn record_batch(
        &mut self,
        step: StepId,
        calls: &[FunctionCall],
        entries: &[HistoryEntry],
    ) {
        let results: std::collections::HashMap<_, _> = entries
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(output) => Some((output.call_id(), output)),
                _ => None,
            })
            .collect();
        self.calls.extend(calls.iter().map(|call| {
            let result = results.get(&call.id());
            let (status, execution) = match result {
                None => ("unknown", "unknown"),
                Some(output) => (
                    if output.is_error() {
                        "error"
                    } else {
                        "completed"
                    },
                    crate::history::FailedExecution::status(
                        output.is_error(),
                        output.failed_execution,
                    ),
                ),
            };
            CallReceipt {
                step: step.value(),
                call_id: call.id().value(),
                tool: call.tool_name().to_owned(),
                status,
                execution,
            }
        }));
    }

    pub(crate) fn attach_execution(&self, notice: &mut serde_json::Value) {
        if self.calls.is_empty() {
            return;
        }
        let mut budget = 8192usize - 64;
        let mut facts = Vec::new();
        for item in self
            .calls
            .iter()
            .filter(|f| f.execution != "completed")
            .chain(self.calls.iter().filter(|f| f.execution == "completed"))
        {
            let fact = serde_json::json!(item);
            let bytes = fact.to_string().len() + 1;
            if bytes <= budget {
                facts.push(fact);
                budget -= bytes;
            }
        }
        if facts.len() != self.calls.len() {
            notice["execution_omitted"] = serde_json::json!(self.calls.len() - facts.len());
        }
        notice["execution"] = serde_json::Value::Array(facts);
    }

    pub(crate) fn started_turn(&self) -> Option<TurnId> {
        self.started
    }

    /// The last batch whose complete tool outputs were committed. This is a
    /// history watermark, not proof any tool or the delegated task succeeded.
    pub(crate) fn last_persisted_tool_step(&self) -> Option<StepId> {
        self.last_persisted_tool_step
    }

    #[cfg(test)]
    pub(crate) fn model_request_prepared(&self) -> bool {
        self.model_request_prepared
    }

    /// The adapter started an ordinary sampling attempt, not proof the provider
    /// received the bytes, understood them, or finished the assignment.
    pub(crate) fn model_sampling_started(&self) -> bool {
        self.model_sampling_started
    }
}

trait SessionTask<M: Model + Send, T: ToolExecutor, C: Compactor>: Send {
    fn kind(&self) -> TaskKind;
    fn initial_input_id(&self) -> Option<&str>;
    fn initial_images(&self) -> &[crate::user_image::PreparedUserImage] {
        &[]
    }
    fn accepts_steering(&self, has_inbox: bool) -> bool;
    fn user_started(&self) -> bool {
        false
    }
    fn peer_dispatch_id(&self) -> Option<&str> {
        None
    }
    fn prepare(&self, agent: &mut Agent<M, T, C>) -> Result<(), TurnError>;
    async fn write_start(
        &mut self,
        agent: &mut Agent<M, T, C>,
        turn_id: TurnId,
        sampled_model_context: Option<crate::SampledModelContext>,
        _cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        agent
            .persist_event(
                turn_id,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: self.kind(),
                    sampled_model_context,
                },
            )
            .await
    }
    fn run(
        self,
        agent: &mut Agent<M, T, C>,
        context: TaskContext<'_>,
    ) -> impl Future<Output = Result<TaskOutput, TurnError>>;
}

/// The legacy single-input reply is projected only after its terminal is durable.
pub(super) struct PendingAssistant {
    pub(super) step_id: StepId,
    pub(super) state: crate::history::AssistantState,
}

pub(super) enum TaskOutput {
    Compaction(CompactionOutcome),
    Answer {
        answer: FinalAnswer,
        pending: Option<PendingAssistant>,
    },
}

impl TaskOutput {
    fn set_elapsed(&mut self, elapsed: u64) {
        match self {
            Self::Answer { answer, .. } => answer.elapsed_ms = elapsed,
            Self::Compaction(_) => {}
        }
    }

    fn install<M: Model + Send, T: ToolExecutor, C: Compactor>(
        self,
        agent: &mut Agent<M, T, C>,
        turn_id: TurnId,
        publish_pending_assistant: bool,
    ) -> Self {
        match self {
            Self::Compaction(outcome) => Self::Compaction(outcome),
            Self::Answer { answer, pending } => {
                if let Some(pending) = pending {
                    agent.observe_process_messages(turn_id, pending.step_id, &pending.state, false);
                    agent
                        .history
                        .append_assistant_message_with_state(answer.content.clone(), pending.state);
                    // Desktop may already be showing this writer while the
                    // Peer turn is running. Publish its committed answer only
                    // after the existing durable terminal barrier.
                    if publish_pending_assistant {
                        agent.observe_run(RunObservation::AssistantMessageCommitted {
                            thread_id: agent.identity.thread_id.clone(),
                            session_id: agent.identity.session_id.clone(),
                            turn_id,
                            step_id: pending.step_id,
                            content: answer.content.clone(),
                        });
                    }
                }
                Self::Answer {
                    answer,
                    pending: None,
                }
            }
        }
    }
}

fn elapsed_ms(started: std::time::Instant) -> u64 {
    started.elapsed().as_millis().min(u64::MAX as u128) as u64
}

pub(super) enum RegularTask {
    Question(String),
    Submitted {
        input: TurnInput,
        committed: Option<Box<dyn FnOnce(TurnId) + Send>>,
        subagent_source: Option<crate::collaboration_input::CollaborationSource>,
    },
    PeerThread(crate::collaboration_input::PeerThreadInput),
    Edited(Box<crate::thread_store::PreparedEdit>),
    Collaboration,
    CommandCompletion,
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> SessionTask<M, T, C> for RegularTask {
    fn kind(&self) -> TaskKind {
        TaskKind::Regular
    }
    fn initial_input_id(&self) -> Option<&str> {
        match self {
            Self::Submitted { input, .. } => Some(input.id()),
            Self::Edited(prepared) => Some(prepared.input.id()),
            _ => None,
        }
    }
    fn initial_images(&self) -> &[crate::user_image::PreparedUserImage] {
        match self {
            Self::Submitted { input, .. } => input.images(),
            Self::Edited(prepared) => prepared.input.images(),
            _ => &[],
        }
    }
    fn accepts_steering(&self, has_inbox: bool) -> bool {
        if matches!(self, Self::PeerThread(_)) {
            return false;
        }
        matches!(
            self,
            Self::Submitted { .. } | Self::Edited(_) | Self::CommandCompletion
        ) || has_inbox
    }
    fn user_started(&self) -> bool {
        !matches!(
            self,
            Self::Collaboration
                | Self::CommandCompletion
                | Self::PeerThread(_)
                | Self::Submitted {
                    subagent_source: Some(_),
                    ..
                }
        )
    }
    fn peer_dispatch_id(&self) -> Option<&str> {
        match self {
            Self::PeerThread(input) => Some(input.dispatch_id()),
            _ => None,
        }
    }
    fn prepare(&self, agent: &mut Agent<M, T, C>) -> Result<(), TurnError> {
        let submitted = match self {
            Self::Submitted { input, .. } => Some(input),
            Self::Edited(prepared) => Some(&prepared.input),
            _ => None,
        };
        if let Some(input) = submitted
            && !input.images().is_empty()
            && (!agent.supports_user_images() || agent.thread_store.is_none())
        {
            return Err(TurnError::Model {
                kind: ModelErrorKind::RequestRejected,
                reason: Some(crate::ModelErrorReason::UnsupportedUserImages),
                diagnostic: "selected model or thread cannot accept user image attachments".into(),
                facts: None,
            });
        }
        if let Some(session) = agent.skills_session() {
            session.clear_turn_authorization();
            let (text, choices) = match self {
                Self::Submitted { input, .. } => (input.content(), input.skills()),
                Self::Edited(prepared) => (prepared.input.content(), prepared.input.skills()),
                Self::Question(question) => (question.as_str(), &[][..]),
                Self::Collaboration | Self::CommandCompletion | Self::PeerThread(_) => {
                    ("", &[][..])
                }
            };
            session
                .select_input(text, choices)
                .map_err(TurnError::from)?;
        }
        Ok(())
    }

    async fn write_start(
        &mut self,
        agent: &mut Agent<M, T, C>,
        turn_id: TurnId,
        sampled_model_context: Option<crate::SampledModelContext>,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        if let Self::Edited(prepared) = self {
            // An edit replaces durable history. Admit the new prompt before
            // doing so, preserving the original branch if the Hook rejects it.
            agent
                .check_user_prompt_hook(prepared.input.content(), turn_id, StepId(1), cancellation)
                .await?;
            agent.fence_command_followups(turn_id.value().saturating_sub(1));
            agent.commit_edited_input(turn_id, prepared, sampled_model_context)
        } else {
            agent
                .persist_event(
                    turn_id,
                    None,
                    ThreadEvent::TurnStarted {
                        task_kind: TaskKind::Regular,
                        sampled_model_context,
                    },
                )
                .await
        }
    }

    async fn run(
        self,
        agent: &mut Agent<M, T, C>,
        mut context: TaskContext<'_>,
    ) -> Result<TaskOutput, TurnError> {
        let TaskContext {
            turn_id,
            cancellation,
            active,
            steerable,
            ..
        } = context;
        let hook_prompt = match &self {
            Self::Question(question) => Some(question.clone()),
            Self::Submitted {
                input,
                subagent_source: None,
                ..
            } => Some(input.content().to_owned()),
            _ => None,
        };
        if let Some(manager) = &agent.hooks
            && let Some(message) = manager.pending_notice()
        {
            agent.observe_run(RunObservation::HookNotice {
                notice: crate::hooks::HookNotice {
                    event: "Trust".into(),
                    message,
                },
            });
        }
        if let Some(prompt) = hook_prompt {
            agent
                .check_user_prompt_hook(&prompt, turn_id, StepId(1), cancellation)
                .await?;
        }
        let mut initial_prefix_len = (!matches!(
            self,
            Self::Collaboration
                | Self::CommandCompletion
                | Self::Submitted {
                    subagent_source: Some(_),
                    ..
                }
        ))
        .then_some(agent.history.entries().len());
        let mut user_images = UserTurnImages::default();
        match self {
            Self::Submitted {
                input,
                committed,
                subagent_source,
            } => {
                let history_index = agent.history.entries().len();
                if let Some(source) = subagent_source {
                    let message = crate::collaboration_input::CollaborationMessage {
                        id: input.id().into(),
                        source,
                        kind: crate::collaboration_input::CollaborationKind::InitialTask,
                        content: input.content().into(),
                        trigger_ids: vec![],
                    };
                    agent
                        .persist_event(
                            turn_id,
                            None,
                            ThreadEvent::CollaborationMessage {
                                message: message.clone(),
                            },
                        )
                        .await?;
                    agent.history.append_collaboration(message);
                } else {
                    agent.record_turn_input(turn_id, input.clone()).await?;
                }
                user_images =
                    UserTurnImages::new(history_index, input.id(), input.images().to_vec());
                if let Some(committed) = committed {
                    committed(turn_id);
                }
                if agent
                    .load_input_skills(
                        turn_id,
                        &input,
                        initial_prefix_len,
                        cancellation,
                        &mut user_images,
                    )
                    .await?
                {
                    initial_prefix_len = None;
                }
            }
            Self::Edited(prepared) => {
                let input = prepared.input;
                let history_index = agent.history.entries().len().saturating_sub(1);
                initial_prefix_len = Some(history_index);
                let attachments = input
                    .images()
                    .iter()
                    .map(|image| image.reference().clone())
                    .collect();
                agent.observe_run(RunObservation::UserMessageRecorded {
                    thread_id: agent.identity.thread_id.clone(),
                    session_id: agent.identity.session_id.clone(),
                    turn_id,
                    input_id: input.id().into(),
                    content: input.content().into(),
                    attachments,
                });
                user_images =
                    UserTurnImages::new(history_index, input.id(), input.images().to_vec());
                if agent
                    .load_input_skills(
                        turn_id,
                        &input,
                        initial_prefix_len,
                        cancellation,
                        &mut user_images,
                    )
                    .await?
                {
                    initial_prefix_len = None;
                }
            }
            Self::Question(question) => {
                agent
                    .persist_event(
                        turn_id,
                        None,
                        ThreadEvent::UserMessage {
                            content: question.clone(),
                        },
                    )
                    .await?;
                agent.history.append_user_message(question.clone());
                if let Ok(input) = TurnInput::new("host-question", question)
                    && agent
                        .load_input_skills(
                            turn_id,
                            &input,
                            initial_prefix_len,
                            cancellation,
                            &mut user_images,
                        )
                        .await?
                {
                    initial_prefix_len = None;
                }
            }
            Self::PeerThread(input) => {
                agent
                    .persist_event(
                        turn_id,
                        None,
                        ThreadEvent::PeerThreadMessage {
                            input: input.clone(),
                            historical: false,
                        },
                    )
                    .await?;
                agent.history.append_peer_thread(input.clone());
                agent.observe_run(RunObservation::PeerThreadMessage {
                    thread_id: agent.identity.thread_id.clone(),
                    session_id: agent.identity.session_id.clone(),
                    turn_id,
                    input,
                });
            }
            Self::Collaboration | Self::CommandCompletion => {}
        }
        let mut initial_input_range =
            initial_prefix_len.map(|start| start..agent.history.entries().len());
        let mut step_sequence = 0u64;
        // This task owns the entire live Turn, including late steering
        // re-entry. No companion survives task return, failure or drop.
        let mut mcp_images = McpTurnImages::new(
            agent.thread_store.is_some() && agent.model.capabilities().tool_images,
        );
        loop {
            // The complete Step loop owns substantial async state, including
            // tool workers and lifecycle Hooks. Keep it off nested child Turn
            // stack frames without changing scheduling, cancellation or ownership.
            let answer = Box::pin(agent.run_turn_steps(
                &mut context,
                &mut step_sequence,
                &mut initial_input_range,
                &mut mcp_images,
                &mut user_images,
            ))
            .await?;
            if !steerable {
                return Ok(answer);
            }
            // An outer recheck covers input arriving after the sampling loop returned.
            if cancellation.is_cancelled() {
                return Err(TurnError::Cancelled);
            }
            if active.has_pending()
                || agent
                    .collaboration_inbox
                    .as_ref()
                    .is_some_and(|inbox| inbox.has_pending_trigger())
            {
                continue;
            }
            agent.observe_run(RunObservation::TurnFinishing {
                thread_id: agent.identity.thread_id.clone(),
                session_id: agent.identity.session_id.clone(),
                turn_id,
            });
            if cancellation.is_cancelled() {
                return Err(TurnError::Cancelled);
            }
            // With an active UserPromptSubmit hook, an admitted late steer
            // must cross the same boundary before the turn can finish.
            if agent
                .hooks
                .as_ref()
                .is_some_and(|hooks| hooks.has_user_prompt_hooks())
                && !active.close_if_empty()
            {
                continue;
            }
            // Without a prompt hook, preserve the existing terminal receipt behavior.
            return Ok(answer);
        }
    }
}

struct CompactTask;

impl<M: Model + Send, T: ToolExecutor, C: Compactor> SessionTask<M, T, C> for CompactTask {
    fn kind(&self) -> TaskKind {
        TaskKind::Compact
    }
    fn initial_input_id(&self) -> Option<&str> {
        None
    }
    fn accepts_steering(&self, _has_inbox: bool) -> bool {
        false
    }
    fn prepare(&self, agent: &mut Agent<M, T, C>) -> Result<(), TurnError> {
        if let Some(session) = agent.skills_session() {
            session.clear_turn_authorization();
        }
        Ok(())
    }
    async fn run(
        self,
        agent: &mut Agent<M, T, C>,
        context: TaskContext<'_>,
    ) -> Result<TaskOutput, TurnError> {
        if context.cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        // Host catalog/state alone is not a conversation to summarize. Do not
        // consume pending inbox messages just to manufacture compaction input.
        let has_conversation = agent.history.entries().iter().any(|entry| {
            !matches!(
                entry,
                HistoryEntry::WorldState(_)
                    | HistoryEntry::SkillContext(_)
                    | HistoryEntry::SkillUsageManifest(_)
            )
        });
        if !has_conversation {
            return Ok(TaskOutput::Compaction(CompactionOutcome::NothingToCompact));
        }
        let prepared = agent.prepare_model_request(context.turn_id)?;
        let receipt = agent
            .compact_context(
                context.turn_id,
                CompactionTrigger::Manual,
                &prepared,
                context.cancellation,
                &mut UserTurnImages::default(),
            )
            .await?;
        if context.cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        Ok(TaskOutput::Compaction(CompactionOutcome::Compacted(
            receipt,
        )))
    }
}

impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    /// Explicit model-generated compaction, independent of the automatic threshold.
    pub async fn run_compaction(
        &mut self,
        cancellation: &TurnCancellation,
    ) -> Result<CompactionOutcome, TurnError> {
        match self
            .run_task(
                CompactTask,
                cancellation,
                &mut TurnExecutionReceipt::default(),
            )
            .await?
        {
            TaskOutput::Compaction(outcome) => Ok(outcome),
            TaskOutput::Answer { .. } => unreachable!("CompactTask returns a compaction outcome"),
        }
    }

    pub(super) async fn run_regular_task(
        &mut self,
        task: RegularTask,
        cancellation: &TurnCancellation,
        receipt: &mut TurnExecutionReceipt,
    ) -> Result<FinalAnswer, TurnError> {
        let output = self.run_task(task, cancellation, receipt).await?;
        match output {
            TaskOutput::Answer { answer, .. } => Ok(answer),
            TaskOutput::Compaction(_) => unreachable!("RegularTask returns an answer"),
        }
    }

    #[tracing::instrument(skip_all, fields(thread_id = self.identity.thread_id.as_str(), session_id = self.identity.session_id.as_str(), turn_id = tracing::field::Empty))]
    async fn run_task<S: SessionTask<M, T, C>>(
        &mut self,
        mut task: S,
        cancellation: &TurnCancellation,
        receipt: &mut TurnExecutionReceipt,
    ) -> Result<TaskOutput, TurnError> {
        *receipt = TurnExecutionReceipt::default();
        if self.persistence_failed {
            return Err(TurnError::SessionUnavailableAfterPersistenceFailure);
        }
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        // Keep checkout ownership across preparation, both Rewind snapshots, and
        // the durable terminal. Late steering remains inside this same lease.
        let _worktree_lease = if let Some(root) = self
            .tool_executor
            .repository_binding()
            .map(|binding| binding.root())
        {
            match crate::worktrees::ManagedWorktree::for_path(root) {
                Ok(Some(mut worktree)) => {
                    let lease = worktree
                        .execution_lease(self.idle_child_unload_check())
                        .map_err(|_| {
                            TurnError::ThreadStore(ThreadStoreError::ThreadAlreadyActive)
                        })?;
                    worktree.ensure_checkout().map_err(|_| {
                        TurnError::ThreadStore(ThreadStoreError::ThreadAlreadyActive)
                    })?;
                    Some(lease)
                }
                _ => None,
            }
        } else {
            None
        };
        let mut model_replaced = false;
        if let Some(prepare) = &mut self.turn_preparation
            && let Some(prepared) = prepare(self.history.entries()).map_err(TurnError::from)?
        {
            if let Some(message) = prepared.notice {
                self.observe_run(RunObservation::SessionNotice { message });
            }
            self.model = prepared.model;
            self.compactor = prepared.compactor;
            self.limits = prepared.limits;
            self.model_request_timing = prepared.model_request_timing;
            self.usage_model_identity = prepared.usage_model_identity;
            self.token_anchor = None;
            model_replaced = true;
        }
        let _sampling_scope = self.model.sampling_scope();
        // Freeze once at the Task boundary. Retry, tool follow-ups and compaction
        // in the same Task cannot observe a mid-turn edit. Unreadable optional
        // guidance is dropped by the executor, never replayed as stale rules.
        if let Err(error) = self.tool_executor.refresh_project_instructions() {
            self.observe_run(RunObservation::SessionNotice {
                message: format!(
                    "Project instructions unavailable; continuing without them: {error}"
                ),
            });
        }
        self.project_rules.prepare(
            self.tool_executor.project_instructions(),
            self.tool_executor.project_instruction_provenance(),
            self.model.project_rule_projection_scope(),
            model_replaced,
        );
        let peer_dispatch_id = task.peer_dispatch_id().map(str::to_owned);
        self.refresh_skills(cancellation).await?;
        task.prepare(self)?;
        self.trace_records.clear();
        let started = std::time::Instant::now();
        let turn_id = self.allocate_turn_id();
        let steerable = task.accepts_steering(self.collaboration_inbox.is_some());
        let active = self.turn_input.begin(
            turn_id,
            task.initial_input_id(),
            steerable,
            task.kind(),
            self.supports_user_images() && self.thread_store.is_some(),
            task.initial_images(),
        );
        tracing::Span::current().record("turn_id", turn_id.value());
        let task_kind = task.kind();
        let sampled_model_context = if (task.user_started() || peer_dispatch_id.is_some())
            && self
                .thread_store
                .as_ref()
                .is_some_and(|store| store.subagent_origin().is_none())
        {
            self.downshift_source
                .as_ref()
                .map(|models| (models.current)())
        } else {
            None
        };
        self.hook_feedback.clear();
        task.write_start(self, turn_id, sampled_model_context, cancellation)
            .await?;
        let rewind = if task_kind.is_regular() {
            if let Some(store) = &self.thread_store {
                let path = store.path().to_owned();
                let root = store.repository().root().to_owned();
                let thread = self.identity.thread_id.as_str().to_owned();
                let session = self.identity.session_id.as_str().to_owned();
                match tokio::task::spawn_blocking(move || {
                    crate::rewind::TurnCheckpoint::begin(
                        &path,
                        &root,
                        &thread,
                        &session,
                        turn_id.value(),
                    )
                })
                .await
                {
                    Ok(Ok(checkpoint)) => {
                        if let Some(notice) = &checkpoint.notice {
                            self.hook_feedback.push(notice.clone());
                        }
                        Some(checkpoint)
                    }
                    _ => {
                        self.observe_run(RunObservation::HookNotice { notice: crate::hooks::HookNotice { event: "Rewind".into(), message: "Workspace checkpoint unavailable; this Turn cannot be rewound. Editing remains available.".into() }});
                        None
                    }
                }
            } else {
                None
            }
        } else {
            None
        };
        receipt.started = Some(turn_id);
        self.record_trace(turn_id, None, TraceEvent::TurnStarted { task_kind });
        let result = task
            .run(
                self,
                TaskContext {
                    turn_id,
                    cancellation,
                    active: &active,
                    steerable,
                    peer_dispatch_id: peer_dispatch_id.as_deref(),
                    receipt,
                },
            )
            .await;
        if let Some(rewind) = rewind {
            let consumed_notice = result.is_ok() && receipt.model_sampling_started();
            let saved = tokio::task::spawn_blocking(move || {
                rewind.finish()?;
                if consumed_notice {
                    rewind.acknowledge_notice()?;
                }
                Ok::<(), std::io::Error>(())
            })
            .await;
            if !matches!(saved, Ok(Ok(()))) {
                self.observe_run(RunObservation::HookNotice { notice: crate::hooks::HookNotice { event: "Rewind".into(), message: "Workspace checkpoint finalization failed; inspect files before recovery.".into() }});
            }
        }
        match result {
            Ok(mut output) => {
                let elapsed = elapsed_ms(started);
                output.set_elapsed(elapsed);
                self.persist_event(
                    turn_id,
                    None,
                    ThreadEvent::TurnCompleted {
                        elapsed_ms: Some(elapsed),
                    },
                )
                .await?;
                let output = output.install(self, turn_id, peer_dispatch_id.is_some());
                self.record_trace(turn_id, None, TraceEvent::TurnCompleted);
                Ok(output)
            }
            Err(error) => {
                match &error {
                    TurnError::Cancelled => {
                        if peer_dispatch_id.is_none() {
                            self.fence_command_followups(turn_id.value());
                        }
                        self.persist_event(turn_id, None, ThreadEvent::TurnCancelled)
                            .await?;
                        self.record_trace(turn_id, None, TraceEvent::TurnCancelled);
                    }
                    TurnError::ThreadStore(_)
                    | TurnError::SessionUnavailableAfterPersistenceFailure => {}
                    _ => {
                        let kind = error.failure_kind();
                        // An independent Peer failure must not fence an
                        // earlier Human Turn's background completion.
                        if peer_dispatch_id.is_none() {
                            self.fence_command_followups(turn_id.value());
                        }
                        self.persist_turn_failed(turn_id, kind).await?;
                        self.record_trace(turn_id, None, TraceEvent::TurnFailed { kind });
                    }
                }
                Err(error)
            }
        }
    }
}

impl TurnError {
    fn failure_kind(&self) -> TurnFailureKind {
        match self {
            Self::Skills(_) => TurnFailureKind::Skills,
            Self::ProjectInstructions(_) => TurnFailureKind::ProjectInstructions,
            Self::Model { .. } => TurnFailureKind::Model,
            Self::History(_) => TurnFailureKind::History,
            Self::ContextLimitExceeded { .. } | Self::ContextTokenLimitExceeded { .. } => {
                TurnFailureKind::ContextLimit
            }
            Self::CompactionFailed { .. } => TurnFailureKind::Compaction,
            Self::IneffectiveCompaction { .. } => TurnFailureKind::IneffectiveCompaction,
            Self::ContextLimitExceededAfterCompaction { .. }
            | Self::ContextTokenLimitExceededAfterCompaction { .. } => {
                TurnFailureKind::ContextLimitAfterCompaction
            }
            Self::Cancelled
            | Self::ThreadStore(_)
            | Self::SessionUnavailableAfterPersistenceFailure => unreachable!("not a task failure"),
        }
    }
}

#[test]
fn execution_receipt_tracks_occurrences_without_sending_arguments_or_output() {
    use crate::history::{FailedExecution, ProviderCallId};
    let mut receipt = TurnExecutionReceipt::default();
    let mut notice = serde_json::json!({});
    receipt.attach_execution(&mut notice);
    assert_eq!(notice, serde_json::json!({}));
    let call = |id| {
        FunctionCall::new(
            CallId::new(id),
            ProviderCallId::new("same"),
            "test",
            "secret arguments",
        )
    };
    let failure = |id, evidence| {
        let mut output =
            FunctionCallOutput::failure(CallId::new(id), "secret body execution=completed");
        output.failed_execution = evidence;
        HistoryEntry::FunctionCallOutput(output)
    };
    receipt.record_batch(
        StepId(1),
        &[call(1)],
        &[HistoryEntry::FunctionCallOutput(
            FunctionCallOutput::success(CallId::new(1), "secret"),
        )],
    );
    receipt.record_batch(
        StepId(2),
        &[call(2), call(3), call(4), call(5)],
        &[
            failure(3, Some(FailedExecution::NotStarted)),
            failure(2, None),
            failure(4, Some(FailedExecution::StartedUnconfirmed)),
        ],
    );
    receipt.attach_execution(&mut notice);
    assert!(!notice.to_string().contains("secret"));
    let facts = notice["execution"].as_array().unwrap();
    assert_eq!(facts[0]["execution"], "unknown");
    assert_eq!(facts[1]["execution"], "not_started");
    assert_eq!(facts[2]["execution"], "started_unconfirmed");
    assert_eq!(facts[3]["status"], "unknown");
    assert_eq!(facts[4]["execution"], "completed");
    assert_eq!(facts[4]["step"], 1);
    for n in 6..200 {
        receipt.record_batch(StepId(n), &[call(n)], &[failure(n, None)]);
    }
    receipt.attach_execution(&mut notice);
    assert!(notice.to_string().len() <= 8192);
    assert_eq!(notice["execution"][1]["execution"], "not_started");
    assert!(notice["execution_omitted"].as_u64().unwrap() > 0);
}
