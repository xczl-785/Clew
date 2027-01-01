//! Confirming an edit appends one replacement input. The original timeline,
//! attachments and accounting facts remain in the physical journal.
use super::*;
use std::borrow::Cow;
use std::fs::TryLockError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EditInputAnchor {
    pub sequence: u64,
    pub input_id: String,
    pub session_id: String,
    pub turn_id: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditInputDraft {
    pub anchor: EditInputAnchor,
    pub text: String,
    pub attachments: Vec<ImageAttachmentRef>,
    pub unavailable_indexes: Vec<usize>,
    #[serde(skip)]
    pub skills: Vec<crate::skills::SkillSelection>,
}

#[derive(Debug, Clone)]
pub struct EditRequest {
    pub operation_id: String,
    pub input_id: String,
    pub anchor: EditInputAnchor,
    pub text: String,
    pub retained_indexes: Vec<usize>,
    pub images: Vec<crate::user_image::PreparedUserImage>,
    /// Explicit choices from the same normal Skill resolver as ordinary input.
    pub skills: Option<Vec<crate::skills::SkillSelection>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EditReceipt {
    pub operation_id: String,
    pub input_id: String,
    pub sequence: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditError {
    InvalidSource,
    TargetChanged,
    NotSupported,
    PendingTurn,
    AttachmentUnavailable,
    InvalidInput,
    ConflictingOperation,
    AlreadyCommitted,
    Storage,
}

impl EditError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidSource => "edit_invalid_source",
            Self::TargetChanged => "edit_target_changed",
            Self::NotSupported => "edit_not_supported",
            Self::PendingTurn => "edit_pending_turn",
            Self::AttachmentUnavailable => "edit_attachment_unavailable",
            Self::InvalidInput => "edit_invalid_input",
            Self::ConflictingOperation => "edit_conflicting_operation",
            Self::AlreadyCommitted => "edit_already_committed",
            Self::Storage => "edit_storage_unavailable",
        }
    }
}

pub(super) fn record_anchor(record: &ThreadRecord) -> Option<EditInputAnchor> {
    let input_id = match &record.event {
        ThreadEvent::UserMessageSubmitted { input_id, .. }
        | ThreadEvent::SkillUserMessageSubmitted { input_id, .. }
        | ThreadEvent::ImageUserMessageSubmitted { input_id, .. } => input_id,
        _ => return None,
    };
    if input_id.trim().is_empty() {
        return None;
    }
    Some(EditInputAnchor {
        sequence: record.sequence,
        input_id: input_id.clone(),
        session_id: record.session_id.clone()?,
        turn_id: record.turn_id?,
    })
}

fn user_input(record: &ThreadRecord) -> bool {
    matches!(
        record.event,
        ThreadEvent::UserMessage { .. }
            | ThreadEvent::UserMessageSubmitted { .. }
            | ThreadEvent::SkillUserMessageSubmitted { .. }
            | ThreadEvent::ImageUserMessageSubmitted { .. }
    )
}

/// The latest durable human input; a legacy input lacking an ID cannot cause
/// the UI to expose the earlier identified input in its place.
pub(super) fn last_anchor(records: &[ThreadRecord]) -> Option<EditInputAnchor> {
    record_anchor(records.iter().rev().find(|record| user_input(record))?)
}

fn open_ordinary_scope(record: &ThreadRecord, anchor: &EditInputAnchor) -> bool {
    matches!(record.event, ThreadEvent::TurnStarted { task_kind, .. } if task_kind.is_regular())
        && record.session_id.as_deref() == Some(&anchor.session_id)
        && record.turn_id == Some(anchor.turn_id)
}

