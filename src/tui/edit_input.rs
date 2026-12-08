//! The composer stages text. The session writer owns the exact durable edit
//! anchor, acceptance receipt and effective history.
use super::*;
use crate::application_host::SteerPort;
use codebase_agent::skills::SkillSelection;
use codebase_agent::{EditInputAnchor, EditInputDraft, EditRequest, ThreadReadHandle, TurnId};
type Check = tokio::task::JoinHandle<Result<(), &'static str>>;

pub(super) struct Query {
    read: tokio::task::JoinHandle<Result<Option<EditInputDraft>, codebase_agent::EditError>>,
    pub(super) visible: bool,
}

enum Submission {
    Editing,
    Checking(EditRequest, Option<TurnId>, Check),
    Ready(EditRequest, Option<TurnId>),
    WaitingStop(EditRequest),
    InFlight {
        operation_id: String,
        input_id: String,
    },
    Unconfirmed,
}

pub(super) struct Draft {
    ordinary: InputEditor,
    unbound_skills: Vec<SkillSelection>,
    anchor: EditInputAnchor,
    pub(super) image_count: usize,
    unavailable_images: bool,
    submission: Submission,
}

impl Draft {
    pub(super) fn begin(state: &mut TuiState, target: EditInputDraft) {
        state.finish_paste_burst();
        let mut editor = InputEditor::from(target.text);
        let unbound_skills = editor.bind_existing_skills(target.skills);
        let ordinary = std::mem::replace(&mut state.input, editor);
        state.reset_selection_for_view();
        state.reset_slash_completion();
        state.sync_skill_popup();
        state.skill_popup.dismiss();
        state.sync_file_popup();
        state.file_popup.dismiss();
        state.edit_input = Some(Self {
            ordinary,
            unbound_skills,
            anchor: target.anchor,
            image_count: target.attachments.len(),
            unavailable_images: !target.unavailable_indexes.is_empty(),
            submission: Submission::Editing,
        });
    }

    pub(super) fn restore_ordinary(state: &mut TuiState) {
        state.reset_selection_for_view();
        let draft = state.edit_input.take().expect("editing last sent input");
        state.input = draft.ordinary;
        state.reset_slash_completion();
    }

    pub(super) fn recovered_ordinary(state: &mut TuiState) -> &mut InputEditor {
        match &mut state.edit_input {
            Some(draft) => &mut draft.ordinary,
            None => &mut state.input,
        }
    }

    pub(super) fn sending(&self) -> bool {
        !matches!(self.submission, Submission::Editing)
    }

    pub(super) fn stopping(&self) -> bool {
        matches!(self.submission, Submission::WaitingStop(_))
    }

    pub(super) fn status(&self) -> Option<codebase_agent::i18n::Message> {
        match self.submission {
            Submission::Editing => None,
            Submission::WaitingStop(_) => Some(messages::edit_input_waiting_stop()),
            Submission::Unconfirmed => Some(messages::edit_input_unconfirmed()),
            _ => Some(messages::edit_input_working()),
        }
    }

    fn matches_operation(&self, operation: &str, input: &str) -> bool {
        matches!(&self.submission, Submission::InFlight { operation_id, input_id }
            if operation_id == operation && input_id == input)
    }
}

impl TuiState {
    pub(super) fn composer_is_editable(&self) -> bool {
        !self.edit_query.as_ref().is_some_and(|query| query.visible)
            && self
                .edit_input
                .as_ref()
                .map_or(!self.running || self.delivery.steering_enabled, |draft| {
                    !draft.sending()
                })
    }
}

fn feedback(state: &mut TuiState, message: impl Into<Text>) {
    state.report_input_feedback(ComposerFeedback::Submission(message.into()));
}

fn error(state: &mut TuiState, code: &str) {
    feedback(
        state,
        match code {
            "edit_target_changed" => messages::edit_input_stale(),
            "edit_attachment_unavailable" => messages::edit_input_attachment_unavailable(),
            "model_images_unsupported" => messages::edit_input_images_unsupported(),
            "edit_pending_turn" | "approval_pending_or_turn_closed" => messages::edit_input_busy(),
            _ => messages::edit_input_failed(code.to_owned()),
        },
    );
}

pub(super) fn no_source(state: &mut TuiState) {
    feedback(state, messages::edit_input_no_source());
}

