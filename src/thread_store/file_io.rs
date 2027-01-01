//! File boundary for the writer lease and file-backed state.
use super::*;
use std::fs::TryLockError;
use std::io::BufReader;

/// Retry only operations which have no partially-applied append semantics.
pub(super) fn retry_io<T>(mut operation: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for attempt in 0..4 {
        match operation() {
            Err(error) if attempt < 3 && transient_io(&error) => {
                std::thread::sleep(std::time::Duration::from_millis(10 << attempt))
            }
            result => return result,
        }
    }
    unreachable!("bounded retry returns on last attempt")
}

fn transient_io(error: &std::io::Error) -> bool {
    error.kind() == ErrorKind::Interrupted
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)))
}

#[cfg(test)]
pub(super) use fault_injection::FaultFile as StoreFile;
#[cfg(not(test))]
pub(super) type StoreFile = File;

pub(super) fn buffered_writer(file: File) -> BufWriter<StoreFile> {
    #[cfg(test)]
    let file = StoreFile::new(file);
    BufWriter::new(file)
}

pub(crate) fn acquire_thread_lock(path: &Path) -> Result<File, ThreadStoreError> {
    let lock_path = thread_lock_path(path);
    let file = retry_io(|| {
        OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(&lock_path)
    })
    .map_err(|error| ThreadStoreError::Io(error.kind()))?;
    file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => ThreadStoreError::ThreadAlreadyActive,
        TryLockError::Error(error) => ThreadStoreError::Io(error.kind()),
    })?;
    Ok(file)
}

pub(crate) fn thread_lock_path(path: &Path) -> PathBuf {
    let mut lock_path = path.as_os_str().to_os_string();
    lock_path.push(".lock");
    PathBuf::from(lock_path)
}

/// Non-blocking probe for whether another process currently holds the exclusive
/// writer lock for `path`. Does not acquire a writer lease.
pub fn is_thread_occupied(path: &Path) -> bool {
    let lock_path = thread_lock_path(path);
    let Ok(metadata) = fs::symlink_metadata(&lock_path) else {
        return false;
    };
    if !metadata.file_type().is_file() {
        return false;
    }
    let Ok(file) = File::open(&lock_path) else {
        return false;
    };
    matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock))
}

pub(super) fn ensure_state_outside_repository(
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
    if dunce::simplified(&candidate).starts_with(dunce::simplified(repository.root())) {
        return Err(ThreadStoreError::StateInsideRepository);
    }
    Ok(())
}

impl JsonlThreadStore {
    pub fn create(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
    ) -> Result<Self, ThreadStoreError> {
        let operation_id = crate::logging::new_operation_id();
        let span = tracing::info_span!("thread_creation", operation_id = operation_id.as_str());
        let _entered = span.enter();
        let started = std::time::Instant::now();
        tracing::info!(event = "thread_create_started");
        let result = Self::create_inner(path, thread_id, repository, None);
        let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        match &result {
            Ok(store) => tracing::info!(
                event = "thread_create_finished",
                thread_id = store.thread_id.as_str(),
                result = "success",
                elapsed_ms
            ),
            Err(error) => tracing::error!(
                event = "thread_create_finished",
                result = "failure",
                elapsed_ms,
                reason = error.log_name()
            ),
        }
        result
    }

    pub fn create_subagent(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
        origin: SubagentOrigin,
    ) -> Result<Self, ThreadStoreError> {
        origin
            .validate()
            .map_err(|_| ThreadStoreError::InvalidRecord)?;
        Self::create_inner(path, thread_id, repository, Some(origin))
    }