/// A physical sequence identifies a fact, not a Vec index. Never renumber
/// retained facts; other windows may still hold exact durable anchors.
pub(super) fn effective_records(
    records: &[ThreadRecord],
) -> Result<Cow<'_, [ThreadRecord]>, ThreadStoreError> {
    if !records.iter().any(|record| {
        matches!(
            record.event,
            ThreadEvent::InputReplacement { .. } | ThreadEvent::TurnRevised
        )
    }) {
        return Ok(Cow::Borrowed(records));
    }
    let inherited_revision = records.first().is_some_and(|record| {
        matches!(
            record.event,
            ThreadEvent::ThreadCreated {
                fork_origin: Some(_),
                ..
            }
        )
    });
    let mut effective = Vec::with_capacity(records.len());
    let mut operations = HashSet::new();
    let mut observed_inputs = HashSet::new();
    for record in records {
        if matches!(record.event, ThreadEvent::TurnRevised) {
            // Runtime never appends this on a source. A materialized fork may
            // carry the effective prefix closure of its edited ancestor.
            if !inherited_revision {
                return Err(ThreadStoreError::InvalidRecord);
            }
            effective.push(record.clone());
            continue;
        }
        let ThreadEvent::InputReplacement {
            anchor,
            operation_id,
            input_id,
            content,
            image_attachments,
            selections,
            sampled_model_context,
        } = &record.event
        else {
            if let Some(input) = record_anchor(record) {
                observed_inputs.insert(input.input_id);
            }
            effective.push(record.clone());
            continue;
        };
        if !valid_operation_id(operation_id)
            || !valid_operation_id(input_id)
            || !operations.insert(operation_id.as_str())
            || !observed_inputs.insert(input_id.clone())
            || (content.trim().is_empty() && image_attachments.is_empty())
            || image_attachments.len() > crate::user_image::MAX_IMAGES_PER_INPUT
            || image_attachments
                .iter()
                .any(|reference| !reference.is_valid())
            || record.step_id.is_some()
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        if record
            .session_id
            .as_ref()
            .is_none_or(|id| id.trim().is_empty())
            || record.turn_id.is_none_or(|turn| turn == 0)
            || (record.session_id.as_deref() == Some(&anchor.session_id)
                && record.turn_id == Some(anchor.turn_id))
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        images::validate_event(&record.event)?;
        let mut new_start = record.clone();
        new_start.event = ThreadEvent::TurnStarted {
            task_kind: crate::TaskKind::Regular,
            sampled_model_context: sampled_model_context.clone(),
        };
        cut_before_input(&mut effective, anchor).map_err(|_| ThreadStoreError::InvalidRecord)?;
        let mut input = record.clone();
        input.event = submitted_event(
            input_id.clone(),
            content.clone(),
            image_attachments.clone(),
            selections.clone(),
        );
        effective.push(new_start);
        effective.push(input);
    }
    Ok(Cow::Owned(effective))
}

fn cut_before_input(
    effective: &mut Vec<ThreadRecord>,
    anchor: &EditInputAnchor,
) -> Result<(), EditError> {
    let (index, start, first) = locate(effective, anchor)?;
    if first {
        effective.truncate(start);
    } else {
        let mut revised = effective[index].clone();
        revised.event = ThreadEvent::TurnRevised;
        effective.truncate(index);
        effective.push(revised);
    }
    Ok(())
}

fn locate(
    records: &[ThreadRecord],
    anchor: &EditInputAnchor,
) -> Result<(usize, usize, bool), EditError> {
    let (index, input) = records
        .iter()
        .enumerate()
        .rfind(|(_, record)| user_input(record))
        .ok_or(EditError::TargetChanged)?;
    if record_anchor(input).as_ref() != Some(anchor) {
        return Err(EditError::TargetChanged);
    }
    let start = records[..index]
        .iter()
        .rposition(|record| matches!(record.event, ThreadEvent::TurnStarted { .. }))
        .ok_or(EditError::NotSupported)?;
    if !open_ordinary_scope(&records[start], anchor) {
        return Err(EditError::NotSupported);
    }
    let first = !records[(start + 1)..index].iter().any(user_input);
    Ok((index, start, first))
}

fn submitted_event(
    input_id: String,
    content: String,
    image_attachments: Vec<ImageAttachmentRef>,
    selections: Vec<crate::skills::SkillSelection>,
) -> ThreadEvent {
    if !image_attachments.is_empty() {
        ThreadEvent::ImageUserMessageSubmitted {
            input_id,
            content,
            image_attachments,
            selections,
        }
    } else if !selections.is_empty() {
        ThreadEvent::SkillUserMessageSubmitted {
            input_id,
            content,
            selections,
        }
    } else {
        ThreadEvent::UserMessageSubmitted { input_id, content }
    }
}

fn valid_operation_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'-' | b'_'))
}

/// A validated edit can cross the ordinary model preflight, but admission
/// remains scoped to the same writer and the exact next durable sequence.
pub(crate) struct PreparedEdit {
    pub(crate) input: crate::TurnInput,
    anchor: EditInputAnchor,
    operation_id: String,
    sequence: u64,
    prefix: Vec<ThreadRecord>,
    history: InMemoryHistory,
}

fn input_parts(
    record: &ThreadRecord,
) -> Result<
    (
        &str,
        &[ImageAttachmentRef],
        &[crate::skills::SkillSelection],
    ),
    EditError,
> {
    match &record.event {
        ThreadEvent::UserMessageSubmitted { content, .. } => Ok((content, &[], &[])),
        ThreadEvent::SkillUserMessageSubmitted {
            content,
            selections,
            ..
        } => Ok((content, &[], selections)),
        ThreadEvent::ImageUserMessageSubmitted {
            content,
            image_attachments,
            selections,
            ..
        } => Ok((content, image_attachments, selections)),
        _ => Err(EditError::TargetChanged),
    }
}