pub(super) fn open(state: &mut TuiState, source: Option<&ThreadReadHandle>) {
    let Some(source) = source.cloned() else {
        no_source(state);
        return;
    };
    if state.edit_query.is_some() || state.edit_input.is_some() {
        return;
    }
    state.finish_paste_burst();
    state.edit_query = Some(Query {
        read: tokio::task::spawn_blocking(move || source.edit_draft(None)),
        visible: true,
    });
}

pub(super) fn confirm(
    state: &mut TuiState,
    source: Option<&ThreadReadHandle>,
    active: Option<TurnId>,
    supports_images: bool,
) {
    let Some(source) = source.cloned() else {
        no_source(state);
        return;
    };
    let Some(draft) = state.edit_input.as_ref() else {
        return;
    };
    if draft.sending() {
        return;
    }
    if state.running && (active.is_none() || state.activity.cancellation_requested) {
        error(state, "edit_pending_turn");
        return;
    }
    if let Some(reason) = state.submission_blocked.clone() {
        feedback(state, reason);
        return;
    }
    if draft.unavailable_images {
        error(state, "edit_attachment_unavailable");
        return;
    }
    if !supports_images && draft.image_count != 0 {
        error(state, "model_images_unsupported");
        return;
    }
    let text = state.input.expanded_text();
    if text.len() > 128 * 1024 {
        error(state, "edit_invalid_input");
        return;
    }
    let mut selections = state.input.skill_selections();
    selections.extend_from_slice(&draft.unbound_skills);
    if let Some(session) = &state.skills {
        selections = match session.select_input(&text, &selections) {
            Ok(selections) => selections,
            Err(err) => {
                feedback(state, messages::skills_error(err.to_string()));
                return;
            }
        };
    }
    let request = EditRequest {
        anchor: draft.anchor.clone(),
        operation_id: crate::new_runtime_id("edit"),
        input_id: crate::new_runtime_id("edit-input"),
        text,
        retained_indexes: (0..draft.image_count).collect(),
        images: Vec::new(),
        skills: Some(selections),
    };
    let anchor = request.anchor.clone();
    let check = tokio::task::spawn_blocking(move || {
        let draft = source
            .edit_draft(Some(&anchor))
            .map_err(|err| err.code())?
            .ok_or("edit_target_changed")?;
        if !draft.unavailable_indexes.is_empty() {
            return Err("edit_attachment_unavailable");
        }
        Ok(())
    });
    state.edit_input.as_mut().expect("edit draft").submission =
        Submission::Checking(request, active, check);
}

pub(super) fn work_pending(state: &TuiState) -> bool {
    state.edit_query.is_some()
        || state.edit_input.as_ref().is_some_and(|draft| {
            matches!(
                draft.submission,
                Submission::Checking(..) | Submission::Ready(..)
            )
        })
}

pub(super) fn service(state: &mut TuiState, active: Option<(&SteerPort, &EscapePort)>) -> bool {
    let mut changed = false;
    if state
        .edit_query
        .as_ref()
        .is_some_and(|query| query.read.is_finished())
    {
        let query = state.edit_query.take().expect("ready edit query");
        if query.visible {
            match query.read.now_or_never() {
                Some(Ok(Ok(Some(draft)))) => Draft::begin(state, draft),
                Some(Ok(Ok(None))) => no_source(state),
                Some(Ok(Err(err))) => error(state, err.code()),
                _ => error(state, "edit_storage_unavailable"),
            }
            changed = true;
        }
    }
    let Some(draft) = &mut state.edit_input else {
        return changed;
    };
    if matches!(&draft.submission, Submission::Checking(_, _, task) if task.is_finished()) {
        let Submission::Checking(request, expected, task) =
            std::mem::replace(&mut draft.submission, Submission::Editing)
        else {
            unreachable!("ready edit validation")
        };
        match task.now_or_never() {
            Some(Ok(Ok(()))) => draft.submission = Submission::Ready(request, expected),
            Some(Ok(Err(code))) => error(state, code),
            _ => error(state, "edit_storage_unavailable"),
        };
        changed = true;
    }
    // The old in-process driver is still the only borrower. Only a validated
    // edit of the matching live turn can ask this driver to stop.
    if let Some((steer, stop)) = active
        && let Some(current) = steer.active_turn_id()
        && let Some(draft) = &mut state.edit_input
        && matches!(draft.submission, Submission::Ready(..))
    {
        let Submission::Ready(request, expected) =
            std::mem::replace(&mut draft.submission, Submission::Editing)
        else {
            unreachable!("ready edit")
        };
        if let Some(reason) = state.submission_blocked.clone() {
            feedback(state, reason);
        } else if expected == Some(current) && stop.interrupt_if_no_ask() {
            draft.submission = Submission::WaitingStop(request);
        } else {
            error(state, "edit_pending_turn");
        }
        changed = true;
    }
    changed
}

