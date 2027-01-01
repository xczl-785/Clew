//! A user-owned conversation branch, not an execution-session clone.
//! The published JSONL is the commit point; the source is never reopened for writing.
use super::*;
use crate::{ConversationCatalog, ThreadPermissionStore, approvals::ApprovalMode};
use serde::Serialize;
use std::sync::atomic::{AtomicU64, Ordering};

const MAX_ATTACHMENT_BYTES: usize = 128 * 1024 * 1024;
const MAX_POINTS: usize = 1_000;
static STAGING_SEQUENCE: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ForkOrigin {
    pub(super) thread_id: String,
    pub(super) cutoff: u64,
    requested_cutoff: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) repository_root: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationFork {
    pub thread_id: String,
    pub cutoff: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForkPoint {
    pub sequence: u64,
    pub ordinal: u64,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ForkPoints {
    pub points: Vec<ForkPoint>,
    pub active: bool,
    pub truncated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConversationForkError {
    InvalidSource,
    SourceUnavailable,
    Busy,
    HeldElsewhere,
    InProgress,
    NoCompletedTurn,
    InvalidCutoff,
    ConflictingOperation,
    TooLarge,
    Storage,
}

impl ConversationForkError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidSource => "fork_invalid_source",
            Self::SourceUnavailable => "fork_source_unavailable",
            Self::Busy => "fork_source_busy",
            Self::HeldElsewhere => "fork_source_held",
            Self::InProgress => "fork_request_in_progress",
            Self::NoCompletedTurn => "fork_no_completed_turn",
            Self::InvalidCutoff => "fork_invalid_cutoff",
            Self::ConflictingOperation => "fork_conflicting_operation",
            Self::TooLarge => "fork_history_too_large",
            Self::Storage => "fork_storage_unavailable",
        }
    }
}

