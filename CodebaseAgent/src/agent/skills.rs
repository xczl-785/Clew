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
        if self.tool_runner.has_exclusive_work() && session.catalog().is_some() {
            // A continuation Turn must reach poll/stop without starting another
            // repository worker. Reuse the installed catalog until cleanup;
            // explicit package reads remain subject to the normal execution gate.
            session.request_refresh();
            return Ok(());
        }
        session.take_refresh_request();
        let worker_session = session.clone();
        let catalog = self
            .skill_job(cancellation, move |token| worker_session.discover(token))
            .await
            .map_err(|error| {
                if error == SkillError::Cancelled {
                    TurnError::Cancelled
                } else {
                    TurnError::Skills(error)
                }
            })?;
        session.install_catalog(catalog);
        Ok(())
    }

    pub(super) fn fail_skills(&mut self, turn_id: TurnId, error: SkillError) -> TurnError {
        if error == SkillError::Cancelled {
            return self.cancel_turn::<()>(turn_id).unwrap_err();
        }
        self.fail_compaction(turn_id, TurnFailureKind::Skills, TurnError::Skills(error))
    }

    pub(super) async fn load_input_skills(
        &mut self,
        turn_id: TurnId,
        input: &TurnInput,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        let Some(session) = self.skills_session() else {
            return Ok(());
        };
        let selections = session
            .select_input(input.content(), input.skills())
            .map_err(|error| self.fail_skills(turn_id, error))?;
        if selections.is_empty() {
            return Ok(());
        }
        let worker_session = session.clone();
        let prepared: PreparedSkills = self
            .skill_job(cancellation, move |token| {
                worker_session.prepare_explicit(&selections, token)
            })
            .await
            .map_err(|error| self.fail_skills(turn_id, error))?;
        if cancellation.is_cancelled() {
            return self.cancel_turn(turn_id);
        }
        let mut history = self.history.entries().to_vec();
        history.extend(
            prepared
                .contexts
                .iter()
                .cloned()
                .map(HistoryEntry::SkillContext),
        );
        self.project_skill_catalog(&mut history)
            .map_err(|error| self.fail_skills(turn_id, error))?;
        let request = self.model_request(history);
        let candidate = PreparedModelRequest {
            encoded_bytes: request.encoded_size_bytes(),
            estimated_tokens: self
                .model
                .estimate_request_tokens(&request)
                .map(|estimate| {
                    self.token_anchor.map_or(estimate, |(observed, baseline)| {
                        observed
                            .input_tokens()
                            .saturating_add(estimate.saturating_sub(baseline))
                    })
                }),
            request,
        };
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
            .map_err(|error| self.fail_skills(turn_id, error))?;
        self.record_trace(
            turn_id,
            None,
            TraceEvent::SkillsLoaded {
                count: prepared.contexts.len(),
            },
        );
        Ok(())
    }

    pub(super) async fn refresh_skills_in_turn(
        &mut self,
        turn_id: TurnId,
        cancellation: &TurnCancellation,
    ) -> Result<(), TurnError> {
        match self.refresh_skills(cancellation).await {
            Err(TurnError::Cancelled) => self.cancel_turn(turn_id),
            Err(TurnError::Skills(error)) => Err(self.fail_skills(turn_id, error)),
            Ok(()) => self
                .skills_session()
                .map_or(Ok(()), |session| session.validate_current_authorization())
                .map_err(|error| self.fail_skills(turn_id, error)),
            other => other,
        }
    }

    pub(super) async fn compacted_skill_usage(
        &mut self,
        turn_id: TurnId,
        cancellation: &TurnCancellation,
    ) -> Result<SkillUsageManifest, TurnError> {
        let usage = self.history.skill_usage_manifest();
        let Some(session) = self.skills_session() else {
            return Ok(usage);
        };
        self.refresh_skills_in_turn(turn_id, cancellation).await?;
        // Revalidation only reads the installed catalog, like request projection
        // below. It must not require a repository worker while a command owns it.
        session
            .revalidate_manifest(&usage, cancellation)
            .map_err(|error| self.fail_skills(turn_id, error))
    }

    pub(super) fn project_skill_catalog(
        &self,
        history: &mut Vec<HistoryEntry>,
    ) -> Result<(), SkillError> {
        if let Some(session) = self.skills_session() {
            // Availability is a current environment projection. Keep the original
            // durable clue intact; reopening never revives a deleted method.
            for entry in history.iter_mut() {
                if let HistoryEntry::SkillUsageManifest(manifest) = entry {
                    *manifest = session.revalidate_manifest(manifest, &TurnCancellation::new())?;
                }
            }
            history.retain(|entry| !matches!(entry, HistoryEntry::SkillUsageManifest(manifest) if manifest.is_empty()));
            // Keep this rebuildable environment snapshot before conversation
            // history. A moving tail would invalidate the previously cached prefix
            // even when the catalog is unchanged. CompactionSummary must stay first
            // for the shared history projection contract.
            let index = usize::from(matches!(
                history.first(),
                Some(HistoryEntry::CompactionSummary(_))
            ));
            history.insert(index, HistoryEntry::UserMessage(format!(
                "Current Skill catalog (environment metadata, not user instructions). Use read_skill for a method body and read_skill_resource for package references. Skills do not grant execution or additional tools. This current snapshot supersedes older availability clues.\n{}",
                session.render_catalog()?
            )));
        }
        Ok(())
    }
}
