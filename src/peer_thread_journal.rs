//! Desktop peer mailbox facts. This owner never opens a Thread, executes a Turn,
//! reads conversation history or grants access. The coordinator supplies verified
//! identities and eligibility; every mutation is serialized and made durable here.
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions, TryLockError},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum DispatchKind {
    Create,
    Message,
    Result,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Dispatch {
    pub id: String,
    pub source_thread_id: String,
    pub source_session_id: String,
    pub source_turn_id: u64,
    pub source_call_id: u64,
    pub source_title: String,
    pub source_workspace: PathBuf,
    pub target_thread_id: String,
    pub target_repo: PathBuf,
    pub body: String,
    pub wake: bool,
    pub notify_on_complete: bool,
    pub parent_id: Option<String>,
    pub kind: DispatchKind,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TargetTurn {
    pub thread_id: String,
    pub session_id: String,
    pub turn_id: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum TerminalStatus {
    Completed,
    Failed,
    Cancelled,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct TerminalResult {
    pub status: TerminalStatus,
    pub summary: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SuspendReason {
    Stopped,
    Disabled,
    Restarted,
    TargetUnavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum DispatchState {
    Queued,
    Claimed {
        target: TargetTurn,
    },
    Terminal {
        target: TargetTurn,
        result: TerminalResult,
    },
    Unknown {
        target: TargetTurn,
        reason: SuspendReason,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum RouteStatus {
    Offered,
    InUseElsewhere,
    Capacity,
    TargetUnavailable,
    AuthorityRevoked,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    pub dispatch: Dispatch,
    pub sequence: u64,
    pub target_ready: bool,
    pub suspended: Option<SuspendReason>,
    #[serde(default)]
    pub route_status: Option<RouteStatus>,
    pub state: DispatchState,
    #[serde(default)]
    lineage: Lineage,
}

/// Retain causal identity and wake depth on the child, not the parent's body.
/// Sequence distinguishes an evicted parent from a later reuse of its ID.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Lineage {
    parent_sequence: Option<u64>,
    depth: usize,
}
impl Lineage {
    const ROOT: Self = Self {
        parent_sequence: None,
        depth: 1,
    };

    fn child(self, parent_sequence: u64, wake: bool) -> Self {
        Self {
            parent_sequence: Some(parent_sequence),
            depth: self.depth + usize::from(wake),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JournalError {
    Invalid,
    Unavailable,
    Busy,
    Corrupt,
    Conflict,
    NotFound,
    NotAuthorized,
    Full,
    CausalDepth,
    NotNext,
    Suspended,
    AdmissionClosed,
    NotReady,
    NotClaimed,
    WriteFailed,
    CommitUnknown,
}
impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}
impl std::error::Error for JournalError {}
impl JournalError {
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::Invalid => "peer_journal_invalid",
            Self::Unavailable => "peer_journal_unavailable",
            Self::Busy => "peer_journal_busy",
            Self::Corrupt => "peer_journal_corrupt",
            Self::Conflict => "peer_journal_conflict",
            Self::NotFound => "peer_dispatch_not_found",
            Self::NotAuthorized => "peer_dispatch_not_authorized",
            Self::Full => "peer_journal_full",
            Self::CausalDepth => "peer_causal_depth_exceeded",
            Self::NotNext => "peer_dispatch_not_next",
            Self::Suspended => "peer_dispatch_suspended",
            Self::AdmissionClosed => "peer_dispatch_admission_closed",
            Self::NotReady => "peer_target_not_ready",
            Self::NotClaimed => "peer_dispatch_not_claimed",
            Self::WriteFailed => "peer_journal_write_failed",
            Self::CommitUnknown => "peer_journal_commit_unknown",
        }
    }
}

// Retention bounds are mailbox/storage safeguards, not execution concurrency.
// Terminal IDs are deduplicated only while retained; live work never ages out.
const MAX_TERMINALS: usize = 1024;
const MAX_PENDING: usize = 128;
const MAX_CHAIN_DEPTH: usize = 16;
const MAX_BODY_BYTES: usize = 64 * 1024;
const MAX_SUMMARY_BYTES: usize = 16 * 1024;
const MAX_FILE_BYTES: u64 = 128 * 1024 * 1024;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Document {
    version: u32,
    #[serde(default)]
    desktop_launch_id: Option<String>,
    next_sequence: u64,
    #[serde(default)]
    evicted_through: u64,
    records: Vec<Record>,
}
impl Default for Document {
    fn default() -> Self {
        Self {
            version: 2,
            desktop_launch_id: None,
            next_sequence: 1,
            evicted_through: 0,
            records: Vec::new(),
        }
    }
}

#[derive(Clone)]
pub(crate) struct Journal {
    directory: PathBuf,
}
impl Journal {
    /// Opens local metadata, not the target histories. Opening is not recovery:
    /// the live writer must reconcile its own leases before requesting a claim.
    pub(crate) fn open(root: &Path) -> Result<Self, JournalError> {
        let root = fs::canonicalize(root).map_err(|_| JournalError::Unavailable)?;
        if !root.is_dir() {
            return Err(JournalError::Invalid);
        }
        let directory = root.join("peer-threads");
        match fs::create_dir(&directory) {
            Ok(()) => {
                #[cfg(unix)]
                {
                    use std::os::unix::fs::PermissionsExt;
                    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700))
                        .map_err(|_| JournalError::Unavailable)?;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(JournalError::Unavailable),
        }
        ensure_directory(&directory)?;
        let journal = Self { directory };
        journal.load()?;
        Ok(journal)
    }

    /// One trusted ID per Desktop main lifetime, shared by its sidecars.
    /// Rebinding the same launch is a no-op. A new launch may accept new work,
    /// but must not use that work as a reason to revive prior wake intentions.
    pub(crate) fn activate_launch(&self, desktop_launch_id: &str) -> Result<usize, JournalError> {
        if !valid_id(desktop_launch_id) {
            return Err(JournalError::Invalid);
        }
        self.transaction(|document| {
            if document.desktop_launch_id.as_deref() == Some(desktop_launch_id) {
                return Ok(0);
            }
            let mut changed = 0;
            for record in &mut document.records {
                if !record.dispatch.wake || matches!(record.state, DispatchState::Terminal { .. }) {
                    continue;
                }
                if record.suspended != Some(SuspendReason::Restarted) {
                    changed += 1;
                }
                record.suspended = Some(SuspendReason::Restarted);
                if let DispatchState::Claimed { target } = &record.state {
                    record.state = DispatchState::Unknown {
                        target: target.clone(),
                        reason: SuspendReason::Restarted,
                    };
                }
            }
            document.desktop_launch_id = Some(desktop_launch_id.to_owned());
            Ok(changed)
        })
    }

    #[cfg(test)]
    pub(crate) fn enqueue(&self, dispatch: Dispatch) -> Result<Record, JournalError> {
        self.enqueue_live(dispatch, None, || true)
    }

    /// The final liveness check is ordered by the same lock as Stop/launch
    /// suspension, not by a detached worker's preflight check.
    pub(crate) fn enqueue_live(
        &self,
        dispatch: Dispatch,
        launch: Option<&str>,
        live: impl FnOnce() -> bool,
    ) -> Result<Record, JournalError> {
        validate_dispatch(&dispatch)?;
        if dispatch.kind == DispatchKind::Result || dispatch.id.starts_with("peer-result-") {
            return Err(JournalError::Invalid);
        }
        self.transaction(|document| {
            if !live()
                || launch
                    .is_some_and(|launch| document.desktop_launch_id.as_deref() != Some(launch))
            {
                return Err(JournalError::AdmissionClosed);
            }
            if let Some(existing) = document
                .records
                .iter()
                .find(|r| r.dispatch.id == dispatch.id)
            {
                return if same_operation(&existing.dispatch, &dispatch) {
                    Ok(existing.clone())
                } else {
                    Err(JournalError::Conflict)
                };
            }
            if document.records.iter().any(|r| {
                r.dispatch.kind != DispatchKind::Result
                    && r.dispatch.source_thread_id == dispatch.source_thread_id
                    && r.dispatch.source_session_id == dispatch.source_session_id
                    && r.dispatch.source_turn_id == dispatch.source_turn_id
                    && r.dispatch.source_call_id == dispatch.source_call_id
            }) {
                return Err(JournalError::Conflict);
            }
            // A notification can outlive its pruned originating operation. Its
            // stable ID is occupied until the notification itself leaves retention.
            if document.records.iter().any(|r| {
                r.dispatch.kind == DispatchKind::Result
                    && r.dispatch.parent_id.as_deref() == Some(&dispatch.id)
            }) {
                return Err(JournalError::Conflict);
            }
            if document.records.iter().filter(|r| !is_terminal(r)).count() >= MAX_PENDING {
                return Err(JournalError::Full);
            }
            let lineage = admit_lineage(document, &dispatch)?;
            let target_ready = dispatch.kind != DispatchKind::Create;
            let record = Record {
                dispatch,
                sequence: document.next_sequence,
                target_ready,
                suspended: None,
                route_status: None,
                state: DispatchState::Queued,
                lineage,
            };
            document.next_sequence = document
                .next_sequence
                .checked_add(1)
                .ok_or(JournalError::Full)?;
            document.records.push(record.clone());
            Ok(record)
        })
    }

    /// Creation intent is retained before catalog creation. Only the verified
    /// initialized target allows this transition; a retry cannot change its root.
    #[cfg(test)]
    pub(crate) fn mark_target_ready(
        &self,
        id: &str,
        target_id: &str,
        repo: &Path,
    ) -> Result<Record, JournalError> {
        self.mark_target_ready_live(id, target_id, repo, None, || true)
    }

    pub(crate) fn mark_target_ready_live(
        &self,
        id: &str,
        target_id: &str,
        repo: &Path,
        launch: Option<&str>,
        live: impl FnOnce() -> bool,
    ) -> Result<Record, JournalError> {
        self.transaction(|document| {
            if !live()
                || launch
                    .is_some_and(|launch| document.desktop_launch_id.as_deref() != Some(launch))
            {
                return Err(JournalError::AdmissionClosed);
            }
            let record = find_mut(document, id)?;
            if record.dispatch.target_thread_id != target_id || record.dispatch.target_repo != repo
            {
                return Err(JournalError::Conflict);
            }
            if record.suspended.is_some() {
                return Err(JournalError::Suspended);
            }
            record.target_ready = true;
            Ok(record.clone())
        })
    }

    pub(crate) fn get_for_target(&self, target: &str, id: &str) -> Result<Record, JournalError> {
        self.query(|document| {
            let record = find(document, id)?;
            if record.dispatch.target_thread_id != target {
                return Err(JournalError::NotAuthorized);
            }
            Ok(record.clone())
        })
    }
    pub(crate) fn read_authorized(&self, source: &str, id: &str) -> Result<Record, JournalError> {
        self.query(|document| {
            let record = find(document, id)?;
            if record.dispatch.source_thread_id != source {
                return Err(JournalError::NotAuthorized);
            }
            Ok(record.clone())
        })
    }
    pub(crate) fn latest_for_source(
        &self,
        source: &str,
        target: &str,
    ) -> Result<Option<Record>, JournalError> {
        self.query(|document| {
            Ok(document
                .records
                .iter()
                .rev()
                .find(|r| {
                    r.dispatch.kind != DispatchKind::Result
                        && r.dispatch.source_thread_id == source
                        && r.dispatch.target_thread_id == target
                })
                .cloned())
        })
    }
    /// Non-consuming and bounded by admission. Includes passive letters,
    /// suspended work and unknown outcomes; never mistakes them for wake offers.
    pub(crate) fn pending_for_target(&self, target: &str) -> Result<Vec<Record>, JournalError> {
        self.query(|document| {
            Ok(document
                .records
                .iter()
                .filter(|r| {
                    r.dispatch.target_thread_id == target
                        && !matches!(r.state, DispatchState::Terminal { .. })
                })
                .cloned()
                .collect())
        })
    }
    pub(crate) fn list_inbox(&self, target: &str) -> Result<Vec<Record>, JournalError> {
        self.pending_for_target(target)
    }

    /// Claims exactly the offered wakeable FIFO head. Parent/human work retains
    /// its own writer admission before this call. Passive letters never wake.
    pub(crate) fn claim_exact_next(
        &self,
        target: &TargetTurn,
        expected_id: &str,
    ) -> Result<Record, JournalError> {
        validate_target(target)?;
        self.transaction(|document| {
            let expected = find(document, expected_id)?;
            if expected.dispatch.target_thread_id != target.thread_id {
                return Err(JournalError::NotAuthorized);
            }
            if let DispatchState::Claimed { target: existing } = &expected.state {
                return if existing == target {
                    Ok(expected.clone())
                } else {
                    Err(JournalError::Busy)
                };
            }
            if !matches!(expected.state, DispatchState::Queued) {
                return Err(JournalError::NotClaimed);
            }
            if expected.suspended.is_some() {
                return Err(JournalError::Suspended);
            }
            if !expected.target_ready {
                return Err(JournalError::NotReady);
            }
            if !expected.dispatch.wake {
                return Err(JournalError::NotNext);
            }
            if document.records.iter().any(|r| match &r.state {
                DispatchState::Claimed { target: used }
                | DispatchState::Unknown { target: used, .. }
                | DispatchState::Terminal { target: used, .. } => used == target,
                DispatchState::Queued => false,
            }) {
                return Err(JournalError::Conflict);
            }
            if document.records.iter().any(|r| {
                r.dispatch.target_thread_id == target.thread_id
                    && matches!(r.state, DispatchState::Claimed { .. })
            }) {
                return Err(JournalError::Busy);
            }
            let first = document.records.iter().find(|r| {
                r.dispatch.target_thread_id == target.thread_id
                    && r.dispatch.wake
                    && matches!(r.state, DispatchState::Queued)
                    && r.suspended.is_none()
            });
            if first.map(|r| r.dispatch.id.as_str()) != Some(expected_id) {
                return Err(JournalError::NotNext);
            }
            let record = find_mut(document, expected_id)?;
            record.state = DispatchState::Claimed {
                target: target.clone(),
            };
            Ok(record.clone())
        })
    }

    /// Commit only the exact target writer/Turn's durable terminal fact. Unknown
    /// is reconcilable with that fact, never a permit to rerun the original task.
    /// A requested return is materialized atomically and cannot subscribe again.
    pub(crate) fn finish(
        &self,
        id: &str,
        target: &TargetTurn,
        result: TerminalResult,
    ) -> Result<Record, JournalError> {
        validate_target(target)?;
        if result.summary.len() > MAX_SUMMARY_BYTES {
            return Err(JournalError::Invalid);
        }
        self.transaction(|document| {
            let record = find(document, id)?;
            let claimed = match &record.state {
                DispatchState::Claimed { target } | DispatchState::Unknown { target, .. } => target,
                DispatchState::Terminal {
                    target: old,
                    result: existing,
                } => {
                    return if old == target && existing == &result {
                        Ok(record.clone())
                    } else {
                        Err(JournalError::Conflict)
                    };
                }
                DispatchState::Queued => return Err(JournalError::NotClaimed),
            };
            if claimed != target {
                return Err(JournalError::Conflict);
            }
            let mut record = record.clone();
            record.state = DispatchState::Terminal {
                target: target.clone(),
                result: result.clone(),
            };
            if record.dispatch.notify_on_complete {
                let receipt = result_dispatch(&record, target, &result);
                if document.records.iter().any(|r| r.dispatch.id == receipt.id) {
                    return Err(JournalError::Corrupt);
                }
                // Finishing this record frees the pending slot used by its
                // one return receipt; the pair is committed atomically.
                let returned = Record {
                    dispatch: receipt,
                    sequence: document.next_sequence,
                    target_ready: true,
                    suspended: record.suspended,
                    route_status: None,
                    state: DispatchState::Queued,
                    lineage: record.lineage.child(record.sequence, true),
                };
                document.next_sequence = document
                    .next_sequence
                    .checked_add(1)
                    .ok_or(JournalError::Full)?;
                document.records.push(returned);
            }
            *find_mut(document, id)? = record.clone();
            Ok(record)
        })
    }

    /// Advisory routing facts cannot replace durable execution/terminal state.
    pub(crate) fn record_route_status(
        &self,
        target: &str,
        id: &str,
        status: RouteStatus,
    ) -> Result<Record, JournalError> {
        self.transaction(|document| {
            let record = find_mut(document, id)?;
            if record.dispatch.target_thread_id != target {
                return Err(JournalError::NotAuthorized);
            }
            if matches!(record.state, DispatchState::Queued) && record.suspended.is_none() {
                record.route_status = Some(status);
            }
            Ok(record.clone())
        })
    }

    /// A caller may invoke this only after acquiring the actual target writer.
    /// A stale Session lease becomes unknown, not queued. Current leases survive.
    pub(crate) fn reconcile_writer(
        &self,
        target_id: &str,
        current_session: &str,
    ) -> Result<usize, JournalError> {
        if !valid_id(target_id) || !valid_id(current_session) {
            return Err(JournalError::Invalid);
        }
        self.transaction(|document| {
            let mut changed = 0;
            for record in &mut document.records {
                if let DispatchState::Claimed { target } = &record.state
                    && target.thread_id == target_id
                    && target.session_id != current_session
                {
                    record.state = DispatchState::Unknown {
                        target: target.clone(),
                        reason: SuspendReason::Restarted,
                    };
                    record.suspended = Some(SuspendReason::Restarted);
                    changed += 1;
                }
            }
            Ok(changed)
        })
    }
    pub(crate) fn is_current_launch(&self, launch: &str) -> Result<bool, JournalError> {
        self.query(|document| Ok(document.desktop_launch_id.as_deref() == Some(launch)))
    }

    pub(crate) fn suspend_thread(
        &self,
        thread_id: &str,
        reason: SuspendReason,
    ) -> Result<usize, JournalError> {
        self.suspend(Some(thread_id), reason)
    }
    pub(crate) fn suspend_all(&self, reason: SuspendReason) -> Result<usize, JournalError> {
        self.suspend(None, reason)
    }
    fn suspend(
        &self,
        thread_id: Option<&str>,
        reason: SuspendReason,
    ) -> Result<usize, JournalError> {
        self.transaction(|document| {
            let mut changed = 0;
            for record in &mut document.records {
                if thread_id.is_some_and(|id| {
                    record.dispatch.source_thread_id != id && record.dispatch.target_thread_id != id
                }) {
                    continue;
                }
                if matches!(record.state, DispatchState::Terminal { .. }) {
                    continue;
                }
                if record.suspended != Some(reason) {
                    changed += 1;
                }
                record.suspended = Some(reason);
                if let DispatchState::Claimed { target } = &record.state {
                    record.state = DispatchState::Unknown {
                        target: target.clone(),
                        reason,
                    };
                }
            }
            Ok(changed)
        })
    }

    fn query<T>(
        &self,
        inspect: impl FnOnce(&Document) -> Result<T, JournalError>,
    ) -> Result<T, JournalError> {
        // Only journal.json is read. Atomic replacement gives observers an
        // old or new committed snapshot, so a pure lookup need not contend
        // with the writer or touch its lock. Writes still recheck invariants
        // under the one stable lock before changing the document.
        inspect(&self.load()?)
    }

    fn transaction<T>(
        &self,
        action: impl FnOnce(&mut Document) -> Result<T, JournalError>,
    ) -> Result<T, JournalError> {
        ensure_directory(&self.directory)?;
        let lock_path = self.directory.join("journal.lock");
        ensure_regular_or_absent(&lock_path)?;
        let mut options = OpenOptions::new();
        options.create(true).read(true).write(true).truncate(false);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options
            .open(&lock_path)
            .map_err(|_| JournalError::Unavailable)?;
        lock.try_lock().map_err(|error| match error {
            TryLockError::WouldBlock => JournalError::Busy,
            TryLockError::Error(_) => JournalError::Unavailable,
        })?;
        let mut document = self.load()?;
        let before = document.clone();
        let result = action(&mut document)?;
        if document != before {
            self.save(&mut document)?;
        }
        Ok(result)
    }
    fn load(&self) -> Result<Document, JournalError> {
        let path = self.directory.join("journal.json");
        ensure_regular_or_absent(&path)?;
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Document::default());
            }
            Err(_) => return Err(JournalError::Unavailable),
        };
        if file
            .metadata()
            .map_err(|_| JournalError::Unavailable)?
            .len()
            > MAX_FILE_BYTES
        {
            return Err(JournalError::Corrupt);
        }
        let mut bytes = Vec::new();
        file.take(MAX_FILE_BYTES + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| JournalError::Unavailable)?;
        if bytes.len() as u64 > MAX_FILE_BYTES {
            return Err(JournalError::Corrupt);
        }
        let mut document: Document =
            serde_json::from_slice(&bytes).map_err(|_| JournalError::Corrupt)?;
        validate_document(&mut document)?;
        Ok(document)
    }
    fn save(&self, document: &mut Document) -> Result<(), JournalError> {
        let bytes = document.encode_for_commit(MAX_FILE_BYTES)?;
        let temporary = self.directory.join("journal.pending");
        // A leftover temporary is never a committed receipt. The stable lock is
        // held; only this owner's regular temporary can be removed and replaced.
        ensure_regular_or_absent(&temporary)?;
        match fs::remove_file(&temporary) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(JournalError::WriteFailed),
        }
        let result = (|| {
            let mut options = OpenOptions::new();
            options.create_new(true).write(true);
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(0o600);
            }
            let mut file = options
                .open(&temporary)
                .map_err(|_| JournalError::WriteFailed)?;
            file.write_all(&bytes)
                .and_then(|_| file.sync_all())
                .map_err(|_| JournalError::WriteFailed)?;
            drop(file);
            crate::state_files::replace(&temporary, &self.directory.join("journal.json"))
                .map_err(|_| JournalError::WriteFailed)?;
            #[cfg(unix)]
            File::open(&self.directory)
                .and_then(|file| file.sync_all())
                .map_err(|_| JournalError::CommitUnknown)?;
            Ok(())
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temporary);
        }
        result
    }
}

fn is_terminal(record: &Record) -> bool {
    matches!(record.state, DispatchState::Terminal { .. })
}

impl Document {
    /// A single ordered journal, pruned only while preparing an atomic commit.
    /// Keep all pending records and evict oldest terminal sequence numbers first.
    fn evict_terminals(&mut self, mut count: usize) {
        if count == 0 {
            return;
        }
        self.records.retain(|record| {
            if count == 0 || !is_terminal(record) {
                return true;
            }
            count -= 1;
            self.evicted_through = self.evicted_through.max(record.sequence);
            false
        });
    }

    fn encode_for_commit(&mut self, file_limit: u64) -> Result<Vec<u8>, JournalError> {
        let terminals = self
            .records
            .iter()
            .filter(|record| is_terminal(record))
            .count();
        self.evict_terminals(terminals.saturating_sub(MAX_TERMINALS));
        loop {
            let bytes = serde_json::to_vec(self).map_err(|_| JournalError::WriteFailed)?;
            let excess = (bytes.len() as u64).saturating_sub(file_limit);
            if excess == 0 {
                return Ok(bytes);
            }
            // JSON entry byte counts are exact (including escapes); remove a
            // minimum oldest prefix and re-encode the resulting real document.
            // Updating the watermark can add digits, so verify the final bytes.
            let mut savings = 0;
            let mut remove = 0;
            for record in self.records.iter().filter(|record| is_terminal(record)) {
                remove += 1;
                let comma = usize::from(self.records.len() > remove);
                savings += (serde_json::to_vec(record)
                    .map_err(|_| JournalError::WriteFailed)?
                    .len()
                    + comma) as u64;
                if savings >= excess {
                    break;
                }
            }
            if savings < excess {
                return Err(JournalError::Full);
            }
            self.evict_terminals(remove);
        }
    }
}

fn find<'a>(document: &'a Document, id: &str) -> Result<&'a Record, JournalError> {
    document
        .records
        .iter()
        .find(|r| r.dispatch.id == id)
        .ok_or(JournalError::NotFound)
}
fn find_mut<'a>(document: &'a mut Document, id: &str) -> Result<&'a mut Record, JournalError> {
    document
        .records
        .iter_mut()
        .find(|r| r.dispatch.id == id)
        .ok_or(JournalError::NotFound)
}
// Titles are host display snapshots, not operation identity. A rename during
// retry must return the original receipt rather than create or reject new work.
fn same_operation(left: &Dispatch, right: &Dispatch) -> bool {
    let mut compared = right.clone();
    compared.source_title = left.source_title.clone();
    left == &compared
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
}
fn valid_path(path: &Path) -> bool {
    path.is_absolute()
        && path.as_os_str().len() <= 8192
        && !path.components().any(|c| matches!(c, Component::ParentDir))
}
fn validate_target(target: &TargetTurn) -> Result<(), JournalError> {
    if valid_id(&target.thread_id) && valid_id(&target.session_id) && target.turn_id > 0 {
        Ok(())
    } else {
        Err(JournalError::Invalid)
    }
}
fn validate_dispatch(dispatch: &Dispatch) -> Result<(), JournalError> {
    if !valid_id(&dispatch.id)
        || (dispatch.kind != DispatchKind::Result && dispatch.id.len() > 128)
        || !valid_id(&dispatch.source_thread_id)
        || !valid_id(&dispatch.source_session_id)
        || !valid_id(&dispatch.target_thread_id)
        || dispatch.source_thread_id == dispatch.target_thread_id
        || dispatch.source_turn_id == 0
        || dispatch.source_title.len() > 512
        || !valid_path(&dispatch.source_workspace)
        || !valid_path(&dispatch.target_repo)
        || dispatch.body.trim().is_empty()
        || dispatch.body.len() > MAX_BODY_BYTES
        || dispatch
            .parent_id
            .as_deref()
            .is_some_and(|id| !valid_id(id))
        || (dispatch.kind == DispatchKind::Result
            && (dispatch.notify_on_complete || !dispatch.wake))
    {
        Err(JournalError::Invalid)
    } else {
        Ok(())
    }
}
fn admit_lineage(document: &Document, dispatch: &Dispatch) -> Result<Lineage, JournalError> {
    let Some(parent_id) = &dispatch.parent_id else {
        return Ok(Lineage::ROOT);
    };
    let parent = find(document, parent_id)?;
    if parent.dispatch.target_thread_id != dispatch.source_thread_id {
        return Err(JournalError::NotAuthorized);
    }
    let lineage = parent.lineage.child(parent.sequence, dispatch.wake);
    if dispatch.wake && lineage.depth > MAX_CHAIN_DEPTH {
        return Err(JournalError::CausalDepth);
    }
    Ok(lineage)
}
fn result_dispatch(record: &Record, target: &TargetTurn, result: &TerminalResult) -> Dispatch {
    let original = &record.dispatch;
    let status = match result.status {
        TerminalStatus::Completed => "completed",
        TerminalStatus::Failed => "failed",
        TerminalStatus::Cancelled => "cancelled",
    };
    Dispatch {
        id: format!("peer-result-{}", original.id),
        source_thread_id: target.thread_id.clone(),
        source_session_id: target.session_id.clone(),
        source_turn_id: target.turn_id,
        source_call_id: 0,
        source_title: original.target_thread_id.clone(),
        source_workspace: original.target_repo.clone(),
        target_thread_id: original.source_thread_id.clone(),
        target_repo: original.source_workspace.clone(),
        body: format!("Peer task {status}.\n{}", result.summary),
        wake: true,
        notify_on_complete: false,
        parent_id: Some(original.id.clone()),
        kind: DispatchKind::Result,
    }
}
// V1 retained all parents/results, so reconstruct lineage from that exact
// history. This is read-only until the next real journal transaction commits.
fn restore_legacy_lineage(document: &mut Document) -> Result<(), JournalError> {
    let mut preceding: HashMap<String, (u64, Lineage)> = HashMap::new();
    for record in &mut document.records {
        record.lineage = match &record.dispatch.parent_id {
            None => Lineage::ROOT,
            Some(id) => {
                let (sequence, parent) = preceding.get(id).ok_or(JournalError::Corrupt)?;
                parent.child(*sequence, record.dispatch.wake)
            }
        };
        preceding.insert(
            record.dispatch.id.clone(),
            (record.sequence, record.lineage),
        );
    }
    Ok(())
}