fn same_path(a: &Path, b: &Path) -> bool {
    let a = dunce::simplified(a);
    let b = dunce::simplified(b);
    #[cfg(windows)]
    {
        a.as_os_str()
            .to_string_lossy()
            .eq_ignore_ascii_case(&b.as_os_str().to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn root_path(catalog: &ConversationCatalog, id: &str) -> Result<PathBuf, ConversationForkError> {
    if id.len() > 120 || !crate::conversation_catalog::valid_thread_id(id) {
        return Err(ConversationForkError::InvalidSource);
    }
    let dir = catalog.workspace_dir();
    if !fs::canonicalize(dir).is_ok_and(|canonical| same_path(&canonical, dir)) || !dir.is_dir() {
        return Err(ConversationForkError::SourceUnavailable);
    }
    Ok(dir.join(format!("{id}.jsonl")))
}

fn checked_root(
    path: &Path,
    id: &str,
    catalog: &ConversationCatalog,
) -> Result<ThreadHeaderSnapshot, ConversationForkError> {
    let metadata =
        fs::symlink_metadata(path).map_err(|_| ConversationForkError::SourceUnavailable)?;
    if !metadata.file_type().is_file()
        || !fs::canonicalize(path).is_ok_and(|canonical| same_path(&canonical, path))
    {
        return Err(ConversationForkError::InvalidSource);
    }
    let header = JsonlThreadStore::inspect_header(path)
        .map_err(|_| ConversationForkError::SourceUnavailable)?;
    if header.thread_id != id
        || header.repository != *catalog.repository()
        || header.subagent_origin.is_some()
    {
        return Err(ConversationForkError::InvalidSource);
    }
    Ok(header)
}

struct Source {
    records: Vec<ThreadRecord>,
    active: bool,
    partial_tail: bool,
    held_elsewhere: bool,
    // An offline or live source cannot be reopened/deleted while copying its blobs.
    _source_lock: Option<Arc<File>>,
}

fn capture_source(
    catalog: &ConversationCatalog,
    path: &Path,
    id: &str,
    live: Option<&ThreadReadHandle>,
) -> Result<Source, ConversationForkError> {
    checked_root(path, id, catalog)?;
    ConversationCatalog::ensure_resumable(path)
        .map_err(|_| ConversationForkError::SourceUnavailable)?;
    let (parsed, lock, held_elsewhere) = if let Some(handle) = live {
        let (parsed, lock) = handle.fork_source_records(path, id, catalog.repository())?;
        (parsed, Some(lock), false)
    } else {
        let lock_path = thread_lock_path(path);
        if fs::symlink_metadata(&lock_path).is_ok_and(|metadata| !metadata.file_type().is_file()) {
            return Err(ConversationForkError::SourceUnavailable);
        }
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)
            .map_err(|_| ConversationForkError::SourceUnavailable)?;
        let (lock, held_elsewhere) = match file.try_lock_shared() {
            Ok(()) => (Some(Arc::new(file)), false),
            Err(std::fs::TryLockError::WouldBlock) => (None, true),
            Err(std::fs::TryLockError::Error(_)) => {
                return Err(ConversationForkError::SourceUnavailable);
            }
        };
        checked_root(path, id, catalog)?;
        ConversationCatalog::ensure_resumable(path)
            .map_err(|_| ConversationForkError::SourceUnavailable)?;
        let log = File::open(path).map_err(|_| ConversationForkError::SourceUnavailable)?;
        let parsed = super::record::parse_reader(std::io::BufReader::new(log))
            .map_err(|_| ConversationForkError::SourceUnavailable)?;
        (parsed, lock, held_elsewhere)
    };
    let partial_tail = parsed.valid_length != parsed.total_length;
    let records = parsed.records;
    let (identity, repo) = validate_thread_header(&records, path)
        .map_err(|_| ConversationForkError::SourceUnavailable)?;
    if identity != id || repo != *catalog.repository() || header_origin(&records).is_some() {
        return Err(ConversationForkError::InvalidSource);
    }
    let records = edit::effective_records(&records)
        .map_err(|_| ConversationForkError::SourceUnavailable)?
        .into_owned();
    let active = find_incomplete_turn(&records[1..])
        .map_err(|_| ConversationForkError::SourceUnavailable)?
        .is_some();
    Ok(Source {
        records,
        active,
        partial_tail,
        held_elsewhere,
        _source_lock: lock,
    })
}

fn list_points(records: &[ThreadRecord]) -> Vec<ForkPoint> {
    let mut points = Vec::new();
    let mut ordinary = false;
    let mut label = None;
    let mut number = 0;
    for record in records {
        match &record.event {
            ThreadEvent::TurnStarted { task_kind, .. } => {
                ordinary = task_kind.is_regular();
                label = None;
                if ordinary {
                    number += 1;
                }
            }
            ThreadEvent::UserMessage { content }
            | ThreadEvent::UserMessageSubmitted { content, .. }
            | ThreadEvent::SkillUserMessageSubmitted { content, .. }
            | ThreadEvent::ImageUserMessageSubmitted { content, .. }
                if ordinary && label.is_none() =>
            {
                let mut compact = String::new();
                let mut left = 108;
                for word in content.split_whitespace() {
                    if !compact.is_empty() {
                        if left < 2 {
                            break;
                        }
                        compact.push(' ');
                        left -= 1;
                    }
                    for ch in word.chars().take(left) {
                        compact.push(ch);
                        left -= 1;
                    }
                    if left == 0 {
                        break;
                    }
                }
                if !compact.is_empty() {
                    label = Some(compact);
                }
            }
            ThreadEvent::TurnCompleted { .. }
            | ThreadEvent::TurnCancelled
            | ThreadEvent::TurnFailed { .. }
                if ordinary =>
            {
                let label = label.take().unwrap_or_else(|| format!("#{number}"));
                points.push(ForkPoint {
                    sequence: record.sequence,
                    ordinal: number,
                    label,
                });
                ordinary = false;
            }
            ThreadEvent::Interrupted { .. } | ThreadEvent::TurnRevised => ordinary = false,
            _ => {}
        }
    }
    points
}

#[derive(Clone, Debug, Serialize)]
pub struct RewindBoundary {
    pub session: String,
    pub turn: u64,
    pub cutoff: u64,
    pub label: String,
}
impl ConversationCatalog {
    pub fn rewind_boundaries(
        &self,
        source_id: &str,
        live: Option<&ThreadReadHandle>,
    ) -> Result<(Vec<RewindBoundary>, Option<Arc<File>>), ConversationForkError> {
        let path = root_path(self, source_id)?;
        let source = capture_source(self, &path, source_id, live)?;
        if source.active || source.partial_tail || source.held_elsewhere {
            return Err(ConversationForkError::Busy);
        }
        let result = list_points(&source.records)
            .iter()
            .filter_map(|point| {
                let record = source
                    .records
                    .iter()
                    .find(|r| r.sequence == point.sequence)?;
                Some(RewindBoundary {
                    session: record.session_id.clone()?,
                    turn: record.turn_id?,
                    cutoff: point.sequence,
                    label: point.label.clone(),
                })
            })
            .collect();
        Ok((result, source._source_lock))
    }
    pub fn fork_before_turn(
        &self,
        source_id: &str,
        target_id: &str,
        session: &str,
        turn: u64,
        live: Option<&ThreadReadHandle>,
    ) -> Result<ConversationFork, ConversationForkError> {
        let source_path = root_path(self, source_id)?;
        if source_id == target_id || !target_id.starts_with("fork-") {
            return Err(ConversationForkError::InvalidSource);
        }
        let target = root_path(self, target_id)?;
        let source = capture_source(self, &source_path, source_id, live)?;
        if source.active || source.partial_tail || source.held_elsewhere {
            return Err(ConversationForkError::Busy);
        }
        let at = source
            .records
            .iter()
            .position(|r| {
                r.session_id.as_deref() == Some(session)
                    && r.turn_id == Some(turn)
                    && matches!(r.event, ThreadEvent::TurnStarted { .. })
            })
            .ok_or(ConversationForkError::InvalidCutoff)?;
        if at == 0 {
            return Err(ConversationForkError::InvalidCutoff);
        }
        let prefix = &source.records[..at];
        let cutoff = prefix.last().unwrap().sequence;
        if let Some(result) = existing_result(self, &target, source_id, target_id, Some(cutoff))? {
            return Ok(result);
        }
        let _lock = acquire_thread_lock(&target).map_err(|_| ConversationForkError::InProgress)?;
        let origin = ForkOrigin {
            thread_id: source_id.into(),
            cutoff,
            requested_cutoff: Some(cutoff),
            repository_root: None,
        };
        let records = portable_records(prefix, target_id, origin)?;
        restore_history(&records[1..], None)
            .map_err(|_| ConversationForkError::SourceUnavailable)?;
        write_fork(
            self,
            &source_path,
            &target,
            &records,
            "↶ Rewound conversation",
        )?;
        Ok(ConversationFork {
            thread_id: target_id.into(),
            cutoff,
        })
    }
}

impl ConversationCatalog {
    pub fn fork_points(
        &self,
        source_id: &str,
        live: Option<&ThreadReadHandle>,
    ) -> Result<ForkPoints, ConversationForkError> {
        let path = root_path(self, source_id)?;
        let source = capture_source(self, &path, source_id, live)?;
        let mut points = list_points(&source.records);
        let truncated = points.len() > MAX_POINTS;
        if truncated {
            points.drain(..points.len() - MAX_POINTS);
        }
        points.reverse();
        Ok(ForkPoints {
            points,
            active: source.active || source.partial_tail,
            truncated,
        })
    }

    /// Read back an already-published operation without creating a new branch.
    /// The live server uses this when a latest request is retried during a new turn.
    pub fn fork_receipt(
        &self,
        source_id: &str,
        target_id: &str,
        cutoff: Option<u64>,
    ) -> Result<Option<ConversationFork>, ConversationForkError> {
        root_path(self, source_id)?;
        if source_id == target_id || !target_id.starts_with("fork-") {
            return Err(ConversationForkError::InvalidSource);
        }
        let target = root_path(self, target_id)?;
        let receipt = || existing_result(self, &target, source_id, target_id, cutoff);
        if let Some(outcome) = receipt()? {
            return Ok(Some(outcome));
        }
        let lock = match File::open(thread_lock_path(&target)) {
            Ok(lock) => lock,
            Err(error) if error.kind() == ErrorKind::NotFound => return receipt(),
            Err(_) => return Err(ConversationForkError::Storage),
        };
        // A live or recently disconnected attempt can still be preparing this
        // target. Its absence is not evidence that the operation was refused.
        lock.try_lock_shared().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => ConversationForkError::InProgress,
            std::fs::TryLockError::Error(_) => ConversationForkError::Storage,
        })?;
        receipt()
    }

    pub fn fork_conversation(
        &self,
        source_id: &str,
        target_id: &str,
        cutoff: Option<u64>,
        live: Option<&ThreadReadHandle>,
    ) -> Result<ConversationFork, ConversationForkError> {
        self.fork_conversation_into(self, source_id, target_id, cutoff, live)
    }

    /// Explicit worktree forks preserve the source transcript and transfer only
    /// portable conversation facts into a separately bound target catalog.
    pub fn fork_conversation_into(
        &self,
        destination: &ConversationCatalog,
        source_id: &str,
        target_id: &str,
        cutoff: Option<u64>,
        live: Option<&ThreadReadHandle>,
    ) -> Result<ConversationFork, ConversationForkError> {
        let source_path = root_path(self, source_id)?;
        if source_id == target_id || !target_id.starts_with("fork-") {
            return Err(ConversationForkError::InvalidSource);
        }
        let target = root_path(destination, target_id)?;
        // A receipt lost after publication can be read back even if source has since advanced.
        if let Some(outcome) = existing_result(destination, &target, source_id, target_id, cutoff)?
        {
            return Ok(outcome);
        }
        let _target_lock = acquire_thread_lock(&target).map_err(|error| match error {
            ThreadStoreError::ThreadAlreadyActive => ConversationForkError::InProgress,
            _ => ConversationForkError::Storage,
        })?;
        if let Some(outcome) = existing_result(destination, &target, source_id, target_id, cutoff)?
        {
            return Ok(outcome);
        }
        working_model::ensure_absent(&target).map_err(|_| ConversationForkError::Storage)?;
        let source = capture_source(self, &source_path, source_id, live)?;
        if cutoff.is_none() && !source.held_elsewhere && (source.active || source.partial_tail) {
            return Err(ConversationForkError::Busy);
        }
        let points = list_points(&source.records);
        let point = if let Some(cutoff) = cutoff {
            points
                .iter()
                .find(|point| point.sequence == cutoff)
                .ok_or(ConversationForkError::InvalidCutoff)?
        } else {
            points
                .last()
                .ok_or(ConversationForkError::NoCompletedTurn)?
        };
        // Edits retain durable physical sequence numbers, with gaps and a
        // shared sequence for the replacement TurnStarted/input pair. A chosen
        // terminal record is an exact cut, not an index into the effective Vec.
        let end = source
            .records
            .iter()
            .position(|record| record.sequence == point.sequence)
            .ok_or(ConversationForkError::InvalidCutoff)?;
        let prefix = &source.records[..=end];
        restore_history(
            prefix
                .get(1..)
                .ok_or(ConversationForkError::InvalidCutoff)?,
            None,
        )
        .map_err(|_| ConversationForkError::SourceUnavailable)?;
        let origin = ForkOrigin {
            thread_id: source_id.to_owned(),
            cutoff: point.sequence,
            requested_cutoff: cutoff,
            repository_root: (self.repository() != destination.repository())
                .then(|| self.repository().root().to_path_buf()),
        };
        let mut records = portable_records(prefix, target_id, origin.clone())?;
        if let ThreadEvent::ThreadCreated {
            repository_root, ..
        } = &mut records[0].event
        {
            *repository_root = destination.repository().root().to_path_buf();
        }
        restore_history(&records[1..], None)
            .map_err(|_| ConversationForkError::SourceUnavailable)?;
        // With a historical cutoff, current custom/automatic titles may describe
        // a later turn. Derive the branch title only from the selected point.
        let title = cutoff
            .is_none()
            .then(|| self.title(&source_path).ok().flatten())
            .flatten()
            .unwrap_or_else(|| point.label.clone());
        let title: String = title.chars().take(100).collect();
        write_fork(
            destination,
            &source_path,
            &target,
            &records,
            &format!("↳ {title}"),
        )?;
        Ok(ConversationFork {
            thread_id: target_id.to_owned(),
            cutoff: origin.cutoff,
        })
    }
}

fn existing_result(
    catalog: &ConversationCatalog,
    target: &Path,
    source_id: &str,
    target_id: &str,
    cutoff: Option<u64>,
) -> Result<Option<ConversationFork>, ConversationForkError> {
    match fs::symlink_metadata(target) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(ConversationForkError::Storage),
        Ok(_) => {}
    }
    let header = checked_root(target, target_id, catalog)
        .map_err(|_| ConversationForkError::ConflictingOperation)?;
    let Some(origin) = header
        .fork_origin
        .filter(|origin| origin.thread_id == source_id && origin.requested_cutoff == cutoff)
    else {
        return Err(ConversationForkError::ConflictingOperation);
    };
    Ok(Some(ConversationFork {
        thread_id: target_id.to_owned(),
        cutoff: origin.cutoff,
    }))
}