pub(super) fn take_request(state: &mut TuiState) -> Option<EditRequest> {
    let draft = state.edit_input.as_mut()?;
    if !matches!(
        draft.submission,
        Submission::Ready(..) | Submission::WaitingStop(_)
    ) {
        return None;
    }
    let (Submission::Ready(request, _) | Submission::WaitingStop(request)) =
        std::mem::replace(&mut draft.submission, Submission::Editing)
    else {
        unreachable!("admitted edit")
    };
    draft.submission = Submission::InFlight {
        operation_id: request.operation_id.clone(),
        input_id: request.input_id.clone(),
    };
    Some(request)
}

pub(super) fn admission_failed(state: &mut TuiState, request: &EditRequest, reason: Text) {
    let Some(draft) = &mut state.edit_input else {
        return;
    };
    if draft.matches_operation(&request.operation_id, &request.input_id) {
        draft.submission = Submission::Editing;
        feedback(state, reason);
    }
}

pub(super) fn finish_unconfirmed(state: &mut TuiState, operation: &str, input: &str) {
    rejected(state, operation, input, "", true);
}

pub(super) fn committed(
    state: &mut TuiState,
    receipt: codebase_agent::EditReceipt,
    retained: Vec<RestoredConversationEntry>,
) {
    if !state
        .edit_input
        .as_ref()
        .is_some_and(|draft| draft.matches_operation(&receipt.operation_id, &receipt.input_id))
    {
        return;
    }
    Draft::restore_ordinary(state);
    // Rebuild the view from the durable prefix (not a display index). The
    // subsequent observations draw the new input and every retained live fact.
    let mut conversation = Conversation::default();
    project_restored_conversation(&mut conversation, &retained, true);
    state.delivery.pending_inputs.forget_display_positions();
    state.conversation = conversation;
    state.conversation_layout = ConversationLayoutCache::default();
    state.return_to_latest();
    state.active_group = None;
    state.active_answer = None;
}

