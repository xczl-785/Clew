use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, ErrorKind, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::history::{
    CallId, FunctionCall, FunctionCallBatch, FunctionCallOutput, HistoryError, InMemoryHistory,
    ProviderCallId,
};
use crate::repository::{RepositoryBinding, RepositoryError};

const THREAD_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThreadStoreError {
    AlreadyExists,
    NotFound,
    EmptyThreadId,
    Io(ErrorKind),
    InvalidRecord,
    UnsupportedSchema(u32),
    InvalidSequence { expected: u64, actual: u64 },
    MissingThreadCreated,
    ThreadMismatch,
    RepositoryUnavailable(RepositoryError),
    RepositoryMismatch,
    StateInsideRepository,
    IncompleteTurn,
    InvalidHistory(HistoryError),
}

#[derive(Debug)]
pub struct JsonlThreadStore {
    path: PathBuf,
    writer: BufWriter<File>,
    thread_id: String,
    repository: RepositoryBinding,
    restored_history: InMemoryHistory,
    next_sequence: u64,
    next_call_id: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ThreadRecord {
    schema_version: u32,
    sequence: u64,
    thread_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    session_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    turn_id: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    step_id: Option<u64>,
    #[serde(flatten)]
    event: ThreadEvent,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub(crate) enum ThreadEvent {
    ThreadCreated {
        repository_root: PathBuf,
    },
    TurnStarted,
    UserMessage {
        content: String,
    },
    FunctionCallBatch {
        calls: Vec<PersistedCall>,
    },
    FunctionCallOutput {
        call_id: u64,
        content: String,
        is_error: bool,
    },
    AssistantMessage {
        content: String,
    },
    TurnCompleted,
    TurnFailed {
        kind: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PersistedCall {
    call_id: u64,
    provider_call_id: String,
    tool_name: String,
    arguments: String,
}

impl PersistedCall {
    pub(crate) fn from_call(call: &FunctionCall) -> Self {
        Self {
            call_id: call.id().value(),
            provider_call_id: call.provider_call_id().as_str().to_owned(),
            tool_name: call.tool_name().to_owned(),
            arguments: call.arguments().to_owned(),
        }
    }
}

impl JsonlThreadStore {
    pub fn create(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
    ) -> Result<Self, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let thread_id = thread_id.into();
        if thread_id.trim().is_empty() {
            return Err(ThreadStoreError::EmptyThreadId);
        }
        ensure_state_outside_repository(&path, repository, false)?;
        let file = OpenOptions::new()
            .create_new(true)
            .append(true)
            .open(&path)
            .map_err(|error| match error.kind() {
                ErrorKind::AlreadyExists => ThreadStoreError::AlreadyExists,
                kind => ThreadStoreError::Io(kind),
            })?;
        let mut store = Self {
            path,
            writer: BufWriter::new(file),
            thread_id,
            repository: repository.clone(),
            restored_history: InMemoryHistory::new(),
            next_sequence: 1,
            next_call_id: 1,
        };
        store.append_scoped(
            None,
            None,
            None,
            ThreadEvent::ThreadCreated {
                repository_root: repository.root().to_path_buf(),
            },
        )?;
        Ok(store)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let content = fs::read_to_string(&path).map_err(|error| match error.kind() {
            ErrorKind::NotFound => ThreadStoreError::NotFound,
            kind => ThreadStoreError::Io(kind),
        })?;
        let records = parse_records(&content)?;
        let first = records
            .first()
            .ok_or(ThreadStoreError::MissingThreadCreated)?;
        if first.thread_id.trim().is_empty() {
            return Err(ThreadStoreError::EmptyThreadId);
        }
        let ThreadEvent::ThreadCreated { repository_root } = &first.event else {
            return Err(ThreadStoreError::MissingThreadCreated);
        };
        let repository = RepositoryBinding::new(repository_root)
            .map_err(ThreadStoreError::RepositoryUnavailable)?;
        if repository.root() != repository_root {
            return Err(ThreadStoreError::RepositoryMismatch);
        }
        ensure_state_outside_repository(&path, &repository, true)?;
        let (restored_history, next_call_id) = restore_history(&records[1..])?;
        let file = OpenOptions::new()
            .append(true)
            .open(&path)
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        Ok(Self {
            path,
            writer: BufWriter::new(file),
            thread_id: first.thread_id.clone(),
            repository,
            restored_history,
            next_sequence: records.len() as u64 + 1,
            next_call_id,
        })
    }

    pub fn thread_id(&self) -> &str {
        &self.thread_id
    }

    pub fn repository(&self) -> &RepositoryBinding {
        &self.repository
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn history_len(&self) -> usize {
        self.restored_history.entries().len()
    }

    pub(crate) fn restored_history(&self) -> &InMemoryHistory {
        &self.restored_history
    }

    pub(crate) fn next_call_id(&self) -> u64 {
        self.next_call_id
    }

    pub(crate) fn append(
        &mut self,
        session_id: &str,
        turn_id: u64,
        step_id: Option<u64>,
        event: ThreadEvent,
    ) -> Result<(), ThreadStoreError> {
        self.append_scoped(Some(session_id.to_owned()), Some(turn_id), step_id, event)
    }

    fn append_scoped(
        &mut self,
        session_id: Option<String>,
        turn_id: Option<u64>,
        step_id: Option<u64>,
        event: ThreadEvent,
    ) -> Result<(), ThreadStoreError> {
        let record = ThreadRecord {
            schema_version: THREAD_SCHEMA_VERSION,
            sequence: self.next_sequence,
            thread_id: self.thread_id.clone(),
            session_id,
            turn_id,
            step_id,
            event,
        };
        serde_json::to_writer(&mut self.writer, &record)
            .map_err(|_| ThreadStoreError::InvalidRecord)?;
        self.writer
            .write_all(b"\n")
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        self.writer
            .flush()
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        self.writer
            .get_ref()
            .sync_data()
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        self.next_sequence += 1;
        Ok(())
    }
}

fn ensure_state_outside_repository(
    path: &Path,
    repository: &RepositoryBinding,
    state_exists: bool,
) -> Result<(), ThreadStoreError> {
    let candidate = if state_exists {
        fs::canonicalize(path).map_err(|error| ThreadStoreError::Io(error.kind()))?
    } else {
        let parent = path.parent().filter(|value| !value.as_os_str().is_empty());
        let parent = fs::canonicalize(parent.unwrap_or_else(|| Path::new(".")))
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let file_name = path.file_name().ok_or(ThreadStoreError::InvalidRecord)?;
        parent.join(file_name)
    };
    if candidate.starts_with(repository.root()) {
        return Err(ThreadStoreError::StateInsideRepository);
    }
    Ok(())
}

fn parse_records(content: &str) -> Result<Vec<ThreadRecord>, ThreadStoreError> {
    let mut records = Vec::new();
    let mut thread_id: Option<String> = None;
    for (expected_sequence, line) in (1_u64..).zip(content.lines()) {
        if line.trim().is_empty() {
            return Err(ThreadStoreError::InvalidRecord);
        }
        let record: ThreadRecord =
            serde_json::from_str(line).map_err(|_| ThreadStoreError::InvalidRecord)?;
        if record.schema_version != THREAD_SCHEMA_VERSION {
            return Err(ThreadStoreError::UnsupportedSchema(record.schema_version));
        }
        if record.sequence != expected_sequence {
            return Err(ThreadStoreError::InvalidSequence {
                expected: expected_sequence,
                actual: record.sequence,
            });
        }
        if let Some(expected_thread_id) = thread_id.as_deref() {
            if record.thread_id != expected_thread_id {
                return Err(ThreadStoreError::ThreadMismatch);
            }
        } else {
            thread_id = Some(record.thread_id.clone());
        }
        records.push(record);
    }
    Ok(records)
}

fn restore_history(records: &[ThreadRecord]) -> Result<(InMemoryHistory, u64), ThreadStoreError> {
    let mut history = InMemoryHistory::new();
    let mut pending = Vec::new();
    let mut active_turn: Option<(String, u64)> = None;
    let mut call_ids = HashMap::<(String, u64), CallId>::new();
    let mut next_call_id = 1;

    for record in records {
        match &record.event {
            ThreadEvent::TurnStarted => {
                if active_turn.is_some() {
                    return Err(ThreadStoreError::IncompleteTurn);
                }
                let session_id = record
                    .session_id
                    .clone()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let turn_id = record.turn_id.ok_or(ThreadStoreError::InvalidRecord)?;
                active_turn = Some((session_id, turn_id));
                pending.clear();
            }
            ThreadEvent::TurnCompleted | ThreadEvent::TurnFailed { .. } => {
                ensure_active_scope(record, active_turn.as_ref())?;
                replay_turn(&mut history, &pending, &mut call_ids, &mut next_call_id)?;
                if history.has_pending_calls() {
                    return Err(ThreadStoreError::InvalidRecord);
                }
                active_turn = None;
                pending.clear();
            }
            ThreadEvent::ThreadCreated { .. } => return Err(ThreadStoreError::InvalidRecord),
            _ => {
                ensure_active_scope(record, active_turn.as_ref())?;
                pending.push(record.clone());
            }
        }
    }
    if active_turn.is_some() {
        return Err(ThreadStoreError::IncompleteTurn);
    }
    Ok((history, next_call_id))
}

fn ensure_active_scope(
    record: &ThreadRecord,
    active_turn: Option<&(String, u64)>,
) -> Result<(), ThreadStoreError> {
    let Some((session_id, turn_id)) = active_turn else {
        return Err(ThreadStoreError::InvalidRecord);
    };
    if record.session_id.as_deref() != Some(session_id.as_str()) || record.turn_id != Some(*turn_id)
    {
        return Err(ThreadStoreError::InvalidRecord);
    }
    Ok(())
}

fn replay_turn(
    history: &mut InMemoryHistory,
    records: &[ThreadRecord],
    call_ids: &mut HashMap<(String, u64), CallId>,
    next_call_id: &mut u64,
) -> Result<(), ThreadStoreError> {
    for record in records {
        match &record.event {
            ThreadEvent::UserMessage { content } => history.append_user_message(content.clone()),
            ThreadEvent::FunctionCallBatch { calls } => {
                let session_id = record
                    .session_id
                    .as_ref()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let mut restored_calls = Vec::with_capacity(calls.len());
                for call in calls {
                    let runtime_id = CallId::new(*next_call_id);
                    *next_call_id += 1;
                    if call_ids
                        .insert((session_id.clone(), call.call_id), runtime_id)
                        .is_some()
                    {
                        return Err(ThreadStoreError::InvalidRecord);
                    }
                    restored_calls.push(FunctionCall::new(
                        runtime_id,
                        ProviderCallId::new(call.provider_call_id.clone()),
                        call.tool_name.clone(),
                        call.arguments.clone(),
                    ));
                }
                history
                    .append_call_batch(FunctionCallBatch::new(restored_calls))
                    .map_err(ThreadStoreError::InvalidHistory)?;
            }
            ThreadEvent::FunctionCallOutput {
                call_id,
                content,
                is_error,
            } => {
                let session_id = record
                    .session_id
                    .as_ref()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let runtime_id = call_ids
                    .get(&(session_id.clone(), *call_id))
                    .copied()
                    .ok_or(ThreadStoreError::InvalidRecord)?;
                let output = if *is_error {
                    FunctionCallOutput::failure(runtime_id, content.clone())
                } else {
                    FunctionCallOutput::success(runtime_id, content.clone())
                };
                history
                    .append_output(output)
                    .map_err(ThreadStoreError::InvalidHistory)?;
            }
            ThreadEvent::AssistantMessage { content } => {
                history.append_assistant_message(content.clone());
            }
            ThreadEvent::TurnStarted
            | ThreadEvent::TurnCompleted
            | ThreadEvent::TurnFailed { .. }
            | ThreadEvent::ThreadCreated { .. } => return Err(ThreadStoreError::InvalidRecord),
        }
    }
    Ok(())
}