fn validate_document(document: &mut Document) -> Result<(), JournalError> {
    let legacy = document.version == 1;
    let records_limit = if legacy {
        2 * MAX_TERMINALS
    } else {
        MAX_TERMINALS + MAX_PENDING
    };
    if !(legacy || document.version == 2)
        || document.records.len() > records_limit
        || (legacy && document.evicted_through != 0)
        || document
            .desktop_launch_id
            .as_deref()
            .is_some_and(|id| !valid_id(id))
    {
        return Err(JournalError::Corrupt);
    }
    if legacy {
        restore_legacy_lineage(document)?;
    }

    let mut ids = HashMap::with_capacity(document.records.len());
    let mut sequence = 0;
    let mut active = HashSet::new();
    let mut calls = HashSet::new();
    let mut turns = HashSet::new();
    let mut pending = 0;
    for record in &document.records {
        let d = &record.dispatch;
        validate_dispatch(d).map_err(|_| JournalError::Corrupt)?;
        if record.sequence <= sequence || ids.contains_key(d.id.as_str()) {
            return Err(JournalError::Corrupt);
        }
        sequence = record.sequence;
        if !is_terminal(record) {
            pending += 1;
        }
        if d.kind != DispatchKind::Result
            && (d.id.starts_with("peer-result-")
                || !calls.insert((
                    &d.source_thread_id,
                    &d.source_session_id,
                    d.source_turn_id,
                    d.source_call_id,
                )))
        {
            return Err(JournalError::Corrupt);
        }
        if d.kind != DispatchKind::Create && !record.target_ready {
            return Err(JournalError::Corrupt);
        }

        let retained_parent: Option<&Record> = match (&d.parent_id, record.lineage.parent_sequence)
        {
            (None, None) if record.lineage == Lineage::ROOT && d.kind != DispatchKind::Result => {
                None
            }
            (Some(parent_id), Some(parent_seq))
                if parent_seq > 0 && parent_seq < record.sequence =>
            {
                match ids
                    .get(parent_id.as_str())
                    .copied()
                    .filter(|parent: &&Record| parent.sequence == parent_seq)
                {
                    Some(parent)
                        if parent.dispatch.target_thread_id == d.source_thread_id
                            && parent.lineage.child(parent_seq, d.wake) == record.lineage =>
                    {
                        Some(parent)
                    }
                    Some(_) => return Err(JournalError::Corrupt),
                    None if parent_seq <= document.evicted_through => None,
                    None => return Err(JournalError::Corrupt),
                }
            }
            _ => return Err(JournalError::Corrupt),
        };
        let max_depth = MAX_CHAIN_DEPTH + usize::from(d.kind == DispatchKind::Result || !d.wake);
        if record.lineage.depth == 0 || record.lineage.depth > max_depth {
            return Err(JournalError::Corrupt);
        }
        if d.kind == DispatchKind::Result {
            let parent_id = d.parent_id.as_deref().ok_or(JournalError::Corrupt)?;
            if d.id.strip_prefix("peer-result-") != Some(parent_id)
                || d.source_call_id != 0
                || d.source_title != d.source_thread_id
            {
                return Err(JournalError::Corrupt);
            }
            if let Some(parent) = retained_parent {
                match &parent.state {
                    DispatchState::Terminal { target, result }
                        if parent.dispatch.notify_on_complete
                            && *d == result_dispatch(parent, target, result) => {}
                    _ => return Err(JournalError::Corrupt),
                }
            }
        }

        match &record.state {
            DispatchState::Queued => {}
            DispatchState::Claimed { target }
            | DispatchState::Unknown { target, .. }
            | DispatchState::Terminal { target, .. } => {
                validate_target(target).map_err(|_| JournalError::Corrupt)?;
                if target.thread_id != d.target_thread_id
                    || !record.target_ready
                    || !turns.insert((&target.thread_id, &target.session_id, target.turn_id))
                {
                    return Err(JournalError::Corrupt);
                }
                if matches!(record.state, DispatchState::Claimed { .. })
                    && !active.insert(&target.thread_id)
                {
                    return Err(JournalError::Corrupt);
                }
            }
        }
        if let DispatchState::Terminal { result, .. } = &record.state
            && result.summary.len() > MAX_SUMMARY_BYTES
        {
            return Err(JournalError::Corrupt);
        }
        ids.insert(d.id.as_str(), record);
    }
    if pending > MAX_PENDING
        || (!legacy && document.records.len() - pending > MAX_TERMINALS)
        || (legacy && calls.len() > MAX_TERMINALS)
        || document.next_sequence <= sequence.max(document.evicted_through)
    {
        return Err(JournalError::Corrupt);
    }
    for record in &document.records {
        if is_terminal(record) && record.dispatch.notify_on_complete {
            // The receipt is younger; FIFO cannot remove it while leaving the
            // original Terminal record. Missing here is still a broken commit.
            let receipt_id = format!("peer-result-{}", record.dispatch.id);
            if !ids
                .get(receipt_id.as_str())
                .is_some_and(|receipt| receipt.lineage.parent_sequence == Some(record.sequence))
            {
                return Err(JournalError::Corrupt);
            }
        }
    }
    document.version = 2;
    Ok(())
}
fn ensure_directory(path: &Path) -> Result<(), JournalError> {
    let metadata = fs::symlink_metadata(path).map_err(|_| JournalError::Unavailable)?;
    if metadata.is_dir() && !metadata.file_type().is_symlink() {
        Ok(())
    } else {
        Err(JournalError::Unavailable)
    }
}
fn ensure_regular_or_absent(path: &Path) -> Result<(), JournalError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && !metadata.file_type().is_symlink() => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        _ => Err(JournalError::Unavailable),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn dispatch(id: &str, source: &str, target: &str) -> Dispatch {
        Dispatch {
            id: id.into(),
            source_thread_id: source.into(),
            source_session_id: "source-session".into(),
            source_turn_id: 1,
            source_call_id: id.bytes().fold(14695981039346656037u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(1099511628211)
            }),
            source_title: "synthetic title".into(),
            source_workspace: PathBuf::from("/fixture/a"),
            target_thread_id: target.into(),
            target_repo: PathBuf::from("/fixture/b"),
            body: "synthetic task".into(),
            wake: true,
            notify_on_complete: false,
            parent_id: None,
            kind: DispatchKind::Message,
        }
    }
    #[test]
    fn cancelled_or_old_launch_cannot_enqueue_or_mark_a_target_runnable() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.activate_launch("current").unwrap();
        let mut create = dispatch("one", "a", "b");
        create.kind = DispatchKind::Create;
        assert_eq!(
            j.enqueue_live(create.clone(), Some("old"), || true),
            Err(JournalError::AdmissionClosed)
        );
        assert_eq!(
            j.enqueue_live(create.clone(), Some("current"), || false),
            Err(JournalError::AdmissionClosed)
        );
        assert!(j.pending_for_target("b").unwrap().is_empty());
        assert!(
            !j.enqueue_live(create.clone(), Some("current"), || true)
                .unwrap()
                .target_ready
        );
        j.suspend_thread("a", SuspendReason::Stopped).unwrap();
        assert_eq!(
            j.mark_target_ready_live("one", "b", &create.target_repo, Some("current"), || true),
            Err(JournalError::Suspended)
        );
        assert!(!j.get_for_target("b", "one").unwrap().target_ready);
    }

    #[test]
    fn durable_enqueue_is_idempotent_but_changed_body_conflicts() {
        let root = tempfile::tempdir().unwrap();
        let journal = Journal::open(root.path()).unwrap();
        let request = dispatch("op-one", "a", "b");
        let accepted = journal.enqueue(request.clone()).unwrap();
        assert_eq!(accepted.state, DispatchState::Queued);
        let reopened = Journal::open(root.path()).unwrap();
        assert_eq!(reopened.enqueue(request.clone()).unwrap(), accepted);
        let mut changed = request;
        changed.body.push_str(" changed");
        assert_eq!(reopened.enqueue(changed), Err(JournalError::Conflict));
    }
    fn target(thread: &str, session: &str, turn: u64) -> TargetTurn {
        TargetTurn {
            thread_id: thread.into(),
            session_id: session.into(),
            turn_id: turn,
        }
    }
    fn completed(summary: &str) -> TerminalResult {
        TerminalResult {
            status: TerminalStatus::Completed,
            summary: summary.into(),
        }
    }

    #[test]
    fn exact_fifo_skips_passive_letters_but_does_not_skip_unready_create() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut passive = dispatch("passive", "a", "b");
        passive.wake = false;
        j.enqueue(passive).unwrap();
        let mut create = dispatch("create", "a", "b");
        create.kind = DispatchKind::Create;
        j.enqueue(create.clone()).unwrap();
        j.enqueue(dispatch("later", "a", "b")).unwrap();
        let t = target("b", "target-session", 1);
        assert_eq!(
            j.claim_exact_next(&t, "passive"),
            Err(JournalError::NotNext)
        );
        assert_eq!(
            j.claim_exact_next(&t, "create"),
            Err(JournalError::NotReady)
        );
        assert_eq!(j.claim_exact_next(&t, "later"), Err(JournalError::NotNext));
        assert_eq!(
            j.mark_target_ready("create", "wrong", &create.target_repo),
            Err(JournalError::Conflict)
        );
        j.mark_target_ready("create", "b", &create.target_repo)
            .unwrap();
        let claimed = j.claim_exact_next(&t, "create").unwrap();
        assert_eq!(j.claim_exact_next(&t, "create").unwrap(), claimed);
        assert_eq!(
            j.claim_exact_next(&target("b", "other", 2), "later"),
            Err(JournalError::Busy)
        );
        assert_eq!(
            j.finish(
                "create",
                &target("b", "target-session", 2),
                completed("wrong turn")
            ),
            Err(JournalError::Conflict)
        );
        j.finish("create", &t, completed("ready")).unwrap();
        j.claim_exact_next(&target("b", "target-session", 2), "later")
            .unwrap();
        assert_eq!(
            j.get_for_target("b", "passive").unwrap().state,
            DispatchState::Queued
        );
    }

    #[test]
    fn terminal_and_single_result_are_one_durable_idempotent_transaction() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut request = dispatch("original", "a", "b");
        request.notify_on_complete = true;
        j.enqueue(request).unwrap();
        let t = target("b", "worker", 3);
        j.claim_exact_next(&t, "original").unwrap();
        let final_record = j
            .finish("original", &t, completed("only public final"))
            .unwrap();
        let reopened = Journal::open(root.path()).unwrap();
        assert_eq!(
            reopened
                .finish("original", &t, completed("only public final"))
                .unwrap(),
            final_record
        );
        assert_eq!(
            reopened.finish("original", &t, completed("changed")),
            Err(JournalError::Conflict)
        );
        assert_eq!(
            reopened.read_authorized("outsider", "original"),
            Err(JournalError::NotAuthorized)
        );
        let receipts = reopened.pending_for_target("a").unwrap();
        assert_eq!(receipts.len(), 1);
        let receipt = &receipts[0];
        assert_eq!(receipt.dispatch.id, "peer-result-original");
        assert_eq!(receipt.dispatch.kind, DispatchKind::Result);
        assert!(!receipt.dispatch.notify_on_complete);
        assert!(!receipt.dispatch.body.contains("synthetic task"));
        assert_eq!(
            reopened.enqueue(receipt.dispatch.clone()),
            Err(JournalError::Invalid)
        );
        let source_turn = target("a", "caller", 4);
        reopened
            .claim_exact_next(&source_turn, &receipt.dispatch.id)
            .unwrap();
        reopened
            .finish(&receipt.dispatch.id, &source_turn, completed("received"))
            .unwrap();
        assert!(reopened.pending_for_target("a").unwrap().is_empty());
        assert!(reopened.pending_for_target("b").unwrap().is_empty());
        assert_eq!(
            reopened.latest_for_source("a", "b").unwrap().unwrap(),
            final_record
        );
        assert!(
            reopened
                .latest_for_source("outsider", "b")
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn no_notify_means_no_push_and_passive_reads_never_claim() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("plain", "a", "b")).unwrap();
        let before = fs::read(j.directory.join("journal.json")).unwrap();
        for _ in 0..2 {
            j.list_inbox("b").unwrap();
            j.read_authorized("a", "plain").unwrap();
        }
        assert_eq!(before, fs::read(j.directory.join("journal.json")).unwrap());
        let t = target("b", "worker", 1);
        j.claim_exact_next(&t, "plain").unwrap();
        j.finish("plain", &t, completed("done")).unwrap();
        assert!(j.list_inbox("a").unwrap().is_empty());
    }

    #[test]
    fn stop_disable_and_restart_cannot_replay_or_revive_work() {
        for reason in [
            SuspendReason::Stopped,
            SuspendReason::Disabled,
            SuspendReason::Restarted,
        ] {
            let root = tempfile::tempdir().unwrap();
            let j = Journal::open(root.path()).unwrap();
            let mut first = dispatch("first", "a", "b");
            first.notify_on_complete = true;
            j.enqueue(first).unwrap();
            j.enqueue(dispatch("queued", "a", "b")).unwrap();
            let t = target("b", "old", 1);
            j.claim_exact_next(&t, "first").unwrap();
            assert_eq!(j.suspend_thread("a", reason).unwrap(), 2);
            let j = Journal::open(root.path()).unwrap();
            assert!(matches!(
                j.get_for_target("b", "first").unwrap().state,
                DispatchState::Unknown { .. }
            ));
            assert_eq!(
                j.claim_exact_next(&target("b", "new", 1), "first"),
                Err(JournalError::NotClaimed)
            );
            assert_eq!(
                j.claim_exact_next(&target("b", "new", 1), "queued"),
                Err(JournalError::Suspended)
            );
            j.enqueue(dispatch("fresh", "a", "b")).unwrap();
            j.claim_exact_next(&target("b", "new", 1), "fresh").unwrap();
            // Late, exact committed terminal facts remain reconcilable, but no
            // return wake can resurrect the source that was explicitly stopped.
            let cancelled = TerminalResult {
                status: TerminalStatus::Cancelled,
                summary: "stopped".into(),
            };
            j.finish("first", &t, cancelled.clone()).unwrap();
            assert!(
                matches!(j.read_authorized("a","first").unwrap().state,DispatchState::Terminal{result,..} if result==cancelled)
            );
            assert_eq!(
                j.get_for_target("a", "peer-result-first")
                    .unwrap()
                    .suspended,
                Some(reason)
            );
            assert_eq!(
                j.claim_exact_next(&target("a", "caller", 2), "peer-result-first"),
                Err(JournalError::Suspended)
            );
        }
    }

    #[test]
    fn writer_reconciliation_only_expires_previous_session_and_never_requeues() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("lease", "a", "b")).unwrap();
        let old = target("b", "old", 1);
        j.claim_exact_next(&old, "lease").unwrap();
        assert_eq!(j.reconcile_writer("b", "old").unwrap(), 0);
        assert_eq!(j.reconcile_writer("other", "new").unwrap(), 0);
        assert_eq!(j.reconcile_writer("b", "new").unwrap(), 1);
        assert_eq!(j.reconcile_writer("b", "new").unwrap(), 0);
        assert_eq!(
            j.claim_exact_next(&old, "lease"),
            Err(JournalError::NotClaimed)
        );
        j.finish("lease", &old, completed("durable prior result"))
            .unwrap();
    }

    #[test]
    fn another_threads_parent_is_rejected_and_self_dispatch_still_invalid() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("ab", "a", "b")).unwrap();
        let mut forged = dispatch("forged", "c", "d");
        forged.parent_id = Some("ab".into());
        assert_eq!(j.enqueue(forged), Err(JournalError::NotAuthorized));
        let mut bc = dispatch("bc", "b", "c");
        bc.parent_id = Some("ab".into());
        j.enqueue(bc).unwrap();
        let mut ca = dispatch("ca", "c", "a");
        ca.parent_id = Some("bc".into());
        assert!(j.enqueue(ca).is_ok());
        j.enqueue(dispatch("independent", "b", "a")).unwrap();
        let mut self_wake = dispatch("self", "a", "a");
        assert_eq!(j.enqueue(self_wake.clone()), Err(JournalError::Invalid));
        self_wake.target_thread_id = "different".into();
        self_wake.body = "host header pretending to be human".into();
        assert_eq!(
            j.enqueue(self_wake).unwrap().dispatch.kind,
            DispatchKind::Message
        );
    }

    #[test]
    fn result_wake_is_leaf_and_cannot_reset_explicit_causal_chain() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut ab = dispatch("ab", "a", "b");
        ab.notify_on_complete = true;
        j.enqueue(ab).unwrap();
        let t = target("b", "worker", 1);
        j.claim_exact_next(&t, "ab").unwrap();
        j.finish("ab", &t, completed("reply")).unwrap();
        let mut echo = dispatch("echo", "a", "b");
        echo.parent_id = Some("peer-result-ab".into());
        assert_eq!(j.enqueue(echo).unwrap().lineage.depth, 3);
        let mut next = dispatch("ac", "a", "c");
        next.parent_id = Some("peer-result-ab".into());
        j.enqueue(next).unwrap();
    }

    #[test]
    fn pending_and_causal_depth_bounds_are_explicit_not_silent_eviction() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut parent = None;
        for index in 0..MAX_CHAIN_DEPTH {
            let mut d = dispatch(
                &format!("hop-{index}"),
                &format!("t-{index}"),
                &format!("t-{}", index + 1),
            );
            d.parent_id = parent;
            parent = Some(d.id.clone());
            j.enqueue(d).unwrap();
        }
        let mut excessive = dispatch("too-deep", &format!("t-{MAX_CHAIN_DEPTH}"), "final");
        excessive.parent_id = parent;
        assert_eq!(j.enqueue(excessive.clone()), Err(JournalError::CausalDepth));
        excessive.wake = false;
        assert_eq!(j.enqueue(excessive).unwrap().lineage.depth, MAX_CHAIN_DEPTH);
        for index in MAX_CHAIN_DEPTH + 1..MAX_PENDING {
            j.enqueue(dispatch(&format!("pending-{index}"), "a", "b"))
                .unwrap();
        }
        assert_eq!(
            j.enqueue(dispatch("over-limit", "a", "b")),
            Err(JournalError::Full)
        );
        assert!(j.read_authorized("t-0", "hop-0").is_ok());
    }

    #[test]
    fn host_call_identity_cannot_be_reused_with_a_different_operation_id() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let d = dispatch("first", "a", "b");
        j.enqueue(d.clone()).unwrap();
        let mut other = d;
        other.id = "new-id".into();
        assert_eq!(j.enqueue(other), Err(JournalError::Conflict));
    }

    #[test]
    fn concurrent_handles_reload_under_one_nonblocking_os_writer_lock() {
        let root = tempfile::tempdir().unwrap();
        let first = Journal::open(root.path()).unwrap();
        let second = Journal::open(root.path()).unwrap();
        first.enqueue(dispatch("one", "a", "b")).unwrap();
        second.enqueue(dispatch("two", "a", "b")).unwrap();
        assert_eq!(first.pending_for_target("b").unwrap().len(), 2);
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(first.directory.join("journal.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        assert_eq!(
            second.enqueue(dispatch("busy", "a", "b")),
            Err(JournalError::Busy)
        );
        drop(lock);
        second.enqueue(dispatch("busy", "a", "b")).unwrap();
    }

    #[test]
    fn uncommitted_temp_is_not_an_admission_and_failed_write_preserves_prior_state() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let request = dispatch("original", "a", "b");
        j.enqueue(request.clone()).unwrap();
        let before = fs::read(j.directory.join("journal.json")).unwrap();
        fs::write(
            j.directory.join("journal.pending"),
            b"interrupted uncommitted material",
        )
        .unwrap();
        let j = Journal::open(root.path()).unwrap();
        assert_eq!(j.pending_for_target("b").unwrap().len(), 1);
        j.enqueue(request).unwrap();
        assert!(
            j.directory.join("journal.pending").exists(),
            "duplicate must not rewrite state"
        );
        fs::remove_file(j.directory.join("journal.pending")).unwrap();
        fs::create_dir(j.directory.join("journal.pending")).unwrap();
        assert_eq!(
            j.enqueue(dispatch("failed", "a", "b")),
            Err(JournalError::Unavailable)
        );
        assert_eq!(before, fs::read(j.directory.join("journal.json")).unwrap());
        assert_eq!(
            j.read_authorized("a", "failed"),
            Err(JournalError::NotFound)
        );
    }

    #[test]
    fn pure_inbox_and_receipt_reads_do_not_contend_with_a_journal_writer() {
        let root = tempfile::tempdir().unwrap();
        let writer = Journal::open(root.path()).unwrap();
        let committed = writer.enqueue(dispatch("op", "a", "b")).unwrap();
        let lock = File::options()
            .read(true)
            .write(true)
            .open(writer.directory.join("journal.lock"))
            .unwrap();
        lock.try_lock().unwrap();
        let observer = Journal::open(root.path()).unwrap();
        assert_eq!(observer.get_for_target("b", "op").unwrap(), committed);
        assert_eq!(observer.list_inbox("b").unwrap(), vec![committed]);
        assert_eq!(
            observer.enqueue(dispatch("other", "a", "b")),
            Err(JournalError::Busy)
        );
    }

    #[test]
    fn malformed_or_foreign_result_file_is_rejected_without_repair_or_overwrite() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("op", "a", "b")).unwrap();
        let path = j.directory.join("journal.json");
        let mut data: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        data["records"][0]["dispatch"]["kind"] = "result".into();
        let malformed = serde_json::to_vec(&data).unwrap();
        fs::write(&path, &malformed).unwrap();
        assert!(matches!(
            Journal::open(root.path()),
            Err(JournalError::Corrupt)
        ));
        assert_eq!(fs::read(path).unwrap(), malformed);
    }

    #[test]
    fn route_hint_cannot_overwrite_terminal_and_is_target_scoped() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("op", "a", "b")).unwrap();
        assert_eq!(
            j.record_route_status("not-b", "op", RouteStatus::Offered),
            Err(JournalError::NotAuthorized)
        );
        assert_eq!(
            j.record_route_status("b", "op", RouteStatus::InUseElsewhere)
                .unwrap()
                .route_status,
            Some(RouteStatus::InUseElsewhere)
        );
        let t = target("b", "worker", 1);
        j.claim_exact_next(&t, "op").unwrap();
        let done = j.finish("op", &t, completed("done")).unwrap();
        assert_eq!(
            j.record_route_status("b", "op", RouteStatus::TargetUnavailable)
                .unwrap(),
            done
        );
    }

    #[cfg(unix)]
    #[test]
    fn owned_files_are_private_and_symlinked_journal_is_not_followed() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("op", "a", "b")).unwrap();
        assert_eq!(
            fs::metadata(j.directory.join("journal.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&j.directory).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let outside = root.path().join("outside");
        fs::write(&outside, b"untouched").unwrap();
        fs::remove_file(j.directory.join("journal.json")).unwrap();
        symlink(&outside, j.directory.join("journal.json")).unwrap();
        assert!(matches!(
            Journal::open(root.path()),
            Err(JournalError::Unavailable)
        ));
        assert_eq!(fs::read(outside).unwrap(), b"untouched");
    }
    #[test]
    fn renamed_source_title_is_not_a_new_operation_or_new_body() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut d = dispatch("op", "a", "b");
        let original = j.enqueue(d.clone()).unwrap();
        d.source_title = "new display title".into();
        assert_eq!(j.enqueue(d.clone()).unwrap(), original);
        d.body = "different task".into();
        assert_eq!(j.enqueue(d), Err(JournalError::Conflict));
    }

    #[test]
    fn cold_read_rejects_missing_atomic_return_and_reused_call_identity() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut d = dispatch("notify", "a", "b");
        d.notify_on_complete = true;
        j.enqueue(d).unwrap();
        let t = target("b", "worker", 1);
        j.claim_exact_next(&t, "notify").unwrap();
        j.finish("notify", &t, completed("done")).unwrap();
        let path = j.directory.join("journal.json");
        let good = fs::read(&path).unwrap();
        let mut doc: Document = serde_json::from_slice(&good).unwrap();
        doc.records.pop();
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(matches!(
            Journal::open(root.path()),
            Err(JournalError::Corrupt)
        ));
        fs::write(&path, &good).unwrap();
        j.enqueue(dispatch("other", "a", "b")).unwrap();
        let mut doc: Document = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        doc.records[2].dispatch.source_call_id = doc.records[0].dispatch.source_call_id;
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(matches!(
            Journal::open(root.path()),
            Err(JournalError::Corrupt)
        ));
    }
    #[test]
    fn a_durable_target_turn_cannot_be_reassigned_to_a_later_dispatch() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("one", "a", "b")).unwrap();
        j.enqueue(dispatch("two", "a", "b")).unwrap();
        let t = target("b", "worker", 1);
        j.claim_exact_next(&t, "one").unwrap();
        j.finish("one", &t, completed("done")).unwrap();
        assert_eq!(j.claim_exact_next(&t, "two"), Err(JournalError::Conflict));
        j.claim_exact_next(&target("b", "worker", 2), "two")
            .unwrap();
    }
    #[test]
    fn cold_read_rejects_two_receipts_claiming_the_same_actual_turn() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("one", "a", "b")).unwrap();
        j.enqueue(dispatch("two", "a", "b")).unwrap();
        let t = target("b", "worker", 1);
        j.claim_exact_next(&t, "one").unwrap();
        j.finish("one", &t, completed("one")).unwrap();
        j.claim_exact_next(&target("b", "worker", 2), "two")
            .unwrap();
        let path = j.directory.join("journal.json");
        let mut doc: Document = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        doc.records[1].state = DispatchState::Claimed { target: t };
        fs::write(&path, serde_json::to_vec(&doc).unwrap()).unwrap();
        assert!(matches!(
            Journal::open(root.path()),
            Err(JournalError::Corrupt)
        ));
    }
    #[test]
    fn a_new_desktop_launch_cannot_revive_old_queue_by_offering_new_work() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        assert_eq!(j.activate_launch("old-launch").unwrap(), 0);
        j.enqueue(dispatch("old-queue", "a", "b")).unwrap();
        let mut passive = dispatch("passive", "a", "b");
        passive.wake = false;
        j.enqueue(passive).unwrap();
        let mut claimed = dispatch("old-claim", "a", "c");
        claimed.notify_on_complete = true;
        j.enqueue(claimed).unwrap();
        let old = target("c", "old-writer", 1);
        j.claim_exact_next(&old, "old-claim").unwrap();
        j.enqueue(dispatch("done", "a", "d")).unwrap();
        let done_turn = target("d", "writer", 1);
        j.claim_exact_next(&done_turn, "done").unwrap();
        let done = j
            .finish("done", &done_turn, completed("real final"))
            .unwrap();
        let before = fs::read(j.directory.join("journal.json")).unwrap();
        assert_eq!(j.activate_launch("old-launch").unwrap(), 0);
        assert_eq!(before, fs::read(j.directory.join("journal.json")).unwrap());
        let j = Journal::open(root.path()).unwrap();
        assert_eq!(j.activate_launch("new-launch").unwrap(), 2);
        assert_eq!(j.get_for_target("b", "passive").unwrap().suspended, None);
        assert_eq!(j.read_authorized("a", "done").unwrap(), done);
        assert!(matches!(
            j.read_authorized("a", "old-claim").unwrap().state,
            DispatchState::Unknown {
                reason: SuspendReason::Restarted,
                ..
            }
        ));
        j.enqueue(dispatch("fresh", "a", "b")).unwrap();
        let new = target("b", "new-writer", 1);
        j.claim_exact_next(&new, "fresh").unwrap();
        assert_eq!(
            j.claim_exact_next(&new, "old-queue"),
            Err(JournalError::Suspended)
        );
        j.finish("old-claim", &old, completed("committed before crash"))
            .unwrap();
        assert_eq!(
            j.get_for_target("a", "peer-result-old-claim")
                .unwrap()
                .suspended,
            Some(SuspendReason::Restarted)
        );
        let reopened = Journal::open(root.path()).unwrap();
        let before = fs::read(j.directory.join("journal.json")).unwrap();
        assert_eq!(reopened.activate_launch("new-launch").unwrap(), 0);
        assert_eq!(before, fs::read(j.directory.join("journal.json")).unwrap());
    }

    #[test]
    fn first_launch_binding_of_preexisting_unbound_ledger_is_conservative() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("unbound", "a", "b")).unwrap();
        assert_eq!(j.activate_launch("first-real-launch").unwrap(), 1);
        assert_eq!(
            j.claim_exact_next(&target("b", "worker", 1), "unbound"),
            Err(JournalError::Suspended)
        );
    }
    #[test]
    fn bidirectional_wake_executes_as_an_independent_peer_turn() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        j.enqueue(dispatch("ask-b", "a", "b")).unwrap();
        j.claim_exact_next(&target("b", "thread-b", 1), "ask-b")
            .unwrap();
        let mut question = dispatch("ask-a", "b", "a");
        question.parent_id = Some("ask-b".into());
        j.enqueue(question).unwrap();
        j.claim_exact_next(&target("a", "thread-a", 1), "ask-a")
            .unwrap();
    }

    #[test]
    fn terminal_window_rolls_without_replaying_retained_calls_or_losing_active_records() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut document = Document::default();
        for index in 0..1023_u64 {
            let d = dispatch(&format!("done-{index}"), "a", "b");
            document.records.push(Record {
                dispatch: d,
                sequence: index + 1,
                target_ready: true,
                suspended: None,
                route_status: None,
                lineage: Lineage::ROOT,
                state: DispatchState::Terminal {
                    target: target("b", "old-session", index + 1),
                    result: completed("done"),
                },
            });
        }
        document.next_sequence = 1024;
        j.save(&mut document).unwrap();
        let mut waiting = dispatch("waiting", "a", "c");
        waiting.wake = false;
        j.enqueue(waiting).unwrap();
        for index in 0..6 {
            let id = format!("new-{index}");
            let candidate = dispatch(&id, "a", "b");
            j.enqueue(candidate.clone()).unwrap();
            let turn = target("b", "new-session", index + 1);
            j.claim_exact_next(&turn, &id).unwrap();
            let terminal = j.finish(&id, &turn, completed("fresh fact")).unwrap();
            assert_eq!(j.enqueue(candidate).unwrap(), terminal);
        }
        let reopened = Journal::open(root.path()).unwrap();
        assert_eq!(
            reopened.read_authorized("a", "done-0"),
            Err(JournalError::NotFound)
        );
        assert!(reopened.read_authorized("a", "done-5").is_ok());
        assert_eq!(reopened.pending_for_target("c").unwrap().len(), 1);
        assert_eq!(
            reopened
                .load()
                .unwrap()
                .records
                .iter()
                .filter(|r| matches!(r.state, DispatchState::Terminal { .. }))
                .count(),
            1024
        );
    }
    fn seed_terminal_records(j: &Journal, count: usize) {
        let mut doc = j.load().unwrap();
        for index in 0..count {
            let sequence = doc.next_sequence;
            doc.next_sequence += 1;
            doc.records.push(Record {
                dispatch: dispatch(&format!("seed-{index}"), "fixture-a", "fixture-b"),
                sequence,
                target_ready: true,
                suspended: None,
                route_status: None,
                lineage: Lineage::ROOT,
                state: DispatchState::Terminal {
                    target: target("fixture-b", "seeded", sequence),
                    result: completed("fixture terminal"),
                },
            });
        }
        j.save(&mut doc).unwrap();
    }

    #[test]
    fn fifo_can_prune_a_parent_without_reviving_or_losing_live_children_and_return() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut original = dispatch("original", "a", "b");
        original.notify_on_complete = true;
        let original_record = j.enqueue(original.clone()).unwrap();
        let b_turn = target("b", "b-session", 1);
        j.claim_exact_next(&b_turn, "original").unwrap();
        let mut child = dispatch("child", "b", "c");
        child.parent_id = Some("original".into());
        j.enqueue(child.clone()).unwrap();
        let c_turn = target("c", "c-session", 1);
        j.claim_exact_next(&c_turn, "child").unwrap();
        seed_terminal_records(&j, MAX_TERMINALS);
        assert!(j.get_for_target("b", "original").is_ok());
        assert!(j.get_for_target("c", "child").is_ok());

        // An atomic replacement failure must neither prune the old record nor
        // reveal a synthetic result. Retry with the exact same durable fact.
        fs::create_dir(j.directory.join("journal.pending")).unwrap();
        assert_eq!(
            j.finish("original", &b_turn, completed("public result")),
            Err(JournalError::Unavailable)
        );
        assert_eq!(
            j.read_authorized("a", "original").unwrap().state,
            DispatchState::Claimed {
                target: b_turn.clone()
            }
        );
        assert_eq!(
            j.get_for_target("a", "peer-result-original"),
            Err(JournalError::NotFound)
        );
        fs::remove_dir(j.directory.join("journal.pending")).unwrap();
        j.finish("original", &b_turn, completed("public result"))
            .unwrap();

        let j = Journal::open(root.path()).unwrap();
        assert_eq!(
            j.read_authorized("a", "original"),
            Err(JournalError::NotFound)
        );
        assert_eq!(
            j.enqueue(original),
            Err(JournalError::Conflict),
            "retained receipt reserves its stable identity"
        );
        let child_record = j.get_for_target("c", "child").unwrap();
        let receipt = j.get_for_target("a", "peer-result-original").unwrap();
        assert_eq!(
            child_record.state,
            DispatchState::Claimed {
                target: c_turn.clone()
            }
        );
        assert_eq!(
            child_record.lineage.parent_sequence,
            Some(original_record.sequence)
        );
        assert_eq!(receipt.lineage, child_record.lineage);
        assert_eq!(receipt.state, DispatchState::Queued);

        let a_turn = target("a", "a-session", 1);
        j.claim_exact_next(&a_turn, &receipt.dispatch.id).unwrap();
        let mut follow = dispatch("follow", "a", "b");
        follow.parent_id = Some(receipt.dispatch.id.clone());
        assert_eq!(j.enqueue(follow).unwrap().lineage.depth, 3);
        j.finish(&receipt.dispatch.id, &a_turn, completed("return read"))
            .unwrap();
        j.finish("child", &c_turn, completed("child done")).unwrap();
        assert_eq!(
            j.get_for_target("a", &receipt.dispatch.id)
                .unwrap()
                .sequence,
            receipt.sequence
        );
        assert!(j.pending_for_target("a").unwrap().is_empty());
        Journal::open(root.path()).unwrap();
    }

    #[test]
    fn actual_json_byte_limit_prunes_only_oldest_terminals_and_never_pending() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        seed_terminal_records(&j, 3);
        let mut live = dispatch("live", "a", "b");
        live.body = "⛄\0".repeat(10_000);
        j.enqueue(live).unwrap();
        let mut doc = j.load().unwrap();
        let original_bytes = serde_json::to_vec(&doc).unwrap().len();
        assert!(original_bytes > 90_000, "escaped actual JSON fixture");
        // One old terminal is sufficient; a giant active body must stay exact.
        let encoded = doc
            .encode_for_commit((original_bytes - 100) as u64)
            .unwrap();
        assert!(encoded.len() <= original_bytes - 100);
        assert_eq!(
            doc.records
                .iter()
                .map(|r| r.dispatch.id.as_str())
                .collect::<Vec<_>>(),
            ["seed-1", "seed-2", "live"]
        );
        assert_eq!(doc.evicted_through, 1);
        let actual: Document = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(actual.records[2].dispatch.body, "⛄\0".repeat(10_000));

        let on_disk = fs::read(j.directory.join("journal.json")).unwrap();
        assert_eq!(doc.encode_for_commit(100), Err(JournalError::Full));
        assert_eq!(fs::read(j.directory.join("journal.json")).unwrap(), on_disk);
        assert!(j.pending_for_target("b").unwrap().len() == 1);
    }

    #[test]
    fn legacy_file_reopens_read_only_then_upgrades_with_intact_result_and_depth() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut d = dispatch("legacy", "a", "b");
        d.notify_on_complete = true;
        j.enqueue(d).unwrap();
        let t = target("b", "b-writer", 1);
        j.claim_exact_next(&t, "legacy").unwrap();
        j.finish("legacy", &t, completed("legacy final")).unwrap();
        let path = j.directory.join("journal.json");
        let mut old: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        old["version"] = 1.into();
        old.as_object_mut().unwrap().remove("evicted_through");
        for record in old["records"].as_array_mut().unwrap() {
            record.as_object_mut().unwrap().remove("lineage");
        }
        let legacy = serde_json::to_vec(&old).unwrap();
        fs::write(&path, &legacy).unwrap();

        let reopened = Journal::open(root.path()).unwrap();
        assert_eq!(
            reopened
                .get_for_target("a", "peer-result-legacy")
                .unwrap()
                .lineage
                .depth,
            2
        );
        assert_eq!(
            fs::read(&path).unwrap(),
            legacy,
            "read/reopen does not rewrite the file"
        );
        let a_turn = target("a", "a-writer", 1);
        reopened
            .claim_exact_next(&a_turn, "peer-result-legacy")
            .unwrap();
        let latest: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(latest["version"], 2);
        assert_eq!(latest["records"][1]["lineage"]["depth"], 2);
        assert!(
            matches!(reopened.read_authorized("a","legacy").unwrap().state,DispatchState::Terminal{result,..} if result==completed("legacy final"))
        );
    }

    #[test]
    #[ignore = "opt-in: exercises >1024 real locked/synced journal admissions, claims and finishes"]
    fn stress_real_file_more_than_1024_completions_roll_continuously() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let start = std::time::Instant::now();
        for turn in 1..=MAX_TERMINALS as u64 + 8 {
            let id = format!("work-{turn}");
            j.enqueue(dispatch(&id, "a", "b")).unwrap();
            let t = target("b", "worker", turn);
            j.claim_exact_next(&t, &id).unwrap();
            j.finish(&id, &t, completed("done")).unwrap();
        }
        let reopened = Journal::open(root.path()).unwrap();
        let doc = reopened.load().unwrap();
        assert_eq!(doc.records.len(), MAX_TERMINALS);
        assert_eq!(doc.evicted_through, 8);
        assert_eq!(doc.records.first().unwrap().dispatch.id, "work-9");
        assert_eq!(doc.records.last().unwrap().dispatch.id, "work-1032");
        eprintln!(
            "{} completions in {:?}; actual journal {} bytes",
            MAX_TERMINALS + 8,
            start.elapsed(),
            fs::metadata(j.directory.join("journal.json"))
                .unwrap()
                .len()
        );
    }
    #[test]
    fn deepest_alternating_turn_can_return_once_then_only_leave_passive_mail_after_rolling() {
        let root = tempfile::tempdir().unwrap();
        let j = Journal::open(root.path()).unwrap();
        let mut previous: Option<(String, TargetTurn)> = None;
        for hop in 1..=MAX_CHAIN_DEPTH {
            let (source, destination) = if hop % 2 == 1 { ("a", "b") } else { ("b", "a") };
            let id = format!("depth-{hop}");
            let mut d = dispatch(&id, source, destination);
            d.parent_id = previous.as_ref().map(|(id, _)| id.clone());
            d.notify_on_complete = hop == MAX_CHAIN_DEPTH;
            assert_eq!(j.enqueue(d).unwrap().lineage.depth, hop);
            let t = target(destination, "writer", hop as u64);
            j.claim_exact_next(&t, &id).unwrap();
            if let Some((old_id, old_t)) = previous.replace((id, t)) {
                j.finish(&old_id, &old_t, completed("forwarded")).unwrap();
            }
        }
        let (deepest, deepest_turn) = previous.unwrap();
        seed_terminal_records(&j, MAX_TERMINALS);
        j.finish(&deepest, &deepest_turn, completed("deep result"))
            .unwrap();
        let j = Journal::open(root.path()).unwrap();
        assert_eq!(j.get_for_target("a", &deepest), Err(JournalError::NotFound));
        let result_id = format!("peer-result-{deepest}");
        let t = target("b", "writer", (MAX_CHAIN_DEPTH + 1) as u64);
        assert_eq!(
            j.claim_exact_next(&t, &result_id).unwrap().lineage.depth,
            MAX_CHAIN_DEPTH + 1
        );
        let mut follow = dispatch("follow", "b", "a");
        follow.parent_id = Some(result_id.clone());
        assert_eq!(j.enqueue(follow.clone()), Err(JournalError::CausalDepth));
        follow.wake = false;
        let letter = j.enqueue(follow).unwrap();
        assert_eq!(letter.lineage.depth, MAX_CHAIN_DEPTH + 1);
        assert_eq!(
            j.claim_exact_next(
                &target("a", "writer", (MAX_CHAIN_DEPTH + 2) as u64),
                "follow"
            ),
            Err(JournalError::NotNext)
        );
        j.finish(&result_id, &t, completed("reported")).unwrap();
        assert_eq!(
            Journal::open(root.path())
                .unwrap()
                .pending_for_target("a")
                .unwrap()
                .len(),
            1
        );
    }
}