pub(super) fn rejected(
    state: &mut TuiState,
    operation: &str,
    input: &str,
    code: &str,
    unknown: bool,
) {
    let Some(draft) = &mut state.edit_input else {
        return;
    };
    if !draft.matches_operation(operation, input) {
        return;
    }
    draft.submission = if unknown {
        Submission::Unconfirmed
    } else {
        Submission::Editing
    };
    if unknown {
        feedback(state, messages::edit_input_unconfirmed());
    } else {
        error(state, code);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{Terminal, backend::TestBackend};

    fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
        Event::Key(KeyEvent::new(code, modifiers))
    }

    fn skill(name: &str) -> SkillSelection {
        SkillSelection {
            id: PathBuf::from(format!("/synthetic/{name}/SKILL.md")),
            name: name.to_owned(),
            description: String::new(),
            allow_implicit_invocation: false,
        }
    }

    fn target(text: &str, skills: Vec<SkillSelection>, image_count: usize) -> EditInputDraft {
        EditInputDraft {
            anchor: EditInputAnchor {
                sequence: 8,
                input_id: "old-input".to_owned(),
                session_id: "old-session".to_owned(),
                turn_id: 4,
            },
            text: text.to_owned(),
            skills,
            attachments: (0..image_count)
                .map(|index| codebase_agent::user_image::ImageAttachmentRef {
                    id: format!("{index:064x}"),
                    mime: "image/png".to_owned(),
                    width: 1,
                    height: 1,
                    byte_len: 80,
                })
                .collect(),
            unavailable_indexes: Vec::new(),
        }
    }

    #[test]
    fn last_message_edit_keeps_the_ordinary_buffer_and_escape_is_not_stop() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.managed_commands = true;
        state.running = true;
        state.delivery.steering_enabled = true;
        state.input.insert("before ");
        state.input.insert_skill(7..7, skill("method"));
        state.input.insert(" then ");
        state
            .input
            .insert_paste("一\ntwo\nthree", |_, _| "[pasted]".to_owned());
        state.input.begin_selection(0, 1);
        state.input.extend_selection(1);
        let selected = state.input.selection_range();
        state.input.cursor_byte = 1;
        state.input.viewport_row = 2;
        state.input.preferred_column = Some(3);
        let raw = state.input.text.clone();
        let expanded = state.input.expanded_text();
        assert!(matches!(
            state.handle_event(key(KeyCode::Up, KeyModifiers::ALT)),
            UiAction::OpenEdit
        ));

        let bound = skill("original");
        let detached = skill("also-attached");
        let history = "exact $original body\n第三行 ".to_owned();
        Draft::begin(
            &mut state,
            target(&history, vec![bound.clone(), detached.clone()], 2),
        );
        assert_eq!(state.input.expanded_text(), history);
        assert_eq!(state.input.skill_selections(), vec![bound]);
        assert_eq!(
            &state.edit_input.as_ref().unwrap().unbound_skills,
            &[detached]
        );
        assert!(!state.escape_cancels_turn());
        state.handle_event(Event::Paste("local changes".to_owned()));
        assert!(matches!(
            state.handle_event(key(KeyCode::Esc, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.edit_input.is_none());
        assert!(state.running);
        assert!(!state.activity.cancellation_requested);
        assert_eq!(state.input.text, raw);
        assert_eq!(state.input.expanded_text(), expanded);
        assert_eq!(state.input.cursor_byte, 1);
        assert_eq!(state.input.selection_range(), selected);
        assert_eq!(state.input.viewport_row, 2);
        assert_eq!(state.input.preferred_column, Some(3));
        assert_eq!(state.input.skill_selections(), vec![skill("method")]);
    }

    #[test]
    fn last_message_edit_enter_never_becomes_slash_command_steer_or_queue() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.managed_commands = true;
        state.delivery.steering_enabled = true;
        state.running = true;
        Draft::begin(&mut state, target("/compact", Vec::new(), 0));
        assert!(state.slash_suggestions().is_empty());
        assert!(matches!(
            state.handle_event(key(KeyCode::Tab, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        assert!(state.delivery.pending_inputs.queued().is_empty());
        assert!(matches!(
            state.handle_event(key(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::ConfirmEdit
        ));
        state.edit_input.as_mut().unwrap().submission = Submission::Unconfirmed;
        assert!(matches!(
            state.handle_event(key(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::Continue
        ));
        state.handle_event(Event::Paste("late paste".to_owned()));
        assert_eq!(state.input.expanded_text(), "/compact");
    }

    async fn settle(state: &mut TuiState) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                service(state, None);
                if state.edit_query.is_none()
                    && !state
                        .edit_input
                        .as_ref()
                        .is_some_and(|draft| matches!(draft.submission, Submission::Checking(..)))
                {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .unwrap();
    }

    #[derive(Clone, Default)]
    struct ImageProbe(Arc<Mutex<Vec<usize>>>);

    impl Model for ImageProbe {
        fn supports_user_images(&self) -> bool {
            true
        }

        async fn sample(
            &mut self,
            request: codebase_agent::ModelRequest,
        ) -> Result<codebase_agent::ModelResponse, codebase_agent::ModelError> {
            let latest_images = request
                .history()
                .iter()
                .rev()
                .find_map(|item| match item {
                    codebase_agent::HistoryEntry::UserMessageWithImages { attachments, .. } => {
                        Some(attachments.len())
                    }
                    codebase_agent::HistoryEntry::UserMessage(_) => Some(0),
                    _ => None,
                })
                .unwrap_or(0);
            self.0.lock().unwrap().push(latest_images);
            Ok(codebase_agent::ModelResponse::final_text("image receipt"))
        }
    }

    fn pixel(value: u8) -> codebase_agent::user_image::PreparedUserImage {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[value, 50, 130])
                .unwrap();
        }
        codebase_agent::user_image::PreparedUserImage::prepare(&bytes).unwrap()
    }

    #[tokio::test]
    async fn last_message_edit_retains_every_persisted_image_or_refuses_before_send() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repository");
        std::fs::create_dir(&repo).unwrap();
        let repository = codebase_agent::RepositoryBinding::new(&repo).unwrap();
        let catalog = ConversationCatalog::at(temp.path().join("data"), repository).unwrap();
        let store = catalog.create("edit-images").unwrap();
        let path = store.path().to_owned();
        let model = ImageProbe::default();
        let probe = model.clone();
        let mut agent = Agent::new(
            model,
            codebase_agent::AgentLimits::new(4, 65_536).unwrap(),
            codebase_agent::SessionIdentity::new("edit-images", "tui-owner").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let images = vec![pixel(75), pixel(170)];
        let references = images
            .iter()
            .map(|image| image.reference().clone())
            .collect::<Vec<_>>();
        agent
            .run_turn_with_steering(
                codebase_agent::TurnInput::with_attachments("original", "", images).unwrap(),
                &TurnCancellation::new(),
            )
            .await
            .unwrap();
        let mut port = SessionPort::new(agent);
        let source = port.thread_read_handle().unwrap();
        let mut metadata = super::super::tests::metadata();
        metadata.thread_id = "edit-images".to_owned();
        metadata.session_id = "tui-owner".to_owned();
        let mut state = TuiState::new(metadata);
        state.locale = LocaleSnapshot::new("en").unwrap();
        state.delivery.steering_enabled = true;
        state.input = "unsent draft".to_owned().into();

        // With a readable authoritative draft, opening then Esc does not
        // accept the late load or allow the original draft to become the edit.
        open(&mut state, Some(&source));
        assert!(!state.escape_cancels_turn());
        state.handle_event(key(KeyCode::Esc, KeyModifiers::NONE));
        settle(&mut state).await;
        assert!(state.edit_input.is_none());
        assert_eq!(state.input.expanded_text(), "unsent draft");

        open(&mut state, Some(&source));
        settle(&mut state).await;
        assert!(state.input.text.is_empty());
        assert_eq!(state.edit_input.as_ref().unwrap().image_count, 2);
        assert!(matches!(
            state.handle_event(key(KeyCode::Enter, KeyModifiers::NONE)),
            UiAction::ConfirmEdit
        ));
        confirm(&mut state, Some(&source), None, true);
        settle(&mut state).await;
        let request = take_request(&mut state).unwrap();
        assert_eq!(request.retained_indexes, [0, 1]);
        assert_ne!(request.input_id, "original");
        state.begin_task(false);
        let (turn, observations, _, _) = port.start(TurnRequest::Edit(request));
        let result = turn.await;
        while let Some(Some(event)) = observations.next().now_or_never() {
            state.observe(event);
        }
        let TurnCompletion::Regular(result) = result else {
            panic!("edit turn must be regular");
        };
        assert!(result.is_ok());
        state.finish_turn(result);
        assert!(state.edit_input.is_none());
        assert_eq!(state.input.expanded_text(), "unsent draft");
        assert_eq!(
            source.edit_draft(None).unwrap().unwrap().attachments,
            references
        );
        assert_eq!(*probe.0.lock().unwrap(), [2, 2]);
        assert!(
            state
                .conversation
                .messages
                .iter()
                .any(|message| message.source.contains("[2 image attachments]"))
        );

        open(&mut state, Some(&source));
        settle(&mut state).await;
        // A live change after the draft was shown is covered by the last
        // preflight, not only by the original candidate query.
        let blob = path.with_extension("images").join(&references[0].id);
        std::fs::remove_file(blob).unwrap();
        let before = std::fs::read(&path).unwrap();
        confirm(&mut state, Some(&source), None, true);
        settle(&mut state).await;
        assert!(take_request(&mut state).is_none());
        assert!(
            state
                .public_feedback()
                .contains("original image is unavailable")
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(*probe.0.lock().unwrap(), [2, 2]);
    }

    #[test]
    fn last_message_edit_marks_replacement_and_original_images_in_real_layout() {
        let mut state = TuiState::new(super::super::tests::metadata());
        state.locale = LocaleSnapshot::new("en").unwrap();
        state.running = true;
        Draft::begin(&mut state, target("original body", Vec::new(), 2));
        for (width, height) in [(40, 14), (90, 26)] {
            let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
            terminal
                .draw(|frame| rendering::draw(frame, &mut state))
                .unwrap();
            let screen = terminal
                .backend()
                .buffer()
                .content()
                .iter()
                .map(|cell| cell.symbol())
                .collect::<String>();
            assert!(screen.contains("Editing"));
            assert!(screen.contains("2 original images"), "{screen}");
            assert!(screen.contains("original body"));
            assert!(screen.contains("Esc cancel"));
            if width >= 90 {
                assert!(screen.contains("stop and resend"));
                assert!(screen.contains("Files stay unchanged"));
            }
        }
    }
}