pub(super) fn draft_from_bytes(
    path: &Path,
    bytes: &[u8],
    expected: Option<&EditInputAnchor>,
) -> Result<Option<EditInputDraft>, EditError> {
    let (raw, _) = parse_records(bytes).map_err(|_| EditError::Storage)?;
    draft_from_records(path, &raw, expected)
}

pub(super) fn draft_from_records(
    path: &Path,
    raw: &[ThreadRecord],
    expected: Option<&EditInputAnchor>,
) -> Result<Option<EditInputDraft>, EditError> {
    if header_origin(raw).is_some() {
        return Err(EditError::InvalidSource);
    }
    let records = effective_records(raw).map_err(|_| EditError::Storage)?;
    let Some(anchor) = last_anchor(&records) else {
        return if expected.is_some() {
            Err(EditError::TargetChanged)
        } else {
            Ok(None)
        };
    };
    if expected.is_some_and(|expected| &anchor != expected) {
        return Err(EditError::TargetChanged);
    }
    let (index, _, _) = locate(&records, &anchor)?;
    let (text, attachments, skills) = input_parts(&records[index])?;
    let unavailable_indexes = attachments
        .iter()
        .enumerate()
        .filter_map(|(index, attachment)| {
            images::read_blob(path, attachment)
                .is_err()
                .then_some(index)
        })
        .collect();
    Ok(Some(EditInputDraft {
        anchor,
        text: text.into(),
        attachments: attachments.to_vec(),
        unavailable_indexes,
        skills: skills.to_vec(),
    }))
}

pub(super) fn receipt_from_bytes(
    bytes: &[u8],
    operation_id: &str,
    input_id: &str,
) -> Result<Option<EditReceipt>, EditError> {
    if !valid_operation_id(operation_id) || !valid_operation_id(input_id) {
        return Err(EditError::InvalidInput);
    }
    let (raw, _) = parse_records(bytes).map_err(|_| EditError::Storage)?;
    receipt_from_records(&raw, operation_id, input_id)
}

pub(super) fn receipt_from_records(
    records: &[ThreadRecord],
    operation_id: &str,
    input_id: &str,
) -> Result<Option<EditReceipt>, EditError> {
    if !valid_operation_id(operation_id) || !valid_operation_id(input_id) {
        return Err(EditError::InvalidInput);
    }
    receipt_in(records, operation_id, input_id)
}

fn receipt_in(
    records: &[ThreadRecord],
    expected_operation: &str,
    expected_input: &str,
) -> Result<Option<EditReceipt>, EditError> {
    for record in records {
        if let ThreadEvent::InputReplacement {
            operation_id,
            input_id,
            ..
        } = &record.event
            && (operation_id == expected_operation || input_id == expected_input)
        {
            if operation_id != expected_operation || input_id != expected_input {
                return Err(EditError::ConflictingOperation);
            }
            return Ok(Some(EditReceipt {
                operation_id: operation_id.clone(),
                input_id: input_id.clone(),
                sequence: record.sequence,
            }));
        }
    }
    Ok(None)
}

fn read_records(path: &Path) -> Result<super::record::ParsedRecords, EditError> {
    let file = File::open(path).map_err(|_| EditError::Storage)?;
    if !file.metadata().is_ok_and(|metadata| metadata.is_file()) {
        return Err(EditError::Storage);
    }
    super::record::parse_reader(std::io::BufReader::new(file)).map_err(|_| EditError::Storage)
}

fn offline_lease(path: &Path) -> Result<File, EditError> {
    let lock_path = thread_lock_path(path);
    if fs::symlink_metadata(&lock_path).is_ok_and(|m| !m.file_type().is_file()) {
        return Err(EditError::InvalidSource);
    }
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)
        .map_err(|_| EditError::Storage)?;
    lock.try_lock_shared().map_err(|error| match error {
        TryLockError::WouldBlock => EditError::PendingTurn,
        TryLockError::Error(_) => EditError::Storage,
    })?;
    Ok(lock)
}

impl JsonlThreadStore {
    /// Cache routing only: the JSONL remains the source of the effective first input.
    pub fn has_edit_history_hint(path: &Path) -> bool {
        path.with_extension("edit-history").is_file()
    }

    pub fn effective_initial_input_for_catalog(path: &Path) -> Result<Option<String>, EditError> {
        let records = read_records(path)?.records;
        let records = effective_records(&records).map_err(|_| EditError::Storage)?;
        Ok(records.iter().find_map(|record| match &record.event {
            ThreadEvent::UserMessage { content }
            | ThreadEvent::UserMessageSubmitted { content, .. }
            | ThreadEvent::SkillUserMessageSubmitted { content, .. }
            | ThreadEvent::ImageUserMessageSubmitted { content, .. }
                if !content.trim().is_empty() =>
            {
                Some(content.clone())
            }
            _ => None,
        }))
    }