    fn create_inner(
        path: impl AsRef<Path>,
        thread_id: impl Into<String>,
        repository: &RepositoryBinding,
        subagent_origin: Option<SubagentOrigin>,
    ) -> Result<Self, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let thread_id = thread_id.into();
        if thread_id.trim().is_empty() {
            return Err(ThreadStoreError::EmptyThreadId);
        }
        if subagent_origin
            .as_ref()
            .is_some_and(|origin| origin.parent_thread_id() == thread_id)
        {
            return Err(ThreadStoreError::InvalidRecord);
        }
        ensure_state_outside_repository(&path, repository, false)?;
        let lock = Arc::new(acquire_thread_lock(&path)?);
        working_model::ensure_absent(&path)?;
        let file = OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .map_err(|error| match error.kind() {
                ErrorKind::AlreadyExists => ThreadStoreError::AlreadyExists,
                kind => ThreadStoreError::Io(kind),
            })?;
        let mut store = Self {
            read_handle: ThreadReadHandle::new(
                &path,
                &thread_id,
                repository,
                subagent_origin.clone(),
                0,
                Arc::downgrade(&lock),
            ),
            path,
            _lock: lock,
            writer: Some(buffered_writer(file)),
            thread_id,
            repository: repository.clone(),
            restored_history: subagent_origin
                .as_ref()
                .map_or_else(InMemoryHistory::new, SubagentOrigin::initial_history),
            subagent_origin: subagent_origin.clone(),
            skills_discovery_directory: None,
            display_history: Vec::new(),
            recovery_events: Vec::new(),
            next_sequence: 1,
            responses_state_seen: false,
            next_call_id: 1,
            usage_snapshot: UsageSnapshot::default(),
            usage_samples: HashSet::new(),
            pending_compaction_observation: None,
            compaction_read_cache: Default::default(),
            active_turn: None,
            sampled_models: SampledModelProjection::default(),
            working_model_selection: None,
            working_model_selection_invalid: false,
            #[cfg(test)]
            successful_appends_before_failure: None,
            #[cfg(test)]
            io_failure_after_appends: None,
        };
        store.append_scoped(
            None,
            None,
            None,
            ThreadEvent::ThreadCreated {
                repository_root: repository.root().to_path_buf(),
                usage_tracking: true,
                subagent_origin,
                fork_origin: None,
            },
        )?;
        Ok(store)
    }

    pub fn open(path: impl AsRef<Path>) -> Result<Self, ThreadStoreError> {
        let operation_id = crate::logging::new_operation_id();
        let span = tracing::info_span!("thread_recovery", operation_id = operation_id.as_str());
        let _entered = span.enter();
        let started = std::time::Instant::now();
        tracing::info!(event = "thread_open_started");
        let result = Self::open_inner(path);
        let elapsed_ms = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
        match &result {
            Ok(store) => tracing::info!(
                event = "thread_open_finished",
                thread_id = store.thread_id.as_str(),
                result = "success",
                count = store.recovery_events.len(),
                elapsed_ms
            ),
            Err(error) => tracing::error!(
                event = "thread_open_finished",
                result = "failure",
                elapsed_ms,
                reason = error.log_name()
            ),
        }
        result
    }

    fn open_inner(path: impl AsRef<Path>) -> Result<Self, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let inspected = Self::inspect_header(&path)?;
        let canonical =
            fs::canonicalize(&path).map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let managed_root = inspected.subagent_origin.is_none()
            && crate::conversation_catalog::is_managed_root_path(
                &canonical,
                &inspected.repository,
                &inspected.thread_id,
            );
        // A managed pathname and any alias must use the exact same writer
        // lock and marker, before opening a writable handle or repairing.
        let path = dunce::simplified(&canonical).to_owned();
        let lock = Arc::new(acquire_thread_lock(&path)?);
        if managed_root {
            use crate::conversation_catalog::{ConversationCatalog, ConversationCatalogError};
            ConversationCatalog::ensure_resumable(&path).map_err(|e| match e {
                ConversationCatalogError::ThreadArchived => ThreadStoreError::ThreadArchived,
                ConversationCatalogError::Io(kind) => ThreadStoreError::Io(kind),
                _ => ThreadStoreError::InvalidArchiveState,
            })?;
        }
        Self::open_locked(path, lock)
    }

    /// Reconcile after an uncertain write without dropping the existing writer lease.
    /// No tool is replayed. The caller must install the recovered history before a new turn.
    pub(crate) fn recover_after_write_failure(&mut self) -> Result<(), ThreadStoreError> {
        if let Some(writer) = self.writer.take() {
            let _ = writer.into_parts();
        }
        let mut recovered = Self::open_locked(self.path.clone(), self._lock.clone())?;
        if recovered.thread_id != self.thread_id || recovered.repository != self.repository {
            return Err(ThreadStoreError::ThreadMismatch);
        }
        self.read_handle
            .reset(recovered.read_handle.committed_byte_length());
        recovered.read_handle = self.read_handle.clone();
        *self = recovered;
        Ok(())
    }

    fn open_locked(path: PathBuf, lock: Arc<File>) -> Result<Self, ThreadStoreError> {
        let mut file = retry_io(|| OpenOptions::new().read(true).write(true).open(&path)).map_err(
            |error| match error.kind() {
                ErrorKind::NotFound => ThreadStoreError::NotFound,
                kind => ThreadStoreError::Io(kind),
            },
        )?;
        let parsed = record::parse_reader(BufReader::new(&mut file))?;
        let records = parsed.records;
        let valid_length = parsed.valid_length;
        let (thread_id, repository) = validate_thread_header(&records, &path)?;
        let subagent_origin = header_origin(&records).cloned();
        let selected_model =
            working_model::observe(&path, &repository, &thread_id, subagent_origin.is_some());
        let mut recovery_events = parsed.warnings;
        if valid_length < parsed.total_length {
            recovery_events.push(ThreadRecoveryEvent::TailBytesDiscarded {
                bytes: parsed.total_length - valid_length,
            });
            retry_io(|| file.set_len(valid_length))
                .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            file.sync_data()
                .map_err(|error| ThreadStoreError::Io(error.kind()))?;
            tracing::warn!(
                event = "thread_tail_repaired",
                thread_id = thread_id.as_str(),
                bytes = parsed.total_length - valid_length
            );
        }
        file.seek(SeekFrom::End(0))
            .map_err(|error| ThreadStoreError::Io(error.kind()))?;
        let mut virtual_records = edit::effective_records(&records)?.into_owned();
        let repair = match find_incomplete_turn(&virtual_records[1..]) {
            Ok(repair) => repair,
            Err(_) if !recovery_events.is_empty() => None,
            Err(error) => return Err(error),
        };
        if let Some(repair) = &repair {
            extend_with_repair_records(&mut virtual_records, &thread_id, repair);
        }
        let (restored_history, next_call_id) =
            match restore_history(&virtual_records[1..], subagent_origin.as_ref()) {
                Ok(history) => history,
                Err(_) if !recovery_events.is_empty() => {
                    tracing::warn!(event = "thread_history_compatibility_projection");
                    recovery_events.push(ThreadRecoveryEvent::CompatibilityWarning { line: 0 });
                    projection::recover_readable_history(
                        &virtual_records[1..],
                        subagent_origin.as_ref(),
                    )
                }
                Err(error) => return Err(error),
            };
        let display_history = project_display_history(&virtual_records[1..]);
        let (usage_snapshot, usage_samples) = restore_usage(&records)?;
        let pending_compaction_observation = match pending_compaction_observation(&virtual_records)
        {
            Ok(pending) => pending,
            Err(_) => {
                recovery_events.push(ThreadRecoveryEvent::CompatibilityWarning { line: 0 });
                None
            }
        };
        // One light notice, not one UI row for every skipped extension.
        let mut notice_seen = false;
        recovery_events.retain(|event| {
            if matches!(event, ThreadRecoveryEvent::CompatibilityWarning { .. }) {
                let keep = !notice_seen;
                notice_seen = true;
                keep
            } else {
                true
            }
        });
        let responses_state_seen = responses_state_seen(&virtual_records);
        let sampled_models = sampled_model_projection(&virtual_records);
        let mut store = Self {
            read_handle: ThreadReadHandle::new(
                &path,
                &thread_id,
                &repository,
                subagent_origin.clone(),
                valid_length as u64,
                Arc::downgrade(&lock),
            ),
            path,
            _lock: lock,
            writer: Some(buffered_writer(file)),
            thread_id,
            repository,
            subagent_origin,
            skills_discovery_directory: records.iter().find_map(|r| {
                if let ThreadEvent::SkillsDiscoveryDirectory { directory } = &r.event {
                    Some(directory.clone())
                } else {
                    None
                }
            }),
            restored_history,
            display_history,
            recovery_events,
            next_sequence: records.last().map_or(1, |r| r.sequence.saturating_add(1)),
            responses_state_seen,
            next_call_id,
            usage_snapshot,
            usage_samples,
            pending_compaction_observation,
            compaction_read_cache: Default::default(),
            active_turn: None,
            sampled_models,
            working_model_selection: selected_model.selection,
            working_model_selection_invalid: selected_model.invalid,
            #[cfg(test)]
            successful_appends_before_failure: None,
            #[cfg(test)]
            io_failure_after_appends: None,
        };
        if let Some(repair) = repair {
            for call_id in repair.unresolved_call_ids {
                store.append_recovery(ThreadEvent::CallOutcomeUnknown {
                    interrupted_session_id: repair.session_id.clone(),
                    interrupted_turn_id: repair.turn_id,
                    call_id,
                })?;
                store
                    .recovery_events
                    .push(ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
                        interrupted_session_id: repair.session_id.clone(),
                        interrupted_turn_id: repair.turn_id,
                        call_id,
                    });
            }
            store.append_recovery(ThreadEvent::Interrupted {
                interrupted_session_id: repair.session_id.clone(),
                interrupted_turn_id: repair.turn_id,
            })?;
            store
                .recovery_events
                .push(ThreadRecoveryEvent::InterruptedRecorded {
                    interrupted_session_id: repair.session_id,
                    interrupted_turn_id: repair.turn_id,
                });
        }
        if !store
            .recovery_events
            .iter()
            .any(|e| matches!(e, ThreadRecoveryEvent::CompatibilityWarning { .. }))
        {
            images::cleanup_orphans(&store.path, &records);
        }
        Ok(store)
    }

    pub fn inspect(path: impl AsRef<Path>) -> Result<ThreadInspection, ThreadStoreError> {
        let path = path.as_ref().to_path_buf();
        let file = retry_io(|| File::open(&path)).map_err(|error| match error.kind() {
            ErrorKind::NotFound => ThreadStoreError::NotFound,
            kind => ThreadStoreError::Io(kind),
        })?;
        let parsed = record::parse_reader(BufReader::new(file))?;
        let records = parsed.records;
        let valid_length = parsed.valid_length;
        let (thread_id, repository) = validate_thread_header(&records, &path)?;
        let effective = edit::effective_records(&records)?;
        let repair = find_incomplete_turn(&effective[1..]).unwrap_or(None);
        let mut recovery_required =
            valid_length < parsed.total_length || !parsed.warnings.is_empty() || repair.is_some();
        let user_messages = effective
            .iter()
            .filter_map(|record| match &record.event {
                ThreadEvent::UserMessage { content }
                | ThreadEvent::SkillUserMessageSubmitted { content, .. }
                | ThreadEvent::ImageUserMessageSubmitted { content, .. }
                | ThreadEvent::UserMessageSubmitted { content, .. } => {
                    let text = content.split_whitespace().collect::<Vec<_>>().join(" ");
                    (!text.is_empty()).then_some(text)
                }
                _ => None,
            })
            .collect();
        let mut virtual_records = effective.into_owned();
        if let Some(repair) = &repair {
            extend_with_repair_records(&mut virtual_records, &thread_id, repair);
        }
        let (history, _) = restore_history(&virtual_records[1..], header_origin(&virtual_records))
            .unwrap_or_else(|_| {
                recovery_required = true;
                projection::recover_readable_history(
                    &virtual_records[1..],
                    header_origin(&virtual_records),
                )
            });
        restore_usage(&records)?;
        let selected_model = working_model::observe(
            &path,
            &repository,
            &thread_id,
            header_origin(&virtual_records).is_some(),
        );
        Ok(ThreadInspection {
            path,
            thread_id,
            repository,
            history_len: history.entries().len(),
            recovery_required,
            user_messages,
            working_model_selection: selected_model.selection,
            working_model_selection_invalid: selected_model.invalid,
            last_sampled_model_identity: sampled_model_projection(&virtual_records)
                .last_sampled
                .map(|context| context.model),
            subagent_origin: header_origin(&virtual_records).cloned(),
        })
    }
}
