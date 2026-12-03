//! Host preparation uses the same supervised workers as tools, without inventing Calls.
use super::*;
use crate::skills::{PreparedSkills, SkillError, SkillUsageManifest, SkillsSession};
impl<M: Model + Send, T: ToolExecutor, C: Compactor> Agent<M, T, C> {
    pub fn skills_session(&self) -> Option<SkillsSession> {
        self.tool_executor.skills_session()
    }

    async fn skill_job<R: Send + 'static>(
        &mut self,
        cancellation: &TurnCancellation,
        work: impl FnOnce(&TurnCancellation) -> Result<R, SkillError> + Send + 'static,
    ) -> Result<R, SkillError> {
        self.tool_runner
            .run_host_job(self.identity.thread_id.as_str(), cancellation, work)
            .await
            .map_err(|_| {
                if cancellation.is_cancelled() {
                    SkillError::Cancelled
                } else {
                    SkillError::ExecutionUnavailable
                }
            })?
    }
    pub async fn refresh_skills(
        &mut self,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        let Some(session) = self.skills_session() else {
            return Ok(());
        };
        session
            .refresh(
                &self.tool_runner,
                self.identity.thread_id.as_str(),
                cancellation,
                true,
            )
            .await
            .map_err(|error| {
                if error == SkillError::Cancelled {
                    TurnError::Cancelled
                } else {
                    TurnError::Skills(error)
                }
            })?;
        Ok(())
    }

    pub(super) async fn load_input_skills(
        &mut self,
        turn_id: TurnId,
        input: &TurnInput,
        initial_prefix_len: Option<usize>,
        cancellation: &TurnCancellation,
        user_images: &mut UserTurnImages,
    ) -> Result<bool, TurnError> {
        let Some(session) = self.skills_session() else {
            return Ok(false);
        };
        let selections = session
            .select_input(input.content(), input.skills())
            .map_err(TurnError::from)?;
        if selections.is_empty() {
            return Ok(false);
        }
        let worker_session = session.clone();
        let prepared: PreparedSkills = self
            .skill_job(cancellation, move |token| {
                worker_session.prepare_explicit(&selections, token)
            })
            .await
            .map_err(TurnError::from)?;
        if cancellation.is_cancelled() {
            return Err(TurnError::Cancelled);
        }
        let mut candidate = self.skill_input_request(&prepared.contexts, user_images)?;
        let mut compacted = false;
        if let Some(prefix) = initial_prefix_len
            && self
                .limits
                .token_context
                .zip(candidate.estimated_tokens)
                .is_some_and(|(policy, tokens)| tokens > policy.input_capacity())
        {
            let initial_input = prefix..self.history.entries().len();
            self.record_collaboration_input(turn_id)?;
            candidate = self.skill_input_request(&prepared.contexts, user_images)?;
            compacted = self
                .try_downshift_compaction(
                    turn_id,
                    initial_input,
                    &prepared.contexts,
                    &candidate,
                    cancellation,
                    user_images,
                )
                .await?;
            if compacted {
                candidate = self.skill_input_request(&prepared.contexts, user_images)?;
            }
        }
        self.check_request_capacity(turn_id, &candidate)?;
        // The entire group fits before persistence; permission follows durable acceptance.
        self.persist_event(
            turn_id,
            None,
            ThreadEvent::SkillContexts {
                contexts: prepared.contexts.clone(),
            },
        )?;
        for context in &prepared.contexts {
            self.history.append_skill_context(context.clone());
        }
        session
            .accept_explicit(&prepared)
            .map_err(TurnError::from)?;
        self.record_trace(
            turn_id,
            None,
            TraceEvent::SkillsLoaded {
                count: prepared.contexts.len(),
            },
        );
        Ok(compacted)
    }

    fn skill_input_request(
        &self,
        contexts: &[crate::skills::SkillContext],
        user_images: &UserTurnImages,
    ) -> Result<PreparedModelRequest, TurnError> {
        let mut history = self.history.entries().to_vec();
        history.extend(contexts.iter().cloned().map(HistoryEntry::SkillContext));
        self.validate_skill_request().map_err(TurnError::from)?;
        let request = self.model_request(history).map_err(TurnError::from)?;
        let estimate = self.model.estimate_request_tokens(&request);
        let prepared = PreparedModelRequest {
            encoded_bytes: request.encoded_size_bytes(),
            estimated_tokens: estimate.map(|estimate| {
                self.token_anchor.map_or(estimate, |(observed, baseline)| {
                    observed
                        .input_tokens()
                        .saturating_add(estimate.saturating_sub(baseline))
                })
            }),
            request,
        };
        self.user_image_request(prepared, estimate, user_images)
    }

    pub(super) async fn refresh_authorized_skills(
        &mut self,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        self.refresh_skills(cancellation).await?;
        self.skills_session()
            .map_or(Ok(()), |session| session.validate_current_authorization())
            .map_err(TurnError::from)
    }

    pub(super) async fn compacted_skill_usage(
        &mut self,
        cancellation: &TurnCancellation,
    ) -> Result<SkillUsageManifest, TurnError> {
        let usage = self.history.skill_usage_manifest();
        let Some(session) = self.skills_session() else {
            return Ok(usage);
        };
        self.refresh_authorized_skills(cancellation).await?;
        // Revalidation only reads the installed catalog, like request projection
        // below. It must not require a repository worker while a command owns it.
        session
            .revalidate_manifest(&usage, cancellation)
            .map_err(TurnError::from)
    }

    pub(super) fn validate_skill_request(&self) -> Result<(), SkillError> {
        if let Some(session) = self.skills_session() {
            session.validate_current_authorization()?;
        }
        Ok(())
    }
}