    pub fn offline_edit_draft(
        path: &Path,
        anchor: Option<&EditInputAnchor>,
    ) -> Result<Option<EditInputDraft>, EditError> {
        let _lock = offline_lease(path)?;
        crate::ConversationCatalog::ensure_resumable(path).map_err(|_| EditError::InvalidSource)?;
        draft_from_records(path, &read_records(path)?.records, anchor)
    }

    pub fn offline_edit_receipt(
        path: &Path,
        operation_id: &str,
        input_id: &str,
    ) -> Result<Option<EditReceipt>, EditError> {
        let _lock = offline_lease(path)?;
        if !valid_operation_id(operation_id) || !valid_operation_id(input_id) {
            return Err(EditError::InvalidInput);
        }
        receipt_in(&read_records(path)?.records, operation_id, input_id)
    }

    pub(crate) fn prepare_edit(&self, request: EditRequest) -> Result<PreparedEdit, EditError> {
        if self.subagent_origin.is_some() || self.active_turn.is_some() {
            return Err(EditError::PendingTurn);
        }
        if !valid_operation_id(&request.operation_id)
            || !valid_operation_id(&request.input_id)
            || request.input_id == request.anchor.input_id
        {
            return Err(EditError::InvalidInput);
        }
        let parsed = read_records(&self.path)?;
        let records = parsed.records;
        if records
            .iter()
            .map(|r| r.sequence)
            .max()
            .unwrap_or(0)
            .checked_add(1)
            != Some(self.next_sequence)
            || parsed.valid_length != parsed.total_length
        {
            return Err(EditError::Storage);
        }
        if receipt_in(&records, &request.operation_id, &request.input_id)?.is_some() {
            return Err(EditError::AlreadyCommitted);
        }
        if records.iter().any(|record| {
            record_anchor(record).is_some_and(|anchor| anchor.input_id == request.input_id)
        }) {
            return Err(EditError::ConflictingOperation);
        }
        let mut effective = effective_records(&records)
            .map_err(|_| EditError::Storage)?
            .into_owned();
        let (index, _, _) = locate(&effective, &request.anchor)?;
        let (old_text, old_images, selections) = input_parts(&effective[index])?;
        // Keep exact identities for preserved mentions and non-text structured
        // choices. Deleting a visible mention removes that choice; do not
        // trigger the old package in the edited request behind the user's back.
        let selections = match request.skills {
            Some(selections) => selections,
            None => retained_skill_choices(old_text, &request.text, selections),
        };
        let mut media = Vec::new();
        let mut previously = None;
        for index in request.retained_indexes {
            if previously.is_some_and(|value| index <= value) {
                return Err(EditError::InvalidInput);
            }
            previously = Some(index);
            let reference = old_images.get(index).ok_or(EditError::InvalidInput)?;
            media.push(
                images::read_blob(&self.path, reference)
                    .map_err(|_| EditError::AttachmentUnavailable)?,
            );
        }
        media.extend(request.images);
        let input = crate::TurnInput::with_attachments(request.input_id, request.text, media)
            .map_err(|_| EditError::InvalidInput)?
            .with_skills(selections);
        cut_before_input(&mut effective, &request.anchor)?;
        let (history, _) = restore_history(effective.get(1..).ok_or(EditError::Storage)?, None)
            .map_err(|_| EditError::NotSupported)?;
        Ok(PreparedEdit {
            input,
            anchor: request.anchor,
            operation_id: request.operation_id,
            sequence: self.next_sequence,
            prefix: effective,
            history,
        })
    }

    /// The durable replacement is both the new Turn's admission and the new
    /// input receipt. No intermediate record makes the old suffix inactive.
    pub(crate) fn commit_edit(
        &mut self,
        prepared: &PreparedEdit,
        session_id: &str,
        turn_id: u64,
        sampled_model_context: Option<SampledModelContext>,
    ) -> Result<(EditReceipt, Vec<ImageAttachmentRef>), ThreadStoreError> {
        if prepared.sequence != self.next_sequence || self.active_turn.is_some() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let pending_compaction_observation =
            super::pending_compaction_observation(&prepared.prefix)?;
        let references = if prepared.input.images().is_empty() {
            Vec::new()
        } else {
            self.stage_user_images(prepared.input.images())?
        };
        write_catalog_hint(&self.path)?;
        let input = &prepared.input;
        self.append(
            session_id,
            turn_id,
            None,
            ThreadEvent::InputReplacement {
                anchor: prepared.anchor.clone(),
                operation_id: prepared.operation_id.clone(),
                input_id: input.id().into(),
                content: input.content().into(),
                sampled_model_context: sampled_model_context.clone(),
                image_attachments: references.clone(),
                selections: input.skills().to_vec(),
            },
        )?;
        self.restored_history = prepared.history.clone();
        if references.is_empty() {
            self.restored_history.append_user_message(input.content());
        } else {
            self.restored_history
                .append_user_message_with_images(input.content(), references.clone());
        }
        self.display_history = project_display_history(&prepared.prefix[1..]);
        self.responses_state_seen = super::responses_state_seen(&prepared.prefix);
        self.pending_compaction_observation = pending_compaction_observation;
        self.sampled_models = SampledModelProjection::default();
        for record in &prepared.prefix {
            self.sampled_models.record(record);
        }
        self.sampled_models.active_selection = sampled_model_context;
        Ok((
            EditReceipt {
                operation_id: prepared.operation_id.clone(),
                input_id: input.id().into(),
                sequence: prepared.sequence,
            },
            references,
        ))
    }
}

