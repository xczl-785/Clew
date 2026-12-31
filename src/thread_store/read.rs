//! Display reads never acquire a writer lock or repair the persisted conversation.
use super::*;
use std::fs::TryLockError;
use std::io::{BufRead, BufReader};
use std::sync::{
    Arc, Weak,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone)]
pub struct ThreadHeaderSnapshot {
    pub thread_id: String,
    pub repository: RepositoryBinding,
    pub subagent_origin: Option<SubagentOrigin>,
    pub(crate) fork_origin: Option<ForkOrigin>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThreadDisplayAction {
    pub entry_index: usize,
    pub sequence: u64,
    pub session_id: String,
    pub turn_id: u64,
    pub step_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub edit_input: Option<EditInputAnchor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fork_cutoff: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct ThreadDisplaySnapshot {
    pub thread_id: String,
    pub repository: RepositoryBinding,
    pub subagent_origin: Option<SubagentOrigin>,
    pub fork_origin: Option<(String, u64)>,
    pub fork_source_repository: Option<PathBuf>,
    pub entries: Vec<ThreadDisplayEntry>,
    pub entry_sequences: Vec<u64>,
    pub actions: Vec<ThreadDisplayAction>,
    /// Validated accepted-request facts for this record, never joined with other logs.
    pub usage: UsageSnapshot,
    /// Last complete record included in this snapshot, including the header.
    pub sequence: u64,
    /// An unfinished scope in the log, not proof that an executor is running.
    pub active_turn: bool,
    /// Only an offline read can observe and ignore an incomplete trailing line.
    pub partial_tail: bool,
    /// The first input recorded by this thread, excluding inherited background.
    pub initial_task: Option<String>,
    /// Explicit root Thread settings, never inferred from a sampled response.
    pub working_model_selection: Option<SavedModelIdentity>,
    /// Invalid settings must not fall back to a different model.
    pub working_model_selection_invalid: bool,
    /// Legacy fallback, only from an ordinary accepted model response.
    pub last_sampled_model_identity: Option<SavedModelIdentity>,
}

impl ThreadDisplaySnapshot {
    pub fn fork_origin(&self) -> Option<(&str, u64)> {
        self.fork_origin
            .as_ref()
            .map(|(thread_id, cutoff)| (thread_id.as_str(), *cutoff))
    }
}

/// A live writer publishes its durable byte boundary after flush and sync succeed.
/// Clones do not own the writer, acquire its lock, or continue its execution.
#[derive(Debug, Clone)]
pub struct ThreadReadHandle {
    path: PathBuf,
    thread_id: String,
    repository: RepositoryBinding,
    subagent_origin: Option<SubagentOrigin>,
    committed_bytes: Arc<AtomicU64>,
    writer_lock: Weak<File>,
}

impl ThreadReadHandle {
    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    pub fn edit_draft(
        &self,
        anchor: Option<&EditInputAnchor>,
    ) -> Result<Option<EditInputDraft>, EditError> {
        let (bytes, _lease) = self
            .fork_source_bytes(
                &self.path,
                &self.thread_id,
                &self.repository,
                64 * 1024 * 1024,
            )
            .map_err(|_| EditError::Storage)?;
        edit::draft_from_bytes(&self.path, &bytes, anchor)
    }

    pub fn edit_receipt(
        &self,
        operation_id: &str,
        input_id: &str,
    ) -> Result<Option<EditReceipt>, EditError> {
        let (bytes, _lease) = self
            .fork_source_bytes(
                &self.path,
                &self.thread_id,
                &self.repository,
                64 * 1024 * 1024,
            )
            .map_err(|_| EditError::Storage)?;
        edit::receipt_from_bytes(&bytes, operation_id, input_id)
    }

    pub(super) fn fork_source_bytes(
        &self,
        path: &Path,
        id: &str,
        repo: &RepositoryBinding,
        maximum: u64,
    ) -> Result<(Vec<u8>, Arc<File>), ConversationForkError> {
        if self.path != path
            || self.thread_id != id
            || &self.repository != repo
            || self.subagent_origin.is_some()
        {
            return Err(ConversationForkError::InvalidSource);
        }
        // Upgrade only for the short copy. Ordinary display readers never keep
        // the writer lease alive, but source removal cannot race this fork.
        let lock = self
            .writer_lock
            .upgrade()
            .ok_or(ConversationForkError::Busy)?;
        let length = self.committed_bytes.load(Ordering::Acquire);
        if length > maximum {
            return Err(ConversationForkError::TooLarge);
        }
        let mut bytes = Vec::new();
        File::open(path)
            .and_then(|file| file.take(length).read_to_end(&mut bytes))
            .map_err(|_| ConversationForkError::SourceUnavailable)?;
        if bytes.len() as u64 != length || bytes.last() != Some(&b'\n') {
            return Err(ConversationForkError::SourceUnavailable);
        }
        Ok((bytes, lock))
    }

    /// A Peer claim is not a terminal, and an interrupted recovery is not a
    /// result. Prove the exact newly recorded input and scope on the live
    /// durable boundary before the control plane persists a completion.
    pub fn peer_dispatch_terminal(
        &self,
        dispatch_id: &str,
        session_id: &str,
        turn_id: u64,
    ) -> Result<Option<&'static str>, ThreadStoreError> {
        if dispatch_id.is_empty() || session_id.is_empty() || turn_id == 0 {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let (bytes, _lease) = self
            .fork_source_bytes(
                &self.path,
                &self.thread_id,
                &self.repository,
                64 * 1024 * 1024,
            )
            .map_err(|_| ThreadStoreError::InvalidRecord)?;
        let (records, valid_len) = parse_records(&bytes)?;
        if valid_len != bytes.len() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let (thread_id, repository) = validate_thread_header(&records, &self.path)?;
        if thread_id != self.thread_id || repository != self.repository {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        let mut started = false;
        let mut matched = false;
        for record in &records[1..] {
            if let ThreadEvent::Interrupted {
                interrupted_session_id,
                interrupted_turn_id,
            } = &record.event
                && interrupted_session_id == session_id
                && *interrupted_turn_id == turn_id
            {
                return Ok(None);
            }
            if record.session_id.as_deref() != Some(session_id) || record.turn_id != Some(turn_id) {
                continue;
            }
            match &record.event {
                ThreadEvent::TurnStarted {
                    task_kind: crate::TaskKind::Regular,
                    ..
                } => {
                    if started || record.step_id.is_some() {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    started = true;
                }
                ThreadEvent::PeerThreadMessage { input, historical } => {
                    if *historical {
                        return Ok(None);
                    }
                    if !started || matched || !input.is_valid() || record.step_id.is_some() {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    if input.dispatch_id() != dispatch_id {
                        return Ok(None);
                    }
                    matched = true;
                }
                ThreadEvent::TurnCompleted { .. } if started && matched => {
                    return Ok(Some("completed"));
                }
                ThreadEvent::TurnFailed { .. } if started && matched => return Ok(Some("failed")),
                ThreadEvent::TurnCancelled if started && matched => return Ok(Some("cancelled")),
                ThreadEvent::TurnRevised => return Ok(None),
                _ => {}
            }
        }
        Ok(None)
    }

    /// Identity of the writer publishing this handle's commit boundary.
    pub fn same_writer(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.committed_bytes, &other.committed_bytes)
    }

    pub(super) fn new(
        path: &Path,
        thread_id: &str,
        repository: &RepositoryBinding,
        subagent_origin: Option<SubagentOrigin>,
        bytes: u64,
        writer_lock: Weak<File>,
    ) -> Self {
        Self {
            path: path.to_owned(),
            thread_id: thread_id.to_owned(),
            repository: repository.clone(),
            subagent_origin,
            committed_bytes: Arc::new(AtomicU64::new(bytes)),
            writer_lock,
        }
    }

    pub(super) fn publish(&self, bytes: u64) {
        self.committed_bytes.fetch_add(bytes, Ordering::Release);
    }

    /// Live append boundary, advanced only after the writer has synced a record.
    pub fn committed_byte_length(&self) -> u64 {
        self.committed_bytes.load(Ordering::Acquire)
    }

    pub(super) fn committed_payload(&self) -> Result<Vec<u8>, ThreadStoreError> {
        let length = self.committed_byte_length();
        let mut bytes = Vec::new();
        File::open(&self.path)
            .map_err(read_error)?
            .take(length)
            .read_to_end(&mut bytes)
            .map_err(read_error)?;
        if bytes.len() as u64 != length {
            return Err(ThreadStoreError::Io(ErrorKind::UnexpectedEof));
        }
        Ok(bytes)
    }

    pub fn snapshot(&self) -> Result<ThreadDisplaySnapshot, ThreadStoreError> {
        let snapshot = display_snapshot(&self.path, &self.committed_payload()?)?;
        if snapshot.thread_id != self.thread_id
            || snapshot.repository != self.repository
            || snapshot.subagent_origin != self.subagent_origin
        {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        Ok(snapshot)
    }
}

impl JsonlThreadStore {
    pub fn fork_origin(path: impl AsRef<Path>) -> Result<Option<(String, u64)>, ThreadStoreError> {
        Ok(Self::inspect_header(path)?
            .fork_origin
            .map(|origin| (origin.thread_id, origin.cutoff)))
    }

    /// Reads the relationship header without inspecting or repairing the body.
    pub fn inspect_header(
        path: impl AsRef<Path>,
    ) -> Result<ThreadHeaderSnapshot, ThreadStoreError> {
        let path = path.as_ref();
        let mut reader = BufReader::new(File::open(path).map_err(read_error)?);
        let mut bytes = Vec::new();
        reader.read_until(b'\n', &mut bytes).map_err(read_error)?;
        let (records, _) = parse_records(&bytes)?;
        let (thread_id, repository) = validate_thread_header(&records, path)?;
        Ok(ThreadHeaderSnapshot {
            thread_id,
            repository,
            subagent_origin: header_origin(&records).cloned(),
            fork_origin: fork_origin(&records),
        })
    }

    pub fn read_handle(&self) -> ThreadReadHandle {
        self.read_handle.clone()
    }

    /// Offline best-effort read: complete lines are facts, but no live commit
    /// watermark is available. Use the writer's handle while it is resident.
    pub fn read_display_snapshot(
        path: impl AsRef<Path>,
    ) -> Result<ThreadDisplaySnapshot, ThreadStoreError> {
        let path = path.as_ref();
        let bytes = fs::read(path).map_err(read_error)?;
        display_snapshot(path, &bytes)
    }

    /// Read effective history across control-plane processes without opening a
    /// writer. A live target supplies its own synced boundary; a cold target
    /// uses a nonblocking shared probe while copying bytes, never an exclusive
    /// lease or a repair. Decode only after releasing the probe.
    pub fn read_committed_display_snapshot(
        path: &Path,
        writer_boundary: Option<u64>,
    ) -> Result<ThreadDisplaySnapshot, ThreadStoreError> {
        let bytes = if let Some(length) = writer_boundary {
            read_committed_prefix(path, length)?
        } else {
            let lock_path = thread_lock_path(path);
            if !fs::symlink_metadata(&lock_path)
                .map_err(read_error)?
                .is_file()
            {
                return Err(ThreadStoreError::InvalidRecord);
            }
            let lock = File::open(lock_path).map_err(read_error)?;
            lock.try_lock_shared().map_err(|error| match error {
                TryLockError::WouldBlock => ThreadStoreError::ThreadAlreadyActive,
                TryLockError::Error(error) => read_error(error),
            })?;
            read_committed_prefix(path, fs::metadata(path).map_err(read_error)?.len())?
        };
        display_snapshot(path, &bytes)
    }

    /// Inspect one submitted input after the original writer has released its
    /// lock. A live writer's bytes are not proof without its commit watermark.
    /// This never creates the lock file or resumes/repairs the thread.
    pub fn offline_user_input_recorded(
        path: &Path,
        repository: &RepositoryBinding,
        thread_id: &str,
        runtime_session_id: &str,
        turn: u64,
        input_id: &str,
        max_bytes: u64,
    ) -> Result<bool, ThreadStoreError> {
        let bytes = {
            let lock_path = thread_lock_path(path);
            if !fs::symlink_metadata(&lock_path)
                .map_err(read_error)?
                .is_file()
            {
                return Err(ThreadStoreError::InvalidRecord);
            }
            let lock = File::open(lock_path).map_err(read_error)?;
            lock.try_lock_shared().map_err(|error| match error {
                TryLockError::WouldBlock => ThreadStoreError::ThreadAlreadyActive,
                TryLockError::Error(error) => read_error(error),
            })?;
            let metadata = fs::symlink_metadata(path).map_err(read_error)?;
            if !metadata.is_file() || metadata.len() > max_bytes {
                return Err(ThreadStoreError::InvalidRecord);
            }
            let mut bytes = Vec::new();
            File::open(path)
                .map_err(read_error)?
                .take(max_bytes.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(read_error)?;
            if bytes.len() as u64 != metadata.len() {
                return Err(ThreadStoreError::InvalidRecord);
            }
            // Hold the shared lock only while capturing bytes, not decoding.
            // A later resume gets a different runtime-session identity.
            bytes
        };
        let (records, length) = parse_records(&bytes)?;
        if length != bytes.len() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let (saved_id, saved_repository) = validate_thread_header(&records, path)?;
        if saved_id != thread_id || header_origin(&records).is_some() {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        if &saved_repository != repository {
            return Err(ThreadStoreError::RepositoryMismatch);
        }
        validate_display_body(&records, thread_id, None)?;

        Ok(records.iter().any(|record| {
            record.session_id.as_deref() == Some(runtime_session_id)
                && record.turn_id == Some(turn)
                && matches!(
                    &record.event,
                    ThreadEvent::UserMessageSubmitted { input_id: id, .. }
                        | ThreadEvent::SkillUserMessageSubmitted { input_id: id, .. }
                        | ThreadEvent::ImageUserMessageSubmitted { input_id: id, .. }
                        | ThreadEvent::InputReplacement { input_id: id, .. }
                        if id == input_id
                )
        }))
    }
}

fn read_committed_prefix(path: &Path, length: u64) -> Result<Vec<u8>, ThreadStoreError> {
    if length == 0 || length > 64 * 1024 * 1024 {
        return Err(ThreadStoreError::InvalidRecord);
    }
    let mut bytes = Vec::new();
    File::open(path)
        .map_err(read_error)?
        .take(length)
        .read_to_end(&mut bytes)
        .map_err(read_error)?;
    if bytes.len() as u64 != length || bytes.last() != Some(&b'\n') {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(bytes)
}

fn read_error(error: std::io::Error) -> ThreadStoreError {
    if error.kind() == ErrorKind::NotFound {
        ThreadStoreError::NotFound
    } else {
        ThreadStoreError::Io(error.kind())
    }
}

fn fork_origin(records: &[ThreadRecord]) -> Option<ForkOrigin> {
    match &records.first()?.event {
        ThreadEvent::ThreadCreated { fork_origin, .. } => fork_origin.clone(),
        _ => None,
    }
}

pub(super) fn display_snapshot(
    path: &Path,
    bytes: &[u8],
) -> Result<ThreadDisplaySnapshot, ThreadStoreError> {
    let (records, length) = parse_records(bytes)?;
    let (thread_id, repository) = validate_thread_header(&records, path)?;
    let subagent_origin = header_origin(&records).cloned();
    let (active_turn, usage) =
        validate_display_body(&records, &thread_id, subagent_origin.as_ref())?;
    let effective = edit::effective_records(&records)?;
    let initial_task = effective.iter().find_map(|record| match &record.event {
        ThreadEvent::UserMessage { content }
        | ThreadEvent::UserMessageSubmitted { content, .. }
        | ThreadEvent::SkillUserMessageSubmitted { content, .. }
        | ThreadEvent::ImageUserMessageSubmitted { content, .. } => Some(content.clone()),
        ThreadEvent::CollaborationMessage { message }
            if message.kind == crate::collaboration_input::CollaborationKind::InitialTask =>
        {
            Some(message.content.clone())
        }
        _ => None,
    });
    let (entries, entry_sequences, actions) = projection::project_display_details(&effective[1..]);
    let selected_model =
        working_model::observe(path, &repository, &thread_id, subagent_origin.is_some());
    Ok(ThreadDisplaySnapshot {
        thread_id,
        repository,
        subagent_origin,
        fork_source_repository: fork_origin(&records).and_then(|origin| origin.repository_root),
        fork_origin: fork_origin(&records).map(|origin| (origin.thread_id, origin.cutoff)),
        sequence: records.last().map_or(0, |record| record.sequence),
        entries,
        entry_sequences,
        actions,
        usage,
        active_turn,
        partial_tail: length < bytes.len(),
        initial_task,
        working_model_selection: selected_model.selection,
        working_model_selection_invalid: selected_model.invalid,
        last_sampled_model_identity: sampled_model_projection(&effective)
            .last_sampled
            .map(|context| context.model),
    })
}

fn validate_display_body(
    records: &[ThreadRecord],
    thread_id: &str,
    origin: Option<&SubagentOrigin>,
) -> Result<(bool, UsageSnapshot), ThreadStoreError> {
    // Existing recovery validation checks causality without changing disk.
    // Synthetic suffixes are never read as the user's submitted input.
    let effective = edit::effective_records(records)?;
    pending_compaction_observation(&effective)?;
    let repair = find_incomplete_turn(&effective[1..])?;
    let active_turn = repair.is_some();
    let repaired;
    let validation = if let Some(repair) = repair {
        repaired = {
            let mut suffix = effective.to_vec();
            extend_with_repair_records(&mut suffix, thread_id, &repair);
            suffix
        };
        repaired.as_slice()
    } else {
        effective.as_ref()
    };
    restore_history(&validation[1..], origin)?;
    let (usage, _) = restore_usage(records)?;
    Ok((active_turn, usage))
}
