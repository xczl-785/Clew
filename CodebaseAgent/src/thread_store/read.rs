//! Display reads never acquire a writer lock or repair the persisted conversation.
use super::*;
use std::io::{BufRead, BufReader};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

#[derive(Debug, Clone)]
pub struct ThreadHeaderSnapshot {
    pub thread_id: String,
    pub repository: RepositoryBinding,
    pub subagent_origin: Option<SubagentOrigin>,
}

#[derive(Debug, Clone)]
pub struct ThreadDisplaySnapshot {
    pub thread_id: String,
    pub repository: RepositoryBinding,
    pub subagent_origin: Option<SubagentOrigin>,
    pub entries: Vec<ThreadDisplayEntry>,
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
}

impl ThreadReadHandle {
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
    ) -> Self {
        Self {
            path: path.to_owned(),
            thread_id: thread_id.to_owned(),
            repository: repository.clone(),
            subagent_origin,
            committed_bytes: Arc::new(AtomicU64::new(bytes)),
        }
    }

    pub(super) fn publish(&self, bytes: u64) {
        self.committed_bytes.fetch_add(bytes, Ordering::Release);
    }

    pub fn snapshot(&self) -> Result<ThreadDisplaySnapshot, ThreadStoreError> {
        let length = self.committed_bytes.load(Ordering::Acquire);
        let mut bytes = Vec::new();
        File::open(&self.path)
            .map_err(read_error)?
            .take(length)
            .read_to_end(&mut bytes)
            .map_err(read_error)?;
        if bytes.len() as u64 != length {
            return Err(ThreadStoreError::Io(ErrorKind::UnexpectedEof));
        }
        let snapshot = display_snapshot(&self.path, &bytes)?;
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
}

fn read_error(error: std::io::Error) -> ThreadStoreError {
    if error.kind() == ErrorKind::NotFound {
        ThreadStoreError::NotFound
    } else {
        ThreadStoreError::Io(error.kind())
    }
}

fn display_snapshot(path: &Path, bytes: &[u8]) -> Result<ThreadDisplaySnapshot, ThreadStoreError> {
    let (records, length) = parse_records(bytes)?;
    let (thread_id, repository) = validate_thread_header(&records, path)?;
    let subagent_origin = header_origin(&records).cloned();
    let repair = find_incomplete_turn(&records[1..])?;
    let active_turn = repair.is_some();
    // Existing recovery validation checks causality without changing disk. The
    // synthetic suffix is never projected as display facts.
    let mut validation = records.clone();
    if let Some(repair) = repair {
        extend_with_repair_records(&mut validation, &thread_id, &repair);
    }
    restore_history(&validation[1..], subagent_origin.as_ref())?;
    let (usage, _) = restore_usage(&validation)?;
    let initial_task = records.iter().find_map(|record| match &record.event {
        ThreadEvent::UserMessage { content }
        | ThreadEvent::UserMessageSubmitted { content, .. }
        | ThreadEvent::SkillUserMessageSubmitted { content, .. }
        | ThreadEvent::ImageUserMessageSubmitted { content, .. } => Some(content.clone()),
        _ => None,
    });
    Ok(ThreadDisplaySnapshot {
        thread_id,
        repository,
        subagent_origin,
        sequence: records.last().map_or(0, |record| record.sequence),
        entries: project_display_history(&records[1..]),
        usage,
        active_turn,
        partial_tail: length < bytes.len(),
        initial_task,
    })
}
