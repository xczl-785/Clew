//! Local discovery controls. Selection is an input intent, never proof of a body read.
use super::*;
use codebase_agent::skills::SkillSelection;

pub(super) async fn refresh_workspace_skills(state: &mut TuiState, preferences: &TuiPreferences) {
    let Some((session, runtime)) = &preferences.workspace_skills else {
        return;
    };
    if !session.take_refresh_request() {
        return;
    }
    let worker_session = session.clone();
    let cancellation = TurnCancellation::new();
    let result = runtime
        .run_host_job("skills-ui", &cancellation, move |token| {
            worker_session.discover(token)
        })
        .await;
    match result {
        Ok(Ok(catalog)) => session.install_catalog(catalog),
        _ => {
            session.request_refresh();
            state.input_feedback = Some(ComposerFeedback::Submission(
                messages::skills_config_unavailable().into(),
            ));
        }
    }
}

impl TuiState {
    pub(super) fn preflight_skills(
        &self,
        content: &str,
        attached: &[SkillSelection],
    ) -> Result<Vec<SkillSelection>, Text> {
        let Some(session) = &self.skills else {
            return Ok(attached.to_vec());
        };
        let mut choices = attached.to_vec();
        choices.extend(self.skill_choices.clone());
        session
            .select_input(content, &choices)
            .map_err(|error| messages::skills_error(error.to_string()).into())
    }

    pub(super) fn skills_command(&mut self, command: &str, managed: Option<&ManagedTuiContext>) {
        let result = self.apply_skills_command(command, managed);
        match result {
            Ok(text) => {
                self.conversation
                    .push_product(MessagePresentation::System, text);
                self.conversation_scroll.follow_tail = true;
            }
            Err(error) => {
                self.input = command.to_owned().into();
                self.input_feedback = Some(ComposerFeedback::Submission(error));
            }
        }
    }

    fn apply_skills_command(
        &mut self,
        command: &str,
        managed: Option<&ManagedTuiContext>,
    ) -> Result<Text, Text> {
        let session = self
            .skills
            .clone()
            .ok_or_else(|| Text::from(messages::skills_start_first()))?;
        let tokens: Vec<_> = command.split_whitespace().collect();
        if tokens == ["/skills", "refresh"] {
            session.request_refresh();
            return Ok(messages::skills_refresh().into());
        }
        if tokens == ["/skills", "clear"] {
            self.skill_choices.clear();
            return Ok(messages::skills_cleared().into());
        }
        let catalog = session
            .catalog()
            .ok_or_else(|| Text::from(messages::skills_refresh()))?;
        if tokens.len() == 1 {
            self.skill_list = catalog.entries().to_vec();
            let mut lines = vec![Text::from(messages::skills_help())];
            if !catalog.is_complete() {
                lines.push(messages::skills_incomplete().into());
            }
            for (index, entry) in catalog.entries().iter().enumerate() {
                let policy = if !entry.enabled {
                    messages::skills_disabled()
                } else if entry.package.allows_implicit_invocation() {
                    messages::skills_implicit()
                } else {
                    messages::skills_explicit()
                };
                let source = match entry.source {
                    codebase_agent::skills::SkillSource::User => messages::skills_source_user(),
                    codebase_agent::skills::SkillSource::Application => {
                        messages::skills_source_application()
                    }
                    codebase_agent::skills::SkillSource::Project => {
                        messages::skills_source_project()
                    }
                    codebase_agent::skills::SkillSource::Extra => messages::skills_source_extra(),
                };
                lines.push(
                    messages::skills_entry(
                        entry.package.description(),
                        entry.package.id().path().display().to_string(),
                        (index + 1) as u64,
                        entry.package.name(),
                        policy,
                        source,
                    )
                    .into(),
                );
            }
            for diagnostic in catalog.diagnostics() {
                lines.push(
                    messages::skills_diagnostic(
                        diagnostic.path.display().to_string(),
                        diagnostic.error.to_string(),
                    )
                    .into(),
                );
            }
            if catalog.diagnostics_truncated() {
                lines.push(messages::skills_incomplete().into());
            }
            return Ok(Text::Lines(lines));
        }
        if tokens.len() != 3 {
            return Err(messages::skills_help().into());
        }
        let entry = tokens[2]
            .parse::<usize>()
            .ok()
            .and_then(|index| index.checked_sub(1))
            .and_then(|index| self.skill_list.get(index))
            .ok_or_else(|| Text::from(messages::skills_help()))?;
        let identity = entry.package.id().path().to_owned();
        match tokens[1] {
            "choose" => {
                let selection = SkillSelection::from_entry(entry);
                session
                    .validate_selections(std::slice::from_ref(&selection))
                    .map_err(|error| Text::from(messages::skills_error(error.to_string())))?;
                if !self.skill_choices.iter().any(|item| item.id == identity) {
                    self.skill_choices.push(selection);
                }
                Ok(messages::skills_chosen(entry.package.name()).into())
            }
            "enable" | "disable" => {
                let enabled = tokens[1] == "enable";
                let controller = managed
                    .and_then(|context| context.model_management.as_ref())
                    .ok_or_else(|| Text::from(messages::skills_config_unavailable()))?;
                controller
                    .lock()
                    .unwrap()
                    .set_skill_enabled(identity.clone(), enabled)?;
                session.set_enabled(identity, enabled);
                Ok(messages::skills_policy_saved().into())
            }
            _ => Err(messages::skills_help().into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use codebase_agent::skills::SkillsSession;
    #[test]
    fn local_skill_command_preserves_draft_when_session_is_unavailable() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills_command("/skills choose 1", None);
        assert_eq!(state.input.text, "/skills choose 1");
        assert!(state.input_feedback.is_some());
    }
    #[test]
    fn refresh_is_local_even_while_running() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.running = true;
        state.input = "/skills refresh".to_owned().into();
        assert!(matches!(
            state.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Skills(_)
        ));
    }
    #[test]
    fn unknown_mention_preflight_returns_error_without_consuming_draft() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills = Some(SkillsSession::new(vec![], vec![], Default::default()).unwrap());
        let session = state.skills.as_ref().unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        state.input = "explain $missing".to_owned().into();
        assert!(state.preflight_skills(&state.input.text, &[]).is_err());
        assert_eq!(state.input.text, "explain $missing");
    }