fn portable_records(
    prefix: &[ThreadRecord],
    target_id: &str,
    origin: ForkOrigin,
) -> Result<Vec<ThreadRecord>, ConversationForkError> {
    let mut target = Vec::with_capacity(prefix.len());
    let mut translated = std::collections::HashMap::new();
    for record in prefix {
        let original_sequence = record.sequence;
        let mut record = record.clone();
        record.thread_id = target_id.to_owned();
        record.sequence = target.len() as u64 + 1;
        match &mut record.event {
            ThreadEvent::ThreadCreated {
                fork_origin,
                usage_tracking,
                ..
            } => {
                *fork_origin = Some(origin.clone());
                *usage_tracking = true;
            }
            ThreadEvent::Unknown
            | ThreadEvent::WorldState { .. }
            | ThreadEvent::ModelUsageRecorded { .. }
            | ThreadEvent::DownshiftUsageRecorded { .. }
            | ThreadEvent::CompactionUsageRecorded { .. }
            | ThreadEvent::PostCompactionUsageUnreported { .. }
            | ThreadEvent::SkillsDiscoveryDirectory { .. }
            | ThreadEvent::CommandActivity { .. }
            | ThreadEvent::CommandCompletions { .. } => continue,
            ThreadEvent::TurnStarted {
                sampled_model_context,
                ..
            } => *sampled_model_context = None,
            ThreadEvent::PeerThreadMessage { historical, .. } => *historical = true,
            // This branch inherits a revised prefix, not a successful old
            // Turn. Only a materialized fork may persist this closure.
            ThreadEvent::TurnRevised => {}
            ThreadEvent::FunctionCallBatch {
                assistant_state, ..
            } => *assistant_state = assistant_state.public_transcript(true),
            ThreadEvent::AssistantMessage {
                assistant_state, ..
            }
            | ThreadEvent::AssistantMessageCommitted {
                assistant_state, ..
            } => *assistant_state = assistant_state.public_transcript(false),
            ThreadEvent::FunctionCallOutput { approval, .. }
            | ThreadEvent::SkillFunctionCallOutput { approval, .. } => *approval = None,
            ThreadEvent::WorldStateCompactionCheckpoint {
                summary,
                model_context,
                skill_usage,
                pending_collaboration,
                ..
            } => {
                record.event = ThreadEvent::SkillsCompactionCheckpoint {
                    compacted_through_sequence: record.sequence - 1,
                    summary: std::mem::take(summary),
                    model_context: *model_context,
                    pending_collaboration: std::mem::take(pending_collaboration),
                    skill_usage: std::mem::take(skill_usage),
                }
            }
            ThreadEvent::InputCompactionCheckpoint {
                compacted_through_sequence,
                world_state,
                preserved_inputs,
                tool_window,
                ..
            } => {
                *compacted_through_sequence = record.sequence - 1;
                *world_state = None;
                for reference in preserved_inputs {
                    reference.sequence = *translated
                        .get(&reference.sequence)
                        .ok_or(ConversationForkError::SourceUnavailable)?;
                }
                if let Some(window) = tool_window {
                    window
                        .remap(|sequence| translated.get(&sequence).copied())
                        .ok_or(ConversationForkError::SourceUnavailable)?;
                }
            }
            ThreadEvent::ImageCompactionCheckpoint {
                compacted_through_sequence,
                world_state,
                ..
            } => {
                *compacted_through_sequence = record.sequence - 1;
                *world_state = None;
            }
            ThreadEvent::SkillsCompactionCheckpoint {
                compacted_through_sequence,
                ..
            }
            | ThreadEvent::CollaborationCompactionCheckpoint {
                compacted_through_sequence,
                ..
            }
            | ThreadEvent::CompactionCheckpoint {
                compacted_through_sequence,
                ..
            } => {
                *compacted_through_sequence = record.sequence - 1;
            }
            _ => {}
        }
        translated.insert(original_sequence, record.sequence);
        target.push(record);
    }
    Ok(target)
}