fn retained_skill_choices(
    old_text: &str,
    new_text: &str,
    choices: &[crate::skills::SkillSelection],
) -> Vec<crate::skills::SkillSelection> {
    if choices.is_empty() || old_text == new_text {
        return choices.to_vec();
    }
    let before = crate::skills::skill_mentions(old_text);
    let after = crate::skills::skill_mentions(new_text);
    choices
        .iter()
        .filter(|choice| !before.contains(&choice.name) || after.contains(&choice.name))
        .cloned()
        .collect()
}

fn write_catalog_hint(path: &Path) -> Result<(), ThreadStoreError> {
    let hint = path.with_extension("edit-history");
    if fs::symlink_metadata(&hint).is_ok_and(|m| m.file_type().is_file()) {
        return Ok(());
    }
    let file = match OpenOptions::new().create_new(true).write(true).open(&hint) {
        Ok(file) => file,
        Err(e)
            if e.kind() == ErrorKind::AlreadyExists
                && fs::symlink_metadata(&hint).is_ok_and(|m| m.file_type().is_file()) =>
        {
            return Ok(());
        }
        Err(e) => return Err(ThreadStoreError::Io(e.kind())),
    };
    file.sync_all()
        .map_err(|error| ThreadStoreError::Io(error.kind()))?;
    #[cfg(unix)]
    File::open(hint.parent().ok_or(ThreadStoreError::InvalidRecord)?)
        .and_then(|parent| parent.sync_all())
        .map_err(|error| ThreadStoreError::Io(error.kind()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn record(sequence: u64, turn: u64, event: ThreadEvent) -> ThreadRecord {
        ThreadRecord {
            schema_version: THREAD_SCHEMA_VERSION,
            sequence,
            thread_id: "editing".into(),
            session_id: Some("test-session".into()),
            turn_id: Some(turn),
            step_id: None,
            event,
        }
    }

    fn start(sequence: u64, turn: u64) -> ThreadRecord {
        record(
            sequence,
            turn,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        )
    }

    fn input(sequence: u64, turn: u64, input_id: &str, content: &str) -> ThreadRecord {
        record(
            sequence,
            turn,
            submitted_event(input_id.into(), content.into(), Vec::new(), Vec::new()),
        )
    }

    fn replacement(
        sequence: u64,
        turn: u64,
        anchor: EditInputAnchor,
        identity: &str,
        content: &str,
    ) -> ThreadRecord {
        record(
            sequence,
            turn,
            ThreadEvent::InputReplacement {
                anchor,
                operation_id: format!("operation-{identity}"),
                input_id: identity.into(),
                content: content.into(),
                image_attachments: Vec::new(),
                selections: Vec::new(),
                sampled_model_context: None,
            },
        )
    }

    #[derive(Clone, Default)]
    struct Probe(std::sync::Arc<std::sync::Mutex<Vec<Vec<crate::HistoryEntry>>>>);

    impl crate::Model for Probe {
        async fn sample(
            &mut self,
            request: crate::ModelRequest,
        ) -> Result<crate::ModelResponse, crate::ModelError> {
            let mut records = self.0.lock().unwrap();
            records.push(request.history().to_vec());
            Ok(crate::ModelResponse::final_text(format!(
                "reply-{}",
                records.len()
            )))
        }
    }

    #[tokio::test]
    async fn confirmed_edit_preserves_physical_facts_and_changes_live_and_cold_model_history() {
        let temp = tempfile::tempdir().unwrap();
        let repo_path = temp.path().join("repo");
        fs::create_dir(&repo_path).unwrap();
        let sentinel = repo_path.join("same-files.txt");
        fs::write(&sentinel, "not a history rollback").unwrap();
        let repo = RepositoryBinding::new(&repo_path).unwrap();
        let catalog = crate::ConversationCatalog::at(temp.path().join("store"), repo).unwrap();
        let store = catalog.create("editable").unwrap();
        let path = store.path().to_owned();
        let probe = Probe::default();
        let mut agent = crate::Agent::new(
            probe.clone(),
            crate::AgentLimits::new(4, 65_536).unwrap(),
            crate::SessionIdentity::new("editable", "live").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let stop = crate::TurnCancellation::new();
        for (id, text) in [("first", "keep me"), ("second", "replace me")] {
            agent
                .run_turn_with_steering(crate::TurnInput::new(id, text).unwrap(), &stop)
                .await
                .unwrap();
        }
        let before = fs::read(&path).unwrap();
        let read = agent.thread_read_handle().unwrap();
        let draft = read.edit_draft(None).unwrap().unwrap();
        assert_eq!(draft.anchor.input_id, "second");
        assert_eq!(draft.text, "replace me");
        assert_eq!(
            fs::read(&path).unwrap(),
            before,
            "editing preview cannot write"
        );
        let request = EditRequest {
            anchor: draft.anchor,
            operation_id: "op-1".into(),
            input_id: "new-input-1".into(),
            text: "corrected second".into(),
            retained_indexes: Vec::new(),
            images: Vec::new(),
            skills: None,
        };
        agent.run_edited_turn(request.clone(), &stop).await.unwrap();
        let after = fs::read(&path).unwrap();
        assert!(
            after.starts_with(&before),
            "old audit journal must remain intact"
        );
        let receipt = read.edit_receipt("op-1", "new-input-1").unwrap().unwrap();
        let raw_str = std::str::from_utf8(&after).unwrap();
        assert_eq!(
            raw_str.matches("\"event\":\"input_replacement\"").count(),
            1
        );
        assert_eq!(read.snapshot().unwrap().thread_id, "editable");
        assert!(agent.run_edited_turn(request, &stop).await.is_err());
        assert_eq!(
            fs::read(&path).unwrap(),
            after,
            "repeat request cannot add another Turn"
        );
        let observed = probe.0.lock().unwrap();
        assert_eq!(observed.len(), 3);
        assert!(observed[2].iter().any(
            |entry| matches!(entry, crate::HistoryEntry::UserMessage(text) if text == "keep me")
        ));
        assert!(observed[2].iter().any(|entry| matches!(entry, crate::HistoryEntry::UserMessage(text) if text == "corrected second")));
        assert!(!observed[2].iter().any(|entry| matches!(entry, crate::HistoryEntry::UserMessage(text) | crate::HistoryEntry::AssistantMessage(text) if text == "replace me" || text == "reply-2")));
        drop(observed);
        drop(agent);
        let cold = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(cold.thread_id(), "editable");
        assert_eq!(
            cold.read_handle().edit_receipt("op-1", "new-input-1"),
            Ok(Some(receipt))
        );
        let show = format!("{:?}", cold.read_handle().snapshot().unwrap().entries);
        assert!(
            show.contains("keep me")
                && show.contains("corrected second")
                && show.contains("reply-3")
        );
        assert!(!show.contains("replace me") && !show.contains("reply-2"));
        assert_eq!(
            fs::read_to_string(sentinel).unwrap(),
            "not a history rollback"
        );
    }

    #[derive(Clone, Default)]
    struct VisionProbe(std::sync::Arc<std::sync::Mutex<Vec<Vec<String>>>>);

    impl crate::Model for VisionProbe {
        fn supports_user_images(&self) -> bool {
            true
        }

        async fn sample(
            &mut self,
            request: crate::ModelRequest,
        ) -> Result<crate::ModelResponse, crate::ModelError> {
            let ids = request
                .projected_user_images()
                .map(|image| image.reference().id.clone())
                .collect();
            self.0.lock().unwrap().push(ids);
            Ok(crate::ModelResponse::final_text("image accepted"))
        }
    }

    fn pixel(colour: [u8; 3]) -> crate::user_image::PreparedUserImage {
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgb);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&colour)
                .unwrap();
        }
        crate::user_image::PreparedUserImage::prepare(&bytes).unwrap()
    }

    #[tokio::test]
    async fn pure_picture_edit_keeps_only_explicit_retained_and_new_bytes_in_the_request() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let catalog = crate::ConversationCatalog::at(
            temp.path().join("store"),
            RepositoryBinding::new(&repo).unwrap(),
        )
        .unwrap();
        let store = catalog.create("media").unwrap();
        let path = store.path().to_owned();
        let probe = VisionProbe::default();
        let mut agent = crate::Agent::new(
            probe.clone(),
            crate::AgentLimits::new(4, 65_536).unwrap(),
            crate::SessionIdentity::new("media", "session").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        let cancel = crate::TurnCancellation::new();
        let removed = pixel([150, 3, 90]);
        let retained = pixel([30, 170, 90]);
        let added = pixel([30, 4, 200]);
        let old = crate::TurnInput::with_attachments(
            "old",
            "caption to remove",
            vec![removed.clone(), retained.clone()],
        )
        .unwrap();
        agent.run_turn_with_steering(old, &cancel).await.unwrap();
        let read = agent.thread_read_handle().unwrap();
        let draft = read.edit_draft(None).unwrap().unwrap();
        assert_eq!(
            draft.attachments,
            [removed.reference().clone(), retained.reference().clone()]
        );
        let mut request = EditRequest {
            anchor: draft.anchor,
            operation_id: "image-operation".into(),
            input_id: "replacement-picture".into(),
            text: String::new(),
            retained_indexes: vec![2],
            images: vec![added.clone()],
            skills: None,
        };
        let bytes = fs::read(&path).unwrap();
        assert!(
            agent
                .run_edited_turn(request.clone(), &cancel)
                .await
                .is_err()
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            bytes,
            "invalid retention cannot replace the original"
        );
        request.retained_indexes = vec![1];
        agent.run_edited_turn(request, &cancel).await.unwrap();
        let last = read.edit_draft(None).unwrap().unwrap();
        assert!(last.text.is_empty());
        assert_eq!(
            last.attachments,
            [retained.reference().clone(), added.reference().clone()]
        );
        drop(agent);
        let reopened = JsonlThreadStore::open(&path).unwrap();
        for image in [&removed, &retained, &added] {
            assert!(
                images::read_blob(reopened.path(), image.reference()).is_ok(),
                "raw durable attachments must survive a cold reopen, even after removal"
            );
        }
        let samples = probe.0.lock().unwrap();
        assert_eq!(
            samples[1],
            [
                retained.reference().id.clone(),
                added.reference().id.clone()
            ]
        );
    }

    #[tokio::test]
    async fn editing_a_committed_steer_keeps_earlier_tool_facts_and_discards_a_later_summary() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let catalog = crate::ConversationCatalog::at(
            temp.path().join("store"),
            RepositoryBinding::new(&repo).unwrap(),
        )
        .unwrap();
        let mut store = catalog.create("steered").unwrap();
        let path = store.path().to_owned();
        let append = |store: &mut JsonlThreadStore, step, event| {
            store.append("older", 1, step, event).unwrap()
        };
        append(
            &mut store,
            None,
            ThreadEvent::TurnStarted {
                task_kind: crate::TaskKind::Regular,
                sampled_model_context: None,
            },
        );
        append(
            &mut store,
            None,
            ThreadEvent::UserMessageSubmitted {
                input_id: "first".into(),
                content: "keep this first input".into(),
            },
        );
        append(
            &mut store,
            Some(1),
            ThreadEvent::FunctionCallBatch {
                calls: vec![PersistedCall {
                    call_id: 1,
                    provider_call_id: "call_Owned".into(),
                    tool_name: "read_file".into(),
                    arguments: "{}".into(),
                }],
                assistant_state: Default::default(),
            },
        );
        append(
            &mut store,
            Some(1),
            ThreadEvent::FunctionCallOutput {
                call_id: 1,
                content: "keep committed tool result".into(),
                is_error: false,
                failed_execution: None,
                approval: None,
            },
        );
        append(
            &mut store,
            None,
            ThreadEvent::UserMessageSubmitted {
                input_id: "steer".into(),
                content: "remove old steer".into(),
            },
        );
        append(
            &mut store,
            Some(2),
            ThreadEvent::AssistantMessageCommitted {
                content: "remove obsolete response".into(),
                assistant_state: Default::default(),
            },
        );
        append(
            &mut store,
            None,
            ThreadEvent::TurnCompleted { elapsed_ms: None },
        );
        store
            .compact("remove obsolete summary that includes old steer")
            .unwrap();
        drop(store);
        let probe = Probe::default();
        let mut agent = crate::Agent::new(
            probe.clone(),
            crate::AgentLimits::new(4, 65_536).unwrap(),
            crate::SessionIdentity::new("steered", "newer").unwrap(),
        )
        .with_thread_store(JsonlThreadStore::open(&path).unwrap())
        .unwrap();
        let read = agent.thread_read_handle().unwrap();
        let anchor = read.edit_draft(None).unwrap().unwrap().anchor;
        assert_eq!(anchor.input_id, "steer");
        agent
            .run_edited_turn(
                EditRequest {
                    anchor,
                    operation_id: "steer-edit-op".into(),
                    input_id: "steer-edit-input".into(),
                    text: "replacement steer text".into(),
                    retained_indexes: Vec::new(),
                    images: Vec::new(),
                    skills: None,
                },
                &crate::TurnCancellation::new(),
            )
            .await
            .unwrap();
        let received = probe.0.lock().unwrap();
        let history = format!("{:?}", received[0]);
        assert!(
            history.contains("keep this first input") && history.contains("replacement steer text")
        );
        // Tool output Debug deliberately redacts bodies; inspect the typed entry.
        assert!(received[0].iter().any(|entry| matches!(entry, crate::HistoryEntry::FunctionCallOutput(output) if output.content() == "keep committed tool result")));
        assert!(
            !history.contains("remove old steer")
                && !history.contains("remove obsolete response")
                && !history.contains("remove obsolete summary")
        );
        let display = read.snapshot().unwrap();
        // Only the new Turn truly completed on the current path.
        assert_eq!(
            display
                .actions
                .iter()
                .filter(|action| action.fork_cutoff.is_some())
                .count(),
            1
        );
        assert!(
            matches!(fs::read_to_string(&path), Ok(text) if text.contains("remove obsolete summary"))
        );
    }

    #[test]
    fn editing_prose_keeps_same_skill_identity_unless_the_mention_was_removed() {
        let choice = crate::skills::SkillSelection {
            id: "stable-choice".into(),
            name: "example".into(),
            description: "An explicitly selected Skill".into(),
            allow_implicit_invocation: false,
        };
        assert_eq!(
            retained_skill_choices("$example old", "$example new", &[choice.clone()]),
            [choice.clone()]
        );
        assert!(
            retained_skill_choices("$example old", "not using it now", &[choice.clone()])
                .is_empty()
        );
        assert_eq!(
            retained_skill_choices("old structured selection", "new prose", &[choice.clone()]),
            [choice]
        );
    }

    #[test]
    fn only_the_current_identified_input_is_replaced_and_physical_sequences_survive() {
        let before = input(2, 1, "same-first", "same");
        let target = input(5, 2, "same-second", "same");
        let mut records = vec![
            start(1, 1),
            before,
            record(3, 1, ThreadEvent::TurnCompleted { elapsed_ms: None }),
            start(4, 2),
            target.clone(),
            record(6, 2, ThreadEvent::TurnCompleted { elapsed_ms: None }),
            replacement(
                8,
                3,
                record_anchor(&target).unwrap(),
                "edited",
                "edited second",
            ),
        ];
        let effective = effective_records(&records).unwrap();
        assert_eq!(
            effective
                .iter()
                .map(|record| record.sequence)
                .collect::<Vec<_>>(),
            [1, 2, 3, 8, 8]
        );
        assert_eq!(last_anchor(&effective).unwrap().input_id, "edited");
        assert!(record_anchor(&records[4]).is_some());
        records[6] = replacement(
            8,
            3,
            record_anchor(&records[1]).unwrap(),
            "edited",
            "stale target",
        );
        assert!(matches!(
            effective_records(&records),
            Err(ThreadStoreError::InvalidRecord)
        ));
    }

    #[test]
    fn steer_cut_closes_only_the_revised_prefix_without_a_fake_completion() {
        let target = input(3, 1, "supplement", "old second");
        let records = vec![
            start(1, 1),
            input(2, 1, "first", "prior message"),
            target.clone(),
            record(4, 1, ThreadEvent::TurnCancelled),
            replacement(
                6,
                2,
                record_anchor(&target).unwrap(),
                "replacement",
                "new second",
            ),
        ];
        let effective = effective_records(&records).unwrap();
        assert!(matches!(effective[2].event, ThreadEvent::TurnRevised));
        assert_eq!(last_anchor(&effective).unwrap().sequence, 6);
    }
    #[test]
    fn missing_edit_lock_is_created_and_shared_lease_still_blocks_writer() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("thread.jsonl");
        fs::write(&path, b"unused").unwrap();
        let lease = offline_lease(&path).unwrap();
        assert!(thread_lock_path(&path).is_file());
        assert!(matches!(
            acquire_thread_lock(&path),
            Err(ThreadStoreError::ThreadAlreadyActive)
        ));
        drop(lease);
        assert!(acquire_thread_lock(&path).is_ok());
    }

    #[test]
    fn concurrent_edit_history_hint_creation_is_idempotent() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("thread.jsonl");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let workers: Vec<_> = (0..8)
            .map(|_| {
                let path = path.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    write_catalog_hint(&path)
                })
            })
            .collect();
        for worker in workers {
            worker.join().unwrap().unwrap();
        }
        assert!(path.with_extension("edit-history").is_file());
    }

    #[test]
    fn edit_reader_does_not_reject_history_above_64_mib() {
        let temp = tempfile::tempdir().unwrap();
        let repo = temp.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let binding = crate::RepositoryBinding::new(&repo).unwrap();
        let path = temp.path().join("large.jsonl");
        let store = JsonlThreadStore::create(&path, "large", &binding).unwrap();
        drop(store);
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        let blank = [b'\n'; 8192];
        for _ in 0..8193 {
            file.write_all(&blank).unwrap();
        }
        drop(file);
        assert!(fs::metadata(&path).unwrap().len() > 64 * 1024 * 1024);
        assert_eq!(read_records(&path).unwrap().records.len(), 1);
    }
}