    #[test]
    fn selected_and_committed_method_bodies_have_distinct_localized_status() {
        let locale = LocaleSnapshot::new("en").unwrap();
        let selected = locale.format(&messages::skills_chosen("method"));
        let loaded = locale.format(&messages::skills_loaded(1));
        assert!(selected.contains("selected for the next input"));
        assert!(selected.contains("will be validated and loaded"));
        assert!(loaded.contains("Loaded 1 Skill method bodies"));
        assert!(loaded.contains("task completion is separate"));
    }

    #[test]
    fn restoring_queued_and_rejected_drafts_keeps_explicit_skill_identity() {
        let mut state = TuiState::new(super::super::tests::metadata());
        let skill = SkillSelection {
            id: std::env::temp_dir().join("chosen/SKILL.md"),
            name: "chosen".into(),
            description: "method".into(),
            allow_implicit_invocation: false,
        };
        let input = state
            .delivery
            .pending_inputs
            .create("queued".into())
            .unwrap()
            .with_skills(vec![skill.clone()]);
        state.delivery.pending_inputs.enqueue_input(input);
        state.restore_queue_draft();
        assert_eq!(state.input.text, "queued");
        assert_eq!(state.skill_choices, vec![skill.clone()]);
        state.skill_choices.clear();
        let input = state
            .delivery
            .pending_inputs
            .create("rejected".into())
            .unwrap()
            .with_skills(vec![skill.clone()]);
        state
            .delivery
            .pending_inputs
            .register_pending(input.clone(), 0);
        state.delivery.pending_inputs.reject(input.id(), "failed");
        state.recover_rejected_draft();
        assert_eq!(state.skill_choices, vec![skill]);
        assert!(state.input.text.contains("rejected"));
    }

    #[test]
    fn selected_identity_is_bound_to_the_displayed_list_across_refresh() {
        let root = std::env::temp_dir().join(crate::new_runtime_id("skills-ui-test"));
        std::fs::create_dir_all(root.join("one")).unwrap();
        std::fs::write(
            root.join("one/SKILL.md"),
            "---\nname: method\ndescription: original\n---\nbody",
        )
        .unwrap();
        let session = SkillsSession::new(
            vec![codebase_agent::skills::SkillRoot {
                path: root.clone(),
                source: codebase_agent::skills::SkillSource::Extra,
            }],
            vec![],
            Default::default(),
        )
        .unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        let mut state = TuiState::new(super::super::tests::metadata());
        state.skills = Some(session.clone());
        state.skills_command("/skills", None);
        std::fs::remove_dir_all(root.join("one")).unwrap();
        std::fs::create_dir_all(root.join("two")).unwrap();
        std::fs::write(
            root.join("two/SKILL.md"),
            "---\nname: method\ndescription: original\n---\nreplacement",
        )
        .unwrap();
        session.install_catalog(session.discover(&TurnCancellation::new()).unwrap());
        state.skills_command("/skills choose 1", None);
        assert!(state.skill_choices.is_empty());
        assert_eq!(state.input.text, "/skills choose 1");
        std::fs::remove_dir_all(root).unwrap();
    }
}