struct Staging(PathBuf);
impl Drop for Staging {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn write_fork(
    catalog: &ConversationCatalog,
    source: &Path,
    target: &Path,
    records: &[ThreadRecord],
    title: &str,
) -> Result<(), ConversationForkError> {
    use std::io::BufWriter;
    let io = |_| ConversationForkError::Storage;
    let dir = catalog.workspace_dir();
    let staging = dir.join(format!(
        ".fork-stage-{}-{}",
        std::process::id(),
        STAGING_SEQUENCE.fetch_add(1, Ordering::Relaxed)
    ));
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(&staging).map_err(io)?;
    let staging = Staging(staging);
    let logfile = staging
        .0
        .join(target.file_name().ok_or(ConversationForkError::Storage)?);
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut output = BufWriter::new(options.open(&logfile).map_err(io)?);
    for record in records {
        serde_json::to_writer(&mut output, record).map_err(|_| ConversationForkError::Storage)?;
        output.write_all(b"\n").map_err(io)?;
    }
    output.flush().map_err(io)?;
    output.get_ref().sync_all().map_err(io)?;
    drop(output);
    let mut store = JsonlThreadStore::open(&logfile).map_err(|_| ConversationForkError::Storage)?;
    ThreadPermissionStore::create(&store, ApprovalMode::Ask)
        .map_err(|_| ConversationForkError::Storage)?;
    crate::conversation_catalog::write_fork_title(&logfile, title)
        .map_err(|_| ConversationForkError::Storage)?;
    let mut copied = HashSet::new();
    let mut bytes = 0_usize;
    for record in records {
        if let ThreadEvent::ImageUserMessageSubmitted {
            image_attachments, ..
        } = &record.event
        {
            for reference in image_attachments {
                if !copied.insert(&reference.id) {
                    continue;
                }
                // A missing or damaged historical attachment stays unavailable,
                // as it would in the original. Never open its original user path.
                if let Ok(image) = images::read_blob(source, reference) {
                    bytes += reference.byte_len;
                    if bytes > MAX_ATTACHMENT_BYTES {
                        return Err(ConversationForkError::TooLarge);
                    }
                    store
                        .stage_user_images(std::slice::from_ref(&image))
                        .map_err(|_| ConversationForkError::Storage)?;
                }
            }
        }
    }
    drop(store);
    let mut published = Vec::new();
    let result = (|| {
        for extension in ["permissions.json", "title.json"] {
            let file = logfile.with_extension(extension);
            let path = target.with_extension(extension);
            link_identical_or_new(&file, &path, &mut published)?;
        }
        let from = images::directory(&logfile);
        if from.is_dir() {
            let to = images::directory(target);
            if let Err(error) = builder.create(&to) {
                if error.kind() != ErrorKind::AlreadyExists
                    || !fs::symlink_metadata(&to)
                        .is_ok_and(|metadata| metadata.file_type().is_dir())
                    || fs::canonicalize(&to).ok().as_ref() != Some(&to)
                {
                    return Err(ConversationForkError::Storage);
                }
            } else {
                published.push(to.clone());
            }
            for entry in fs::read_dir(&from).map_err(io)? {
                let entry = entry.map_err(io)?;
                let path = to.join(entry.file_name());
                link_identical_or_new(&entry.path(), &path, &mut published)?;
            }
            sync_dir(&to)?;
        }
        sync_dir(dir)?;
        // A single no-replace publication makes the complete branch discoverable.
        fs::hard_link(&logfile, target).map_err(io)?;
        Ok(())
    })();
    if result.is_err() {
        for path in published.into_iter().rev() {
            if path.is_dir() {
                let _ = fs::remove_dir(&path);
            } else {
                let _ = fs::remove_file(&path);
            }
        }
        return result;
    }
    // If disk sync is uncertain now, do not remove any named files; read back
    // this operation's target ID before retrying.
    sync_dir(dir)
}

fn link_identical_or_new(
    from: &Path,
    to: &Path,
    published: &mut Vec<PathBuf>,
) -> Result<(), ConversationForkError> {
    match fs::hard_link(from, to) {
        Ok(()) => {
            published.push(to.to_path_buf());
            Ok(())
        }
        Err(error)
            if error.kind() == ErrorKind::AlreadyExists
                && fs::symlink_metadata(to).is_ok_and(|m| m.file_type().is_file())
                && fs::metadata(from)
                    .ok()
                    .zip(fs::metadata(to).ok())
                    .is_some_and(|(a, b)| a.len() == b.len())
                && fs::read(from)
                    .ok()
                    .zip(fs::read(to).ok())
                    .is_some_and(|(a, b)| a == b) =>
        {
            Ok(())
        }
        _ => Err(ConversationForkError::Storage),
    }
}

fn sync_dir(dir: &Path) -> Result<(), ConversationForkError> {
    #[cfg(unix)]
    File::open(dir)
        .and_then(|file| file.sync_all())
        .map_err(|_| ConversationForkError::Storage)?;
    #[cfg(not(unix))]
    let _ = dir;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{HistoryEntry, TaskKind, user_image::PreparedUserImage};

    fn fixture() -> (tempfile::TempDir, ConversationCatalog, JsonlThreadStore) {
        let root = tempfile::tempdir().unwrap();
        let repo = root.path().join("repo");
        fs::create_dir(&repo).unwrap();
        let repo = RepositoryBinding::new(repo).unwrap();
        let catalog = ConversationCatalog::at(root.path().join("state"), repo).unwrap();
        let store = catalog.create("source").unwrap();
        (root, catalog, store)
    }

    #[test]
    fn worktree_fork_rebinds_exact_prefix_without_touching_source() {
        let (root, catalog, mut store) = fixture();
        start(&mut store, 1, "first target");
        let cutoff = finish(&mut store, 1, "first answer");
        start(&mut store, 2, "later target");
        finish(&mut store, 2, "later answer");
        let source_bytes = fs::read(store.path()).unwrap();
        let live = store.read_handle();
        let repo = root.path().join("isolated");
        fs::create_dir(&repo).unwrap();
        let destination = ConversationCatalog::at(
            root.path().join("state"),
            RepositoryBinding::new(&repo).unwrap(),
        )
        .unwrap();
        catalog
            .fork_conversation_into(
                &destination,
                "source",
                "fork-isolated",
                Some(cutoff),
                Some(&live),
            )
            .unwrap();
        let fork =
            JsonlThreadStore::inspect(destination.workspace_dir().join("fork-isolated.jsonl"))
                .unwrap();
        assert_eq!(fork.repository(), destination.repository());
        let text = fs::read_to_string(fork.path()).unwrap();
        assert!(text.contains("first target"));
        assert!(!text.contains("later target"));
        assert_eq!(fs::read(store.path()).unwrap(), source_bytes);
    }

    fn start(store: &mut JsonlThreadStore, turn: u64, question: &str) {
        store
            .append(
                "source-s",
                turn,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        store
            .append(
                "source-s",
                turn,
                None,
                ThreadEvent::UserMessage {
                    content: question.to_owned(),
                },
            )
            .unwrap();
    }

    fn finish(store: &mut JsonlThreadStore, turn: u64, answer: &str) -> u64 {
        store
            .append(
                "source-s",
                turn,
                Some(1),
                ThreadEvent::AssistantMessage {
                    content: answer.to_owned(),
                    assistant_state: Default::default(),
                },
            )
            .unwrap();
        store
            .append(
                "source-s",
                turn,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        store.next_sequence - 1
    }

    fn submit(store: &mut JsonlThreadStore, turn: u64, id: &str, text: &str) -> EditInputAnchor {
        store
            .append(
                "source-s",
                turn,
                None,
                ThreadEvent::UserMessageSubmitted {
                    input_id: id.into(),
                    content: text.into(),
                },
            )
            .unwrap();
        EditInputAnchor {
            sequence: store.next_sequence - 1,
            input_id: id.into(),
            session_id: "source-s".into(),
            turn_id: turn,
        }
    }

    fn replace(store: &mut JsonlThreadStore, turn: u64, anchor: EditInputAnchor, text: &str) {
        store
            .append(
                "source-s",
                turn,
                None,
                ThreadEvent::InputReplacement {
                    anchor,
                    operation_id: format!("edit-{turn}"),
                    input_id: format!("replacement-{turn}"),
                    content: text.into(),
                    sampled_model_context: None,
                    image_attachments: vec![],
                    selections: vec![],
                },
            )
            .unwrap();
    }

    #[test]
    fn edited_fork_uses_durable_cutoff_not_effective_vector_index() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "retained first");
        let first = finish(&mut source, 1, "retained answer");
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        let old = submit(&mut source, 2, "old-input", "excluded question");
        let excluded = finish(&mut source, 2, "excluded answer");
        replace(&mut source, 3, old, "replacement question");
        let latest = finish(&mut source, 3, "replacement answer");
        let before = fs::read(source.path()).unwrap();
        let live = source.read_handle();
        let points = catalog.fork_points("source", Some(&live)).unwrap();
        assert_eq!(
            points.points.iter().map(|p| p.sequence).collect::<Vec<_>>(),
            [latest, first]
        );
        assert_eq!(
            catalog.fork_conversation("source", "fork-stale", Some(excluded), Some(&live)),
            Err(ConversationForkError::InvalidCutoff)
        );
        let result = catalog
            .fork_conversation("source", "fork-edited", None, Some(&live))
            .unwrap();
        assert_eq!(result.cutoff, latest);
        let target_path = catalog.workspace_dir().join("fork-edited.jsonl");
        let target = JsonlThreadStore::open(&target_path).unwrap();
        let history = format!("{:?}", target.restored_history().entries());
        assert!(
            history.contains("retained first")
                && history.contains("replacement question")
                && history.contains("replacement answer"),
            "{history}"
        );
        assert!(!history.contains("excluded"), "{history}");
        assert_eq!(fs::read(source.path()).unwrap(), before);
        drop(target);
        // A materialized branch's records are contiguous again and can itself fork.
        catalog
            .fork_conversation("fork-edited", "fork-again", None, None)
            .unwrap();
        catalog
            .fork_conversation("source", "fork-before-edit", Some(first), Some(&live))
            .unwrap();
        let earlier =
            JsonlThreadStore::open(catalog.workspace_dir().join("fork-before-edit.jsonl")).unwrap();
        assert!(!format!("{:?}", earlier.restored_history().entries()).contains("replacement"));
    }

    #[test]
    fn edited_steer_fork_keeps_real_prefix_without_inventing_a_completed_turn() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "initial question");
        source
            .append(
                "source-s",
                1,
                Some(1),
                ThreadEvent::AssistantMessageCommitted {
                    content: "committed progress".into(),
                    assistant_state: Default::default(),
                },
            )
            .unwrap();
        let old = submit(&mut source, 1, "steer-old", "excluded steer");
        finish(&mut source, 1, "excluded final");
        replace(&mut source, 2, old, "replacement steer");
        let latest = finish(&mut source, 2, "replacement final");
        let live = source.read_handle();
        let points = catalog.fork_points("source", Some(&live)).unwrap();
        assert_eq!(
            points.points.iter().map(|p| p.sequence).collect::<Vec<_>>(),
            [latest]
        );
        catalog
            .fork_conversation("source", "fork-steer", None, Some(&live))
            .unwrap();
        let path = catalog.workspace_dir().join("fork-steer.jsonl");
        let target = JsonlThreadStore::open(&path).unwrap();
        let history = format!("{:?}", target.restored_history().entries());
        assert!(
            history.contains("initial question")
                && history.contains("committed progress")
                && history.contains("replacement steer"),
            "{history}"
        );
        assert!(!history.contains("excluded"), "{history}");
        let (records, _) = parse_records(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            records
                .iter()
                .filter(|r| matches!(r.event, ThreadEvent::TurnCompleted { .. }))
                .count(),
            1
        );
        assert_eq!(
            records
                .iter()
                .filter(|r| matches!(r.event, ThreadEvent::TurnRevised))
                .count(),
            1
        );
        let fork_live = target.read_handle();
        let choices = catalog.fork_points("fork-steer", Some(&fork_live)).unwrap();
        assert_eq!(choices.points.len(), 1);
        catalog
            .fork_conversation("fork-steer", "fork-steer-again", None, Some(&fork_live))
            .unwrap();
    }

    #[test]
    fn working_model_sidecar_archives_with_owner_and_does_not_follow_fork() {
        let (_root, catalog, mut source) = fixture();
        let choice = SavedModelIdentity {
            profile_name: "profile-source".into(),
            service_id: "fixture-service".into(),
            model: "source-model".into(),
            protocol: crate::model::ModelProtocol::Responses,
            reasoning: crate::model::ReasoningPolicy::Off,
        };
        source.set_working_model_selection(choice.clone()).unwrap();
        let original = source.path().to_path_buf();
        let original_sidecar = working_model::path(&original);
        start(&mut source, 1, "first question");
        finish(&mut source, 1, "first answer");

        let target = catalog.workspace_dir().join("fork-no-model.jsonl");
        let target_sidecar = working_model::path(&target);
        fs::write(&target_sidecar, b"orphan metadata").unwrap();
        let live = source.read_handle();
        assert_eq!(
            catalog.fork_conversation("source", "fork-no-model", None, Some(&live)),
            Err(ConversationForkError::Storage)
        );
        assert!(!target.exists());
        fs::remove_file(&target_sidecar).unwrap();
        catalog
            .fork_conversation("source", "fork-no-model", None, Some(&live))
            .unwrap();
        assert!(!target_sidecar.exists());
        assert!(
            JsonlThreadStore::inspect(&target)
                .unwrap()
                .working_model_selection()
                .is_none()
        );
        assert_eq!(source.working_model_selection(), Some(&choice));
        drop(source);

        catalog.archive(&original).unwrap();
        assert!(original_sidecar.is_file());
        assert_eq!(
            JsonlThreadStore::inspect(&original)
                .unwrap()
                .working_model_selection(),
            Some(&choice)
        );
        catalog.restore(&original).unwrap();
        let revived = JsonlThreadStore::open(&original).unwrap();
        assert_eq!(revived.working_model_selection(), Some(&choice));
        drop(revived);

        catalog.archive(&original).unwrap();
        assert_eq!(catalog.delete_archived(&original).unwrap(), None);
        assert!(!original_sidecar.exists());
        assert!(target.is_file());
    }

    #[test]
    fn rewind_fork_before_first_and_later_turn_preserves_original() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "first");
        finish(&mut source, 1, "answer");
        start(&mut source, 2, "second");
        finish(&mut source, 2, "answer2");
        let bytes = fs::read(source.path()).unwrap();
        let live = source.read_handle();
        let first = catalog
            .fork_before_turn("source", "fork-rewind-first", "source-s", 1, Some(&live))
            .unwrap();
        let empty = JsonlThreadStore::open(
            catalog
                .workspace_dir()
                .join(format!("{}.jsonl", first.thread_id)),
        )
        .unwrap();
        assert!(empty.restored_history().entries().is_empty());
        let second = catalog
            .fork_before_turn("source", "fork-rewind-second", "source-s", 2, Some(&live))
            .unwrap();
        let previous = JsonlThreadStore::open(
            catalog
                .workspace_dir()
                .join(format!("{}.jsonl", second.thread_id)),
        )
        .unwrap();
        assert_eq!(previous.restored_history().entries().len(), 2);
        assert_eq!(fs::read(source.path()).unwrap(), bytes);
        assert_eq!(
            catalog
                .rewind_boundaries("source", Some(&live))
                .unwrap()
                .0
                .len(),
            2
        );
    }

    #[test]
    fn rewind_service_three_modes_and_source_busy() {
        use crate::rewind::{
            TurnCheckpoint,
            service::{RewindCommand, RewindMode, handle},
        };
        let (_root, catalog, mut source) = fixture();
        let root = catalog.repository().root();
        fs::write(root.join("a"), "before").unwrap();
        start(&mut source, 1, "edit file");
        let checkpoint =
            TurnCheckpoint::begin(source.path(), root, "source", "source-s", 1).unwrap();
        crate::rewind::before_edit("source", "source-s", 1, &root.join("a")).unwrap();
        fs::write(root.join("a"), "after").unwrap();
        assert!(
            handle(
                &catalog,
                "source",
                Some(&source.read_handle()),
                RewindCommand::List
            )
            .is_err()
        );
        checkpoint.finish().unwrap();
        drop(checkpoint);
        finish(&mut source, 1, "done");
        let live = source.read_handle();
        let list = handle(&catalog, "source", Some(&live), RewindCommand::List).unwrap();
        let id = list["points"][0]["id"].as_str().unwrap().to_owned();
        let preview = handle(
            &catalog,
            "source",
            Some(&live),
            RewindCommand::Preview {
                id: id.clone(),
                diff_offset: 0,
            },
        )
        .unwrap();
        let token = preview["token"].as_str().unwrap().to_owned();
        let conversation = handle(
            &catalog,
            "source",
            Some(&live),
            RewindCommand::Confirm {
                id: id.clone(),
                token: token.clone(),
                mode: RewindMode::Conversation,
                overwrite: false,
                target_id: "fork-conversation-only".into(),
            },
        )
        .unwrap();
        assert!(conversation["fork"].is_object());
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "after");
        let result = handle(
            &catalog,
            "source",
            Some(&live),
            RewindCommand::Confirm {
                id: id.clone(),
                token: token.clone(),
                mode: RewindMode::CodeAndConversation,
                overwrite: false,
                target_id: "fork-both".into(),
            },
        )
        .unwrap();
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "before");
        assert!(result["fork"].is_object());
        let undo = result["undoId"].as_str().unwrap();
        let preview = handle(
            &catalog,
            "source",
            Some(&live),
            RewindCommand::Preview {
                id: undo.into(),
                diff_offset: 0,
            },
        )
        .unwrap();
        let code = handle(
            &catalog,
            "source",
            Some(&live),
            RewindCommand::Confirm {
                id: undo.into(),
                token: preview["token"].as_str().unwrap().into(),
                mode: RewindMode::Code,
                overwrite: false,
                target_id: "unused".into(),
            },
        )
        .unwrap();
        assert!(code["fork"].is_null());
        assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "after");
    }

    #[test]
    fn latest_fork_preserves_source_and_is_reopenable_without_copying_approval_mode() {
        let (_root, catalog, mut source) = fixture();
        ThreadPermissionStore::create(&source, ApprovalMode::FullAccess).unwrap();
        assert_eq!(
            catalog.fork_conversation("source", "fork-empty", None, Some(&source.read_handle())),
            Err(ConversationForkError::NoCompletedTurn)
        );
        start(&mut source, 1, "first question");
        let expected_cutoff = finish(&mut source, 1, "first answer");
        let before = fs::read(source.path()).unwrap();
        let result = catalog
            .fork_conversation("source", "fork-first", None, Some(&source.read_handle()))
            .unwrap();
        assert_eq!(result.cutoff, expected_cutoff);
        assert_eq!(fs::read(source.path()).unwrap(), before);
        let target_path = catalog.workspace_dir().join("fork-first.jsonl");
        let target = JsonlThreadStore::open(&target_path).unwrap();
        assert_eq!(target.thread_id(), "fork-first");
        assert_eq!(
            JsonlThreadStore::fork_origin(&target_path),
            Ok(Some(("source".into(), expected_cutoff)))
        );
        assert_eq!(
            ThreadPermissionStore::open(&target).unwrap().mode(),
            ApprovalMode::Ask
        );
        assert_eq!(
            ThreadPermissionStore::open(&source).unwrap().mode(),
            ApprovalMode::FullAccess
        );
        assert!(target.restored_history().entries().iter().any(
            |entry| matches!(entry, HistoryEntry::AssistantMessage(text) if text == "first answer")
        ));
        assert!(
            catalog
                .title(&target_path)
                .unwrap()
                .unwrap()
                .contains("first question")
        );
        drop(target);

        start(&mut source, 2, "later question");
        finish(&mut source, 2, "later answer");
        // A lost response can resolve to the exact original fork, not a fresh latest slice.
        start(&mut source, 3, "new work after lost receipt");
        assert_eq!(
            catalog.fork_receipt("source", "fork-first", None),
            Ok(Some(result.clone()))
        );
        assert_eq!(
            catalog.fork_receipt("source", "fork-never-created", None),
            Ok(None)
        );
        assert_eq!(
            catalog.fork_conversation("source", "fork-first", None, None),
            Ok(result)
        );
        assert_eq!(
            catalog.fork_conversation("source", "fork-first", Some(expected_cutoff), None),
            Err(ConversationForkError::ConflictingOperation)
        );
    }

    #[test]
    fn a_sidecar_write_failure_before_publication_exposes_no_half_conversation() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "first");
        let cutoff = finish(&mut source, 1, "answer");
        let source_before = fs::read(source.path()).unwrap();
        let target = catalog.workspace_dir().join("fork-conflict.jsonl");
        let blocked = target.with_extension("title.json");
        fs::write(&blocked, b"existing unrelated staged bytes").unwrap();

        assert_eq!(
            catalog.fork_conversation(
                "source",
                "fork-conflict",
                Some(cutoff),
                Some(&source.read_handle())
            ),
            Err(ConversationForkError::Storage)
        );
        assert!(!target.exists());
        assert_eq!(
            fs::read(&blocked).unwrap(),
            b"existing unrelated staged bytes"
        );
        assert_eq!(fs::read(source.path()).unwrap(), source_before);
        assert!(
            !fs::read_dir(catalog.workspace_dir())
                .unwrap()
                .flatten()
                .any(|entry| entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".fork-stage-"))
        );
        fs::remove_file(blocked).unwrap();
        assert_eq!(
            catalog
                .fork_conversation(
                    "source",
                    "fork-conflict",
                    Some(cutoff),
                    Some(&source.read_handle())
                )
                .unwrap()
                .cutoff,
            cutoff
        );
    }

    #[test]
    fn pending_target_is_not_a_definite_refusal_of_a_previous_operation() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "first");
        finish(&mut source, 1, "answer");
        let target = catalog.workspace_dir().join("fork-pending.jsonl");
        let pending = acquire_thread_lock(&target).unwrap();
        assert_eq!(
            catalog.fork_receipt("source", "fork-pending", None),
            Err(ConversationForkError::InProgress)
        );
        assert_eq!(
            catalog.fork_conversation("source", "fork-pending", None, Some(&source.read_handle())),
            Err(ConversationForkError::InProgress)
        );
        drop(pending);
        assert_eq!(
            catalog.fork_receipt("source", "fork-pending", None),
            Ok(None)
        );
    }

    #[test]
    fn compaction_inputs_come_from_the_effective_edit_and_do_not_restore_the_old_request() {
        let (_root, _, mut source) = fixture();
        start(&mut source, 1, "retained task boundary");
        finish(&mut source, 1, "prior answer");
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        let old = submit(&mut source, 2, "obsolete", "old permission wording");
        finish(&mut source, 2, "obsolete answer");
        replace(&mut source, 3, old, "new instruction");
        let inputs = source.compaction_user_inputs().unwrap();
        assert_eq!(inputs.references.len(), 2);
        assert_eq!(
            inputs.references[1].input_id.as_deref(),
            Some("replacement-3")
        );
        source
            .compact_with_user_inputs(
                "summary".into(),
                false,
                vec![],
                Default::default(),
                None,
                inputs,
                None,
            )
            .unwrap();
        finish(&mut source, 3, "final answer");
        let path = source.path().to_owned();
        assert!(
            String::from_utf8(fs::read(&path).unwrap())
                .unwrap()
                .contains("old permission wording")
        );
        drop(source);
        let reopened = JsonlThreadStore::open(path).unwrap();
        let users: Vec<_> = reopened
            .restored_history()
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::UserMessage(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(users, ["retained task boundary", "new instruction"]);
    }

    #[test]
    fn execution_handoff_survives_reload_and_two_compactions_with_reused_ids() {
        use crate::history::FailedExecution;
        let (_root, _, mut store) = fixture();
        let path = store.path().to_owned();
        for turn in [1, 2] {
            start(&mut store, turn, "test");
            let calls = (1..=2)
                .map(|call_id| PersistedCall {
                    call_id,
                    provider_call_id: format!("provider-{call_id}"),
                    tool_name: "read_file".into(),
                    arguments: "{}".into(),
                })
                .collect();
            store
                .append(
                    "source-s",
                    turn,
                    Some(1),
                    ThreadEvent::FunctionCallBatch {
                        calls,
                        assistant_state: Default::default(),
                    },
                )
                .unwrap();
            for call_id in [1, 2] {
                let is_error = turn == 1 && call_id == 1;
                store
                    .append(
                        "source-s",
                        turn,
                        Some(1),
                        ThreadEvent::FunctionCallOutput {
                            call_id,
                            is_error,
                            content: "secret".into(),
                            approval: None,
                            failed_execution: is_error
                                .then_some(FailedExecution::StartedUnconfirmed),
                        },
                    )
                    .unwrap();
            }
            let (inputs, projection) = store.compaction_inputs_and_source().unwrap();
            if turn == 1 {
                let projection = projection.unwrap();
                let (indices, _) = projection.suffix(&std::collections::HashSet::new());
                let window = projection.window(&indices, 3).unwrap();
                let mut retained = String::new();
                store
                    .append_execution_handoff(&mut retained, Some(&window))
                    .unwrap();
                assert!(retained.is_empty());
            }
            let mut summary = "summary".to_string();
            store.append_execution_handoff(&mut summary, None).unwrap();
            assert_eq!(summary.matches("started_unconfirmed").count(), 1);
            assert!(summary.contains(r#""call_id":2"#));
            assert!(!summary.contains(r#""turn":2"#));
            assert!(!summary.contains("secret"));
            store
                .compact_with_user_inputs(
                    summary.clone(),
                    false,
                    vec![],
                    Default::default(),
                    None,
                    inputs,
                    None,
                )
                .unwrap();
            finish(&mut store, turn, "answer");
            drop(store);
            store = JsonlThreadStore::open(&path).unwrap();
            assert!(store.restored_history().entries().iter().any(
                |entry| matches!(entry,HistoryEntry::CompactionSummary(text) if *text==summary)
            ));
        }
    }

    #[test]
    fn fork_remaps_retained_tool_window_without_replaying_or_editing_source() {
        let (_root, catalog, mut source) = fixture();
        // This header changes every source record's sequence number on fork.
        let removed_on_fork = source.path().parent().unwrap().join("window-skills");
        source
            .ensure_skills_discovery_directory(&removed_on_fork)
            .unwrap();
        start(&mut source, 1, "keep only committed facts");
        source
            .append(
                "source-s",
                1,
                Some(1),
                ThreadEvent::FunctionCallBatch {
                    calls: vec![PersistedCall::from_call(
                        &crate::history::FunctionCall::new(
                            crate::history::CallId::new(1),
                            crate::history::ProviderCallId::new("source-call"),
                            "read_file",
                            "{}",
                        ),
                    )],
                    assistant_state: crate::history::AssistantState::default(),
                },
            )
            .unwrap();
        source
            .append(
                "source-s",
                1,
                Some(1),
                ThreadEvent::FunctionCallOutput {
                    call_id: 1,
                    content: "real retained tool result".into(),
                    is_error: false,
                    failed_execution: None,
                    approval: None,
                },
            )
            .unwrap();
        let (inputs, projection) = source.compaction_inputs_and_source().unwrap();
        let projection = projection.unwrap();
        let (indices, _) = projection.suffix(&std::collections::HashSet::new());
        let window = Some(projection.window(&indices, 7).unwrap());
        source
            .compact_with_user_inputs(
                "older history".into(),
                false,
                vec![],
                Default::default(),
                None,
                inputs,
                window,
            )
            .unwrap();
        finish(&mut source, 1, "answer");
        let before = fs::read(source.path()).unwrap();
        catalog
            .fork_conversation(
                "source",
                "fork-tool-window",
                None,
                Some(&source.read_handle()),
            )
            .unwrap();
        assert_eq!(fs::read(source.path()).unwrap(), before);
        let fork =
            JsonlThreadStore::open(catalog.workspace_dir().join("fork-tool-window.jsonl")).unwrap();
        assert!(fork.restored_history().entries().iter().any(|entry| matches!(
            entry, HistoryEntry::FunctionCallOutput(output) if output.content() == "real retained tool result"
        )));
        assert_eq!(fork.next_call_id(), 7);
    }

    #[test]
    fn fork_remaps_compaction_input_references_with_legacy_and_exact_ids() {
        let (_root, catalog, mut source) = fixture();
        let removed_on_fork = source.path().parent().unwrap().join("fixture-skills");
        source
            .ensure_skills_discovery_directory(&removed_on_fork)
            .unwrap();
        start(&mut source, 1, "retain the actual task");
        finish(&mut source, 1, "old answer");
        start(&mut source, 2, "continue");
        submit(&mut source, 2, "same-text-1", "continue");
        submit(&mut source, 2, "same-text-2", "continue");
        let inputs = source.compaction_user_inputs().unwrap();
        assert_eq!(inputs.references.len(), 4);
        source
            .compact_with_user_inputs(
                "historical summary".into(),
                false,
                vec![],
                Default::default(),
                None,
                inputs,
                None,
            )
            .unwrap();
        let cutoff = finish(&mut source, 2, "new answer");
        let source_before = fs::read(source.path()).unwrap();
        catalog
            .fork_conversation(
                "source",
                "fork-input-refs",
                Some(cutoff),
                Some(&source.read_handle()),
            )
            .unwrap();
        let branch =
            JsonlThreadStore::open(catalog.workspace_dir().join("fork-input-refs.jsonl")).unwrap();
        let users: Vec<_> = branch
            .restored_history()
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::UserMessage(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(
            users,
            ["retain the actual task", "continue", "continue", "continue"]
        );
        assert_eq!(fs::read(source.path()).unwrap(), source_before);
    }

    #[test]
    fn selected_cut_discards_later_compaction_and_pending_turn_without_stopping_source() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "first");
        source
            .append(
                "source-s",
                1,
                Some(1),
                ThreadEvent::FunctionCallBatch {
                    calls: vec![PersistedCall {
                        call_id: 1,
                        provider_call_id: "wire".into(),
                        tool_name: "read_file".into(),
                        arguments: "{}".into(),
                    }],
                    assistant_state: Default::default(),
                },
            )
            .unwrap();
        source
            .append(
                "source-s",
                1,
                Some(1),
                ThreadEvent::FunctionCallOutput {
                    call_id: 1,
                    content: "original tool result".into(),
                    is_error: false,
                    failed_execution: None,
                    approval: None,
                },
            )
            .unwrap();
        let seq = finish(&mut source, 1, "early response");
        start(&mut source, 2, "later input");
        finish(&mut source, 2, "later output");
        source.compact("later summary must not leak").unwrap();
        start(&mut source, 3, "still running");
        let before = fs::read(source.path()).unwrap();
        let live = source.read_handle();
        let choices = catalog.fork_points("source", Some(&live)).unwrap();
        assert!(choices.active);
        assert_eq!(
            choices
                .points
                .iter()
                .map(|point| point.label.as_str())
                .collect::<Vec<_>>(),
            ["later input", "first"]
        );
        let held_choices = catalog.fork_points("source", None).unwrap();
        assert!(held_choices.active);
        assert_eq!(
            held_choices
                .points
                .iter()
                .map(|point| point.label.as_str())
                .collect::<Vec<_>>(),
            ["later input", "first"]
        );
        let held_fork = catalog
            .fork_conversation("source", "fork-from-held", None, None)
            .unwrap();
        assert_eq!(held_fork.cutoff, held_choices.points[0].sequence);
        assert_eq!(
            catalog.fork_conversation("source", "fork-no-tail", None, Some(&live)),
            Err(ConversationForkError::Busy)
        );
        assert_eq!(
            catalog.fork_conversation("source", "fork-invalid-cut", Some(seq - 1), Some(&live)),
            Err(ConversationForkError::InvalidCutoff)
        );
        catalog
            .fork_conversation("source", "fork-earlier", Some(seq), Some(&live))
            .unwrap();
        assert_eq!(fs::read(source.path()).unwrap(), before);
        let fork =
            JsonlThreadStore::open(catalog.workspace_dir().join("fork-earlier.jsonl")).unwrap();
        let history = format!("{:?}", fork.restored_history().entries());
        assert!(
            history.contains("original tool result") && history.contains("early response"),
            "{history}"
        );
        assert!(
            !history.contains("later") && !history.contains("still running"),
            "{history}"
        );
        finish(&mut source, 3, "completed independently");
    }

    #[test]
    fn retains_public_process_messages_without_native_or_private_replay() {
        use crate::history::{AssistantState, ResponsesReplayScope, ResponsesReplyState};
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "diagram request");
        let mut public = AssistantState {
            responses: Some(ResponsesReplyState::new(
                ResponsesReplayScope {
                    connection: "original account".into(),
                    endpoint: "original endpoint".into(),
                    model: "original model".into(),
                },
                "old reply ID".into(),
                vec![
                    serde_json::json!({"type":"reasoning","id":"r",
                        "summary":[{"type":"summary_text","text":"discard private reasoning"}],
                        "encrypted_content":"discard opaque replay"}),
                    serde_json::json!({"type":"message","id":"m","role":"assistant","phase":"commentary",
                        "content":[{"type":"output_text","text":"public progress"}]}),
                    serde_json::json!({"type":"message","id":"m-final","role":"assistant","phase":"final_answer",
                        "content":[{"type":"output_text","text":"diagram answer"}]}),
                ],
            ).unwrap()),
            ..Default::default()
        };
        source
            .append(
                "source-s",
                1,
                Some(1),
                ThreadEvent::AssistantMessage {
                    content: "diagram answer".into(),
                    assistant_state: public.clone(),
                },
            )
            .unwrap();
        source
            .append(
                "source-s",
                1,
                None,
                ThreadEvent::TurnCompleted { elapsed_ms: None },
            )
            .unwrap();
        catalog
            .fork_conversation("source", "fork-public", None, Some(&source.read_handle()))
            .unwrap();
        let fork_path = catalog.workspace_dir().join("fork-public.jsonl");
        let snapshot = JsonlThreadStore::read_display_snapshot(&fork_path).unwrap();
        assert!(snapshot.entries.iter().any(|entry| matches!(
            entry, ThreadDisplayEntry::AssistantProcessMessage{ content, .. } if content == "public progress"
        )));
        let fork = JsonlThreadStore::open(&fork_path).unwrap();
        assert!(fork.restored_history().entries().iter().any(|entry| matches!(
            entry, HistoryEntry::AssistantMessageWithState { content, state }
                if content == "diagram answer" && state.process_messages == ["public progress"] && state.responses.is_none()
        )));
        let bytes = fs::read_to_string(&fork_path).unwrap();
        for secret in [
            "discard private reasoning",
            "discard opaque replay",
            "original account",
            "old reply ID",
        ] {
            assert!(
                !bytes.contains(secret),
                "fork retained provider state: {secret}"
            );
        }
        public = public.public_transcript(true);
        assert_eq!(public.text.as_deref(), Some("public progress"));
        assert_eq!(public.process_messages, ["public progress"]);
    }

    #[test]
    fn retains_committed_compaction_tail_as_history_not_a_running_child() {
        use crate::collaboration_input::{
            CollaborationKind, CollaborationMessage, CollaborationSource,
        };
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "first input");
        finish(&mut source, 1, "first response");
        let committed = CollaborationMessage {
            id: "historical-collaboration-id".into(),
            source: CollaborationSource {
                thread_id: "historical-child-id".into(),
                session_id: "historical-child-session".into(),
                turn_id: Some(1),
            },
            kind: CollaborationKind::Result,
            content: "committed collaboration before cutoff".into(),
            trigger_ids: Vec::new(),
        };
        source
            .compact_with_pending_collaboration("historical summary".into(), false, vec![committed])
            .unwrap();
        start(&mut source, 2, "last input");
        finish(&mut source, 2, "last response");
        let live = source.read_handle();
        catalog
            .fork_conversation("source", "fork-compacted", None, Some(&live))
            .unwrap();
        let path = catalog.workspace_dir().join("fork-compacted.jsonl");
        let fork = JsonlThreadStore::open(path).unwrap();
        assert!(matches!(fork.restored_history().entries().first(),
            Some(HistoryEntry::CompactionSummary(text)) if text == "historical summary"));
        assert!(fork.restored_history().entries().iter().any(|entry| matches!(
            entry, HistoryEntry::Collaboration(message) if message.content == "committed collaboration before cutoff"
        )));
        assert!(
            !fork
                .restored_history()
                .entries()
                .iter()
                .any(|entry| matches!(
                    entry, HistoryEntry::UserMessage(text) if text == "first input"
                ))
        );
    }

    #[test]
    fn peer_downshift_preserves_typed_current_input_in_cold_recovery() {
        use crate::collaboration_input::PeerThreadInput;
        let (_root, _, mut source) = fixture();
        start(&mut source, 1, "previous human input");
        finish(&mut source, 1, "prior assistant answer");
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        let peer = PeerThreadInput::new(
            "downshift-dispatch".into(),
            "other".into(),
            "Other".into(),
            "/other-project".into(),
            "keep precise Peer provenance".into(),
            false,
        )
        .unwrap();
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::PeerThreadMessage {
                    input: peer.clone(),
                    historical: false,
                },
            )
            .unwrap();
        let retained = HistoryEntry::PeerThread(peer);
        source
            .compact_downshift(
                "portable summary from larger model".into(),
                vec![],
                Default::default(),
                None,
                vec![retained.clone()],
            )
            .unwrap();
        let expected = [
            HistoryEntry::CompactionSummary("portable summary from larger model".into()),
            retained,
        ];
        assert_eq!(source.restored_history().entries(), expected);
        finish(&mut source, 2, "smaller model Peer answer");
        let path = source.path().to_owned();
        drop(source);
        let cold = JsonlThreadStore::open(path).unwrap();
        assert_eq!(
            cold.restored_history().entries(),
            [
                expected[0].clone(),
                expected[1].clone(),
                HistoryEntry::AssistantMessage("smaller model Peer answer".into()),
            ]
        );
    }

    #[test]
    fn active_peer_compaction_pin_stays_typed_after_fork_without_live_dispatch() {
        use crate::collaboration_input::PeerThreadInput;
        let (_root, catalog, mut source) = fixture();
        let input = PeerThreadInput::new(
            "dispatch-1".into(),
            "other-thread".into(),
            "Source".into(),
            "/fixture-source".into(),
            "same text".into(),
            false,
        )
        .unwrap();
        start(&mut source, 1, "same text");
        finish(&mut source, 1, "human answer");
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::PeerThreadMessage {
                    input: input.clone(),
                    historical: false,
                },
            )
            .unwrap();

        let live = source.read_handle();
        assert_eq!(
            live.peer_dispatch_terminal("dispatch-1", "source-s", 2)
                .unwrap(),
            None
        );
        let inputs = source.compaction_user_inputs().unwrap();
        assert_eq!(
            inputs.entries,
            [
                HistoryEntry::UserMessage("same text".into()),
                HistoryEntry::PeerThread(input.clone()),
            ]
        );
        assert!(inputs.references[1].is_exact());
        source
            .compact_with_user_inputs(
                "summary from the active Peer Turn".into(),
                false,
                vec![],
                Default::default(),
                None,
                inputs,
                None,
            )
            .unwrap();
        finish(&mut source, 2, "peer answer");
        assert_eq!(
            source.compaction_user_inputs().unwrap().entries,
            [HistoryEntry::UserMessage("same text".into())],
            "a completed Peer input cannot occupy a recent-human pin"
        );
        assert_eq!(
            live.peer_dispatch_terminal("dispatch-1", "source-s", 2)
                .unwrap(),
            Some("completed")
        );
        for (id, session, turn) in [
            ("other-dispatch", "source-s", 2),
            ("dispatch-1", "wrong-session", 2),
            ("dispatch-1", "source-s", 1),
        ] {
            assert_eq!(
                live.peer_dispatch_terminal(id, session, turn).unwrap(),
                None
            );
        }

        let path = source.path().to_path_buf();
        drop(source);
        let source = JsonlThreadStore::open(&path).unwrap();
        assert_eq!(
            source
                .restored_history()
                .entries()
                .iter()
                .filter(|e| matches!(
                    e, HistoryEntry::PeerThread(peer) if peer == &input
                ))
                .count(),
            1
        );
        let before = fs::read(&path).unwrap();
        catalog
            .fork_conversation("source", "fork-peer", None, Some(&source.read_handle()))
            .unwrap();
        assert_eq!(before, fs::read(&path).unwrap());
        let forked =
            JsonlThreadStore::open(catalog.workspace_dir().join("fork-peer.jsonl")).unwrap();
        assert_eq!(
            forked
                .restored_history()
                .entries()
                .iter()
                .filter(|e| matches!(
                    e, HistoryEntry::PeerThread(peer) if peer == &input
                ))
                .count(),
            1
        );
        assert_eq!(
            forked
                .read_handle()
                .peer_dispatch_terminal("dispatch-1", "source-s", 2)
                .unwrap(),
            None
        );
    }

    #[test]
    fn fork_source_lease_pins_blobs_only_for_the_materialization() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "test input");
        finish(&mut source, 1, "test answer");
        let path = source.path().to_owned();
        let live = source.read_handle();
        let captured = capture_source(&catalog, &path, "source", Some(&live)).unwrap();
        drop(source);
        assert!(matches!(
            acquire_thread_lock(&path),
            Err(ThreadStoreError::ThreadAlreadyActive)
        ));
        drop(captured);
        assert!(acquire_thread_lock(&path).is_ok());
        assert!(matches!(
            capture_source(&catalog, &path, "source", Some(&live)),
            Err(ConversationForkError::Busy)
        ));
    }

    #[test]
    fn committed_image_belongs_to_new_root_without_reopening_original_user_file() {
        let (_root, catalog, mut source) = fixture();
        let mut bytes = Vec::new();
        {
            let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&[0, 241, 0, 255])
                .unwrap();
        }
        let image = PreparedUserImage::prepare(&bytes).unwrap();
        let references = source.stage_user_images(&[image]).unwrap();
        let reference = references[0].clone();
        start(&mut source, 1, "attached image");
        source
            .append(
                "source-s",
                1,
                None,
                ThreadEvent::ImageUserMessageSubmitted {
                    input_id: "image-input".into(),
                    content: "photo".into(),
                    image_attachments: references,
                    selections: vec![],
                },
            )
            .unwrap();
        finish(&mut source, 1, "image reviewed");
        let source_path = source.path().to_path_buf();
        drop(source);
        catalog
            .fork_conversation("source", "fork-images", None, None)
            .unwrap();
        catalog.delete(&source_path, None).unwrap();
        let target = catalog.workspace_dir().join("fork-images.jsonl");
        let image = JsonlThreadStore::read_image_attachment(
            &target,
            catalog.repository(),
            "fork-images",
            &reference.id,
        )
        .unwrap();
        assert_eq!(image.reference(), &reference);
    }

    #[test]
    fn edited_image_fork_copies_only_effective_input_blobs() {
        let (_root, catalog, mut source) = fixture();
        let image = |red| {
            let mut bytes = Vec::new();
            {
                let mut encoder = png::Encoder::new(&mut bytes, 1, 1);
                encoder.set_color(png::ColorType::Rgba);
                encoder.set_depth(png::BitDepth::Eight);
                encoder
                    .write_header()
                    .unwrap()
                    .write_image_data(&[red, 0, 0, 255])
                    .unwrap();
            }
            PreparedUserImage::prepare(&bytes).unwrap()
        };
        let old = source.stage_user_images(&[image(71)]).unwrap();
        let new = source.stage_user_images(&[image(81)]).unwrap();
        source
            .append(
                "source-s",
                1,
                None,
                ThreadEvent::TurnStarted {
                    task_kind: TaskKind::Regular,
                    sampled_model_context: None,
                },
            )
            .unwrap();
        source
            .append(
                "source-s",
                1,
                None,
                ThreadEvent::ImageUserMessageSubmitted {
                    input_id: "old-image".into(),
                    content: "".into(),
                    image_attachments: old.clone(),
                    selections: vec![],
                },
            )
            .unwrap();
        let anchor = EditInputAnchor {
            sequence: source.next_sequence - 1,
            input_id: "old-image".into(),
            session_id: "source-s".into(),
            turn_id: 1,
        };
        finish(&mut source, 1, "excluded image answer");
        source
            .append(
                "source-s",
                2,
                None,
                ThreadEvent::InputReplacement {
                    anchor,
                    operation_id: "image-edit".into(),
                    input_id: "new-image".into(),
                    content: "".into(),
                    sampled_model_context: None,
                    image_attachments: new.clone(),
                    selections: vec![],
                },
            )
            .unwrap();
        finish(&mut source, 2, "replacement image answer");
        catalog
            .fork_conversation(
                "source",
                "fork-edited-image",
                None,
                Some(&source.read_handle()),
            )
            .unwrap();
        let target = catalog.workspace_dir().join("fork-edited-image.jsonl");
        assert!(!images::directory(&target).join(&old[0].id).exists());
        assert!(images::directory(source.path()).join(&old[0].id).exists());
        assert!(
            JsonlThreadStore::read_image_attachment(
                &target,
                catalog.repository(),
                "fork-edited-image",
                &old[0].id
            )
            .is_err()
        );
        let source_path = source.path().to_path_buf();
        drop(source);
        catalog.delete(&source_path, None).unwrap();
        assert_eq!(
            JsonlThreadStore::read_image_attachment(
                &target,
                catalog.repository(),
                "fork-edited-image",
                &new[0].id
            )
            .unwrap()
            .reference(),
            &new[0]
        );
    }

    #[test]
    fn exact_repository_and_child_origin_are_not_forged_from_a_live_handle() {
        let (_root, catalog, source) = fixture();
        let mut unrelated = catalog.create("peer").unwrap();
        start(&mut unrelated, 1, "other root");
        finish(&mut unrelated, 1, "not source");
        assert_eq!(
            catalog.fork_points("source", Some(&unrelated.read_handle())),
            Err(ConversationForkError::InvalidSource)
        );
        assert_eq!(
            catalog.fork_points("../source", Some(&source.read_handle())),
            Err(ConversationForkError::InvalidSource)
        );
    }
    #[cfg(windows)]
    #[test]
    fn windows_fork_path_comparison_accepts_verbatim_prefix_and_drive_case() {
        assert!(same_path(
            Path::new(r"\\?\C:\workspace\thread.jsonl"),
            Path::new(r"c:\workspace\thread.jsonl")
        ));
        assert!(!same_path(
            Path::new(r"C:\workspace\thread.jsonl"),
            Path::new(r"D:\workspace\thread.jsonl")
        ));
    }

    #[test]
    fn offline_fork_recreates_missing_lock_and_preserves_source() {
        let (_root, catalog, mut source) = fixture();
        start(&mut source, 1, "input");
        finish(&mut source, 1, "answer");
        let path = source.path().to_owned();
        drop(source);
        fs::remove_file(thread_lock_path(&path)).unwrap();
        let original = fs::read(&path).unwrap();
        catalog
            .fork_conversation("source", "fork-no-lock", None, None)
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), original);
        assert!(thread_lock_path(&path).is_file());
    }
}
