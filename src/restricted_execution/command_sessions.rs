//! Session-owned command handles; supervised workers retain actual process ownership.
use super::backend::execution::{IncrementalOutput, OutputChunk};
use super::*;
use crate::command_activity::{
    CommandActivity, CommandActivityHandle, CommandActivityState, CommandContinuation,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, VecDeque};
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::Notify;

const RETAINED_COMMANDS: usize = 32;
const RETAINED_STREAM_BYTES: usize = 64 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Default)]
pub(crate) struct CommandSessions(Arc<Host>);

#[derive(Default)]
struct Host {
    entries: Mutex<BTreeMap<String, Arc<Command>>>,
    activity: CommandActivityHandle,
}

impl Drop for Host {
    fn drop(&mut self) {
        for command in self
            .entries
            .get_mut()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
        {
            command.stop.cancel();
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum CommandOutputStream {
    #[default]
    Stdout,
    Stderr,
}

struct Command {
    sequence: u64,
    owner: String,
    stop: TurnCancellation,
    data: Mutex<Data>,
    changed: Notify,
    activity: CommandActivityHandle,
    publication: Mutex<Option<CommandPublication>>,
}

struct CommandPublication {
    fact: CommandActivity,
    yielded: bool,
}

impl Command {
    fn publish_activity(&self, data: &Data, yielded_now: bool) {
        let mut publication = self
            .publication
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(current) = publication.as_mut() else {
            return;
        };
        current.yielded |= yielded_now;
        if !current.yielded {
            return;
        }
        let mut fact = current.fact.clone();
        fact.state = if data.quarantined {
            CommandActivityState::Unknown
        } else if data.terminal {
            CommandActivityState::Exited
        } else if data.stopping {
            CommandActivityState::Stopping
        } else {
            CommandActivityState::Running
        };
        fact.resources_reclaimed = data.terminal;
        fact.exit_code = data.snapshot.as_ref().and_then(|snapshot| {
            if data.terminal {
                execution_fact_fields(snapshot.fact).1
            } else {
                None
            }
        });
        fact.stop_reason = data
            .snapshot
            .as_ref()
            .and_then(|s| s.stop_reason.as_ref())
            .map(|reason| {
                match reason {
                    StopReason::Cancelled => "cancelled",
                    StopReason::TimedOut => "timed_out",
                    StopReason::Completed => "completed",
                    StopReason::HelperLost => "helper_lost",
                }
                .to_owned()
            });
        if data.quarantined {
            fact.stop_reason = Some("observation_unconfirmed".into());
            fact.continuation = CommandContinuation::Notify;
        }
        // publish coalesces identical facts and never carries captured output.
        self.activity.publish(fact.clone());
        current.fact = fact;
    }

    fn explicit_stop(&self) {
        self.stop.cancel();
        let mut data = self
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        data.stopping = true;
        if let Some(current) = self
            .publication
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_mut()
        {
            current.fact.continuation = CommandContinuation::Notify;
        }
        if !data.terminal {
            self.publish_activity(&data, false);
        }
    }
}

#[derive(Default)]
struct Data {
    snapshot: Option<Snapshot>,
    stdout: RetainedOutput,
    stderr: RetainedOutput,
    terminal: bool,
    stopping: bool,
    quarantined: bool,
    error: Option<Value>,
}

#[derive(Default)]
struct RetainedOutput {
    bytes: VecDeque<u8>,
    start: u64,
    end: u64,
    consumed: u64,
    read_failed: bool,
}

impl RetainedOutput {
    fn append(&mut self, chunk: OutputChunk) {
        self.read_failed |= chunk.read_failed;
        if chunk.start_offset > self.end {
            self.bytes.clear();
            self.start = chunk.start_offset;
        }
        let keep = chunk.bytes.len().min(RETAINED_STREAM_BYTES);
        let discard = self
            .bytes
            .len()
            .saturating_sub(RETAINED_STREAM_BYTES - keep);
        self.bytes.drain(..discard);
        self.bytes.extend(&chunk.bytes[chunk.bytes.len() - keep..]);
        self.end = chunk.end_offset;
        self.start = self.end - self.bytes.len() as u64;
    }

    fn unread(&self) -> bool {
        self.consumed < self.end
    }

    fn span(&self, start: u64, limit: usize, terminal: bool) -> (String, u64) {
        let index = (start - self.start) as usize;
        let count = limit.min(self.bytes.len() - index);
        let mut raw: Vec<u8> = self.bytes.range(index..index + count).copied().collect();
        if !terminal || index + count < self.bytes.len() {
            // Retain an incomplete trailing character. Actual invalid bytes
            // remain visible through the same lossy conversion as polling.
            raw.truncate(complete_utf8_prefix(&raw));
        }
        let (text, consumed) = bounded_output(&raw, !terminal || index + count < self.bytes.len());
        (text.into_owned(), start + consumed as u64)
    }

    fn take(&mut self, terminal: bool) -> Value {
        let start = self.consumed.max(self.start);
        let (text, end) = self.span(start, STREAM_BYTES, terminal);
        let dropped = gap(self.consumed, start);
        self.consumed = end;
        json!({"text":text,"start_offset":start,"end_offset":end,
            "available_end_offset":self.end,"dropped":dropped,"read_failed":self.read_failed})
    }

    fn inspect(&self, requested: Option<u64>, limit: usize, terminal: bool) -> Option<Value> {
        let mut from = requested.unwrap_or_else(|| self.end.saturating_sub(limit as u64));
        if requested.is_none() {
            // A non-consuming tail view must keep the actual end, not the
            // beginning of a larger tail window clipped by JSON escaping.
            from = from.max(self.start);
            let raw: Vec<_> = self
                .bytes
                .range((from - self.start) as usize..)
                .copied()
                .collect();
            let mut skip = 0;
            loop {
                let text = output_text(&raw[skip..], !terminal);
                let size = serde_json::to_string(&text).map_or(usize::MAX, |s| s.len());
                if size <= JSON_STREAM_BUDGET {
                    break;
                }
                skip += (size - JSON_STREAM_BUDGET)
                    .div_ceil(6)
                    .max(1)
                    .min(raw.len() - skip);
            }
            from += skip as u64;
        }
        if from > self.end {
            return None;
        }
        let retained_start = self.start.max(from);
        let (start, text, end) = match self.forward_character_boundary(retained_start, terminal) {
            Some(start) => {
                let (text, end) = self.span(start, limit, terminal);
                (start, text, end)
            }
            // The selected offset lands within an observed partial character.
            // Do not consume or invent a replacement while its tail can arrive.
            None => (retained_start, String::new(), retained_start),
        };
        Some(json!({
            "text":text, "requested_start_offset":requested,
            "start_offset":start,"end_offset":end,
            "available_start_offset":self.start,"available_end_offset":self.end,
            "dropped":requested.and_then(|offset| gap(offset,self.start)),
            "has_more":end < self.end,"read_failed":self.read_failed
        }))
    }

    fn forward_character_boundary(&self, start: u64, terminal: bool) -> Option<u64> {
        let index = (start - self.start) as usize;
        let is_continuation = |byte: u8| byte & 0xc0 == 0x80;
        let Some(byte) = self.bytes.get(index) else {
            return Some(start);
        };
        if !is_continuation(*byte) {
            return Some(start);
        }
        // If the beginning is still retained, we can distinguish a split
        // character from genuinely invalid bytes. Never guess a missing prefix.
        let Some(lead) = (index.saturating_sub(3)..index)
            .rev()
            .find(|&prior| !is_continuation(self.bytes[prior]))
        else {
            return Some(start);
        };
        let width = match self.bytes[lead] {
            0xc2..=0xdf => 2,
            0xe0..=0xef => 3,
            0xf0..=0xf4 => 4,
            _ => return Some(start),
        };
        let next = lead + width;
        if index >= next {
            return Some(start);
        }
        let bytes: Vec<_> = self
            .bytes
            .range(lead..next.min(self.bytes.len()))
            .copied()
            .collect();
        match std::str::from_utf8(&bytes) {
            Ok(_) => Some(self.start + next as u64),
            Err(error) if !terminal && error.error_len().is_none() => None,
            Err(_) => Some(start),
        }
    }
}

fn gap(start: u64, end: u64) -> Option<Value> {
    (start < end).then(|| json!({"start_offset":start,"end_offset":end}))
}

fn complete_utf8_prefix(bytes: &[u8]) -> usize {
    let mut offset = 0;
    while let Err(error) = std::str::from_utf8(&bytes[offset..]) {
        offset += error.valid_up_to();
        match error.error_len() {
            Some(length) => offset += length,
            None => return offset,
        }
    }
    bytes.len()
}

impl CommandSessions {
    #[cfg(test)]
    pub(crate) fn start_job(
        &self,
        adapter: &ExecutionAdapter,
        request: ExecutionRequest,
        options: ExecutionOptions,
        yield_time: Duration,
        owner: String,
    ) -> ManagedToolJob {
        self.start_job_with_activity(adapter, request, options, yield_time, owner, None)
    }

    pub(crate) fn blocks_idle_unload(&self) -> bool {
        self.0.activity.has_unsettled()
            || self
                .0
                .entries
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .values()
                .any(|command| {
                    let data = command
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    !data.terminal
                })
    }

    pub(crate) fn activity_handle(&self) -> CommandActivityHandle {
        self.0.activity.clone()
    }

    pub(crate) fn start_job_with_activity(
        &self,
        adapter: &ExecutionAdapter,
        request: ExecutionRequest,
        options: ExecutionOptions,
        yield_time: Duration,
        owner: String,
        activity: Option<CommandActivity>,
    ) -> ManagedToolJob {
        // Reserve only in the admitted worker, after execution-time authorization.
        // The worker must not keep the Session host alive after its owner drops it.
        let host = Arc::downgrade(&self.0);
        let adapter = adapter.clone();
        Box::new(move |cancel, mut publisher| {
            if cancel.is_cancelled() {
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            }
            let Some(host) = host.upgrade() else {
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            };
            let (id, command) = match CommandSessions(host).reserve(owner) {
                Ok(value) => value,
                Err(error) => {
                    publisher.complete(error);
                    return;
                }
            };
            if let Some(mut fact) = activity {
                fact.process_id = id.clone();
                *command
                    .publication
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner) =
                    Some(CommandPublication {
                        fact,
                        yielded: false,
                    });
            }
            if cancel.is_cancelled() || command.stop.is_cancelled() {
                command
                    .data
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .terminal = true;
                publisher.complete(failure("RestrictedExecutionSkipped", true));
                return;
            }
            let started = Instant::now();
            match adapter.start(&request) {
                Ok(mut execution) => run_session(
                    &id,
                    &command,
                    &mut execution,
                    &cancel,
                    &mut publisher,
                    options,
                    yield_time,
                    started,
                ),
                Err(error) => {
                    command
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .terminal = true;
                    command.changed.notify_waiters();
                    publish_start_error(error, &mut publisher);
                }
            }
        })
    }

    fn reserve(&self, owner: String) -> Result<(String, Arc<Command>), ToolResult> {
        let mut entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        while entries.len() >= RETAINED_COMMANDS {
            let removable = entries
                .iter()
                .filter(|(_, command)| {
                    command
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .terminal
                })
                .min_by_key(|(_, command)| command.sequence)
                .map(|(id, _)| id.clone());
            match removable {
                Some(id) => {
                    entries.remove(&id);
                }
                None => {
                    return Err(control_error(
                        "CommandSessionCapacityExceeded",
                        "Command session storage is full. Wait for or stop an active command.",
                    ));
                }
            }
        }
        let sequence = NEXT.fetch_add(1, Ordering::Relaxed);
        let id = format!("command-{}-{sequence}", std::process::id());
        let command = Arc::new(Command {
            sequence,
            owner,
            stop: TurnCancellation::new(),
            data: Mutex::new(Data::default()),
            changed: Notify::new(),
            activity: self.0.activity.clone(),
            publication: Mutex::new(None),
        });
        entries.insert(id.clone(), command.clone());
        Ok((id, command))
    }

    fn find_owned(&self, process_id: &str, owner: &str) -> Option<Arc<Command>> {
        self.0
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(process_id)
            .filter(|command| command.owner == owner)
            .cloned()
    }

    pub(crate) fn read_output(
        &self,
        process_id: &str,
        owner: &str,
        stream: CommandOutputStream,
        offset: Option<u64>,
        limit: usize,
        cancellation: &TurnCancellation,
    ) -> ToolResult {
        let Some(command) = self.find_owned(process_id, owner) else {
            return unknown_command();
        };
        if cancellation.is_cancelled() {
            return control_cancelled();
        }
        let data = command
            .data
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let output = match stream {
            CommandOutputStream::Stdout => &data.stdout,
            CommandOutputStream::Stderr => &data.stderr,
        };
        let Some(mut value) = output.inspect(offset, limit, data.terminal) else {
            return ToolResult::failure(
                json!({
                    "error":{"code":"CommandOutputOffsetUnavailable",
                        "message":"start_offset is beyond the currently retained stream end"},
                    "process_id":process_id,"stream":stream,
                    "available_start_offset":output.start,"available_end_offset":output.end
                })
                .to_string(),
            );
        };
        let snapshot = data.snapshot.as_ref();
        let (fact, exit_code, _) = snapshot.map_or(("unknown", None, false), |snapshot| {
            execution_fact_fields(snapshot.fact)
        });
        value["process_id"] = json!(process_id);
        value["stream"] = json!(stream);
        value["state"] = json!(command_state(&data));
        value["fact"] = json!(fact);
        value["exit_code"] = json!(exit_code);
        value["resources_reclaimed"] =
            json!(snapshot.is_some_and(|value| value.resources_reclaimed));
        value["reclamation_scope"] = json!(RECLAMATION_SCOPE);
        if data.quarantined {
            value["diagnostic"] = json!(QUARANTINED_DIAGNOSTIC);
        }
        // Inspecting output can succeed independently of the process's exit.
        ToolResult::success(value.to_string())
    }

    /// A terminal wait observes facts without claiming output delivery. In particular,
    /// cancelling its future before the Agent commits its result cannot eat bytes.
    pub(crate) fn wait(
        &self,
        process_id: &str,
        owner: &str,
        timeout: Duration,
        input: crate::TurnInputHandle,
        cancellation: TurnCancellation,
    ) -> impl std::future::Future<Output = ToolResult> + Send + 'static {
        let command = self.find_owned(process_id, owner);
        let id = process_id.to_owned();
        async move {
            let Some(command) = command else {
                return unknown_command();
            };
            let deadline = tokio::time::Instant::now() + timeout;
            loop {
                let changed = command.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                let input_generation = input.activity();
                if cancellation.is_cancelled() {
                    return control_cancelled();
                }
                {
                    let data = command
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if data.terminal {
                        return wait_response(&id, &data, "completed");
                    }
                    if input.has_pending_input() {
                        return wait_response(&id, &data, "user_input");
                    }
                    if data.error.is_some() {
                        return wait_response(&id, &data, "observation_unconfirmed");
                    }
                    if tokio::time::Instant::now() >= deadline {
                        return wait_response(&id, &data, "wait_timeout");
                    }
                }
                tokio::select! { biased;
                    () = cancellation.cancelled() => return control_cancelled(),
                    () = input.changed(input_generation) => {},
                    () = &mut changed => {},
                    () = tokio::time::sleep_until(deadline) => {},
                }
            }
        }
    }

    pub(crate) fn control(
        &self,
        process_id: &str,
        owner: &str,
        stop: bool,
        yield_time: Duration,
        cancellation: TurnCancellation,
    ) -> impl std::future::Future<Output = ToolResult> + Send + 'static {
        let command = self.find_owned(process_id, owner);
        let id = process_id.to_owned();
        async move {
            let Some(command) = command else {
                return unknown_command();
            };
            if cancellation.is_cancelled() {
                return control_cancelled();
            }
            if stop {
                command.explicit_stop();
            }
            let deadline = tokio::time::Instant::now() + yield_time;
            loop {
                let changed = command.changed.notified();
                tokio::pin!(changed);
                changed.as_mut().enable();
                {
                    let mut data = command
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if data.terminal
                        || data.quarantined
                        || data.stdout.unread()
                        || data.stderr.unread()
                        || tokio::time::Instant::now() >= deadline
                    {
                        // No await follows consumption: cancelling the observer
                        // cannot consume a chunk without returning its result.
                        return response(&id, &mut data);
                    }
                }
                tokio::select! { biased;
                    ()=cancellation.cancelled()=>return control_cancelled(),
                    ()=tokio::time::sleep_until(deadline)=>{},
                    ()=&mut changed=>{},
                }
            }
        }
    }
}

fn control_error(code: &str, message: &str) -> ToolResult {
    ToolResult::failure(json!({"error":{"code":code,"message":message}}).to_string())
}

fn unknown_command() -> ToolResult {
    control_error(
        "UnknownCommandSession",
        "No command with this identity belongs to the current session.",
    )
}

fn control_cancelled() -> ToolResult {
    control_error(
        "CommandObservationCancelled",
        "Command observation was cancelled; the command was not stopped by this observation.",
    )
}

const QUARANTINED_DIAGNOSTIC: &str = "Observation stopped after repeated failures. Execution capacity remains quarantined; resource reclamation and current process state are unconfirmed. This command no longer has an observation worker; further poll or wait cannot confirm its termination.";

fn command_state(data: &Data) -> &'static str {
    if data.quarantined {
        "unknown"
    } else if data.terminal {
        "exited"
    } else if data.stopping {
        "stopping"
    } else if data.snapshot.as_ref().is_some_and(|snapshot| {
        matches!(
            snapshot.fact,
            ExecutionFact::Unknown {
                started_observed: false
            }
        )
    }) {
        "starting"
    } else {
        "running"
    }
}

fn wait_response(id: &str, data: &Data, reason: &str) -> ToolResult {
    let mut value = data
        .snapshot
        .as_ref()
        .map(outcome_value)
        .unwrap_or_else(|| {
            json!({"fact":"unknown","exit_code":null,
            "resources_reclaimed":false,"reclamation_scope":RECLAMATION_SCOPE})
        });
    value["process_id"] = json!(id);
    // Completed here can mean the observer has ended in quarantine, not
    // successful process completion. The independent state and reclamation
    // facts must remain unknown/false and the result is always an error.
    value["status"] = json!(if data.terminal || data.quarantined {
        "completed"
    } else {
        "running"
    });
    value["state"] = json!(command_state(data));
    value["reason"] = json!(reason);
    // Do not inherit the backend head-capture text: a wait is a non-consuming
    // inspection of retained bytes, never an incremental poll.
    value["stdout"] = json!("");
    value["stderr"] = json!("");
    value["output_pending"] = json!(data.stdout.unread() || data.stderr.unread());
    if data.terminal {
        for (name, output) in [("stdout", &data.stdout), ("stderr", &data.stderr)] {
            let mut chunk = output
                .inspect(None, STREAM_BYTES, true)
                .expect("tail is retained");
            value[name] = chunk["text"].clone();
            chunk.as_object_mut().unwrap().remove("text");
            value[format!("{name}_chunk")] = chunk;
        }
        value["output_mode"] = json!("retained_tail");
    }
    if let Some(error) = &data.error {
        value["error"] = error.clone();
    }
    if data.quarantined {
        value["diagnostic"] = json!(QUARANTINED_DIAGNOSTIC);
        value["resources_reclaimed"] = json!(false);
    }
    if data.error.is_some()
        || data.terminal && data.snapshot.as_ref().is_none_or(|s| !outcome_success(s))
    {
        ToolResult::failure(value.to_string())
    } else {
        ToolResult::success(value.to_string())
    }
}

fn response(id: &str, data: &mut Data) -> ToolResult {
    let mut value = data
        .snapshot
        .as_ref()
        .map(outcome_value)
        .unwrap_or_else(|| json!({"fact":"unknown","exit_code":null,"resources_reclaimed":false,"reclamation_scope":RECLAMATION_SCOPE}));
    value["process_id"] = json!(id);
    // Completed here can mean the observer has ended in quarantine, not
    // successful process completion. The independent state and reclamation
    // facts must remain unknown/false and the result is always an error.
    value["status"] = json!(if data.terminal || data.quarantined {
        "completed"
    } else {
        "running"
    });
    value["state"] = json!(command_state(data));
    let mut stdout = data.stdout.take(data.terminal);
    let mut stderr = data.stderr.take(data.terminal);
    value["stdout"] = stdout["text"].clone();
    value["stderr"] = stderr["text"].clone();
    stdout.as_object_mut().unwrap().remove("text");
    stderr.as_object_mut().unwrap().remove("text");
    value["stdout_truncated"] = json!(stdout["dropped"].is_object());
    value["stderr_truncated"] = json!(stderr["dropped"].is_object());
    if let Some(snapshot) = &data.snapshot {
        // The legacy head capture may be truncated while incremental output is
        // still complete. Describe this observation's gaps, not that old head.
        let mut observed = snapshot.clone();
        observed.stdout.truncated = stdout["dropped"].is_object();
        observed.stderr.truncated = stderr["dropped"].is_object();
        value["diagnostic"] = json!(outcome_diagnostic(&observed));
    }
    value["stdout_chunk"] = stdout;
    value["stderr_chunk"] = stderr;
    value["output_pending"] = json!(data.stdout.unread() || data.stderr.unread());
    if let Some(error) = &data.error {
        value["error"] = error.clone();
    }
    if data.quarantined {
        value["diagnostic"] = json!(QUARANTINED_DIAGNOSTIC);
        value["resources_reclaimed"] = json!(false);
    }
    let failed = data.error.is_some()
        || data.terminal && data.snapshot.as_ref().is_none_or(|s| !outcome_success(s));
    if failed {
        ToolResult::failure(value.to_string())
    } else {
        ToolResult::success(value.to_string())
    }
}

trait SessionProcess: OwnedProcess {
    fn take_output(&mut self) -> IncrementalOutput;
}
impl SessionProcess for Execution {
    fn take_output(&mut self) -> IncrementalOutput {
        Execution::take_output(self, STREAM_BYTES)
    }
}

fn run_session(
    id: &str,
    command: &Command,
    process: &mut impl SessionProcess,
    cancellation: &TurnCancellation,
    publisher: &mut ToolResultPublisher,
    options: ExecutionOptions,
    yield_time: Duration,
    started: Instant,
) {
    let mut stopping = None;
    let mut stop_delivered = false;
    let mut published = false;
    let mut continued = false;
    let mut observation_errors = 0;
    loop {
        if stopping.is_none() {
            if cancellation.is_cancelled() || command.stop.is_cancelled() {
                stopping = Some(false);
            } else if started.elapsed() >= options.execution_timeout {
                stopping = Some(true);
            }
        }
        if let Some(timed_out) = stopping
            && !stop_delivered
        {
            stop_delivered = process.stop(timed_out).is_ok();
        }
        if stopping.is_some() {
            command
                .data
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .stopping = true;
        }
        match process.observe(POLL) {
            Ok(snapshot) => {
                observation_errors = 0;
                let terminal = snapshot.resources_reclaimed;
                let mut data = command
                    .data
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                data.stopping |= snapshot.stop_reason.is_some() && !terminal;
                loop {
                    let output = process.take_output();
                    let pending = output.stdout.end_offset < output.stdout.available_end_offset
                        || output.stderr.end_offset < output.stderr.available_end_offset;
                    data.stdout.append(output.stdout);
                    data.stderr.append(output.stderr);
                    if !terminal || !pending {
                        break;
                    }
                }
                let started_observed = matches!(
                    snapshot.fact,
                    ExecutionFact::Unknown {
                        started_observed: true
                    } | ExecutionFact::RootExited(_)
                );
                data.snapshot = Some(snapshot);
                data.error = None;
                data.terminal = terminal;
                let observation_due = started.elapsed() >= yield_time;
                if !continued && !terminal && !data.stopping && started_observed && observation_due
                {
                    // The host already holds the exact command identity; release
                    // ordinary admission before exposing a successful continuation.
                    publisher.release_command_admission();
                    continued = true;
                }
                command.publish_activity(&data, continued);
                if !published && (terminal || observation_due) {
                    let result = response(id, &mut data);
                    if terminal {
                        publisher.complete(result);
                    } else {
                        publisher.publish(result);
                    }
                    published = true;
                }
                drop(data);
                command.changed.notify_waiters();
                if terminal {
                    return;
                }
            }
            Err(_) => {
                observation_errors += 1;
                if observation_errors >= OBSERVATION_STOP_AFTER {
                    stopping.get_or_insert(false);
                }
                if observation_errors >= OBSERVATION_RETRY_LIMIT {
                    let mut data = command
                        .data
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    data.stopping = true;
                    data.quarantined = true;
                    data.error = Some(json!({"code":"RestrictedExecutionObservationUnconfirmed",
                        "message":QUARANTINED_DIAGNOSTIC}));
                    command.publish_activity(&data, continued);
                    if !published {
                        publisher.publish(response(id, &mut data));
                    }
                    publisher.quarantine();
                    drop(data);
                    command.changed.notify_waiters();
                    return;
                }
                std::thread::sleep(POLL * observation_errors as u32);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn completed_snapshot(code: i32) -> Snapshot {
        Snapshot {
            fact: ExecutionFact::RootExited(code),
            stop_reason: Some(StopReason::Completed),
            resources_reclaimed: true,
            stdout: Default::default(),
            stderr: Default::default(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn command_wait_m0_fourteen_empty_polls_versus_one_terminal_wait() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let mut empty = 0;
        for _ in 0..14 {
            let result = sessions
                .control(
                    &id,
                    "owner",
                    false,
                    Duration::from_secs(1),
                    TurnCancellation::new(),
                )
                .await;
            let value: Value = serde_json::from_str(result.content()).unwrap();
            assert_eq!(value["state"], "running");
            assert_eq!(value["stdout"], "");
            assert_eq!(value["stderr"], "");
            empty += 1;
        }
        let waiting = sessions.wait(
            &id,
            "owner",
            Duration::from_secs(30),
            crate::TurnInputHandle::default(),
            TurnCancellation::new(),
        );
        tokio::pin!(waiting);
        for _ in 0..14 {
            assert!(futures::poll!(&mut waiting).is_pending());
            tokio::time::advance(Duration::from_secs(1)).await;
            // Even nonterminal bytes and host observation signals do not end a final wait.
            command.changed.notify_waiters();
        }
        {
            let mut data = command.data.lock().unwrap();
            data.snapshot = Some(completed_snapshot(0));
            data.terminal = true;
        }
        command.changed.notify_waiters();
        let result = waiting.await;
        let value: Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(empty, 14);
        assert_eq!(value["reason"], "completed");
        assert_eq!(value["resources_reclaimed"], true);
        println!(
            "M0: legacy empty tool results=14; terminal wait intermediate results=0; terminal result=1 (host-level, not model request count)"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn command_wait_ignores_output_and_root_exit_until_reclaimed_then_keeps_cursor() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        {
            let mut data = command.data.lock().unwrap();
            let bytes = vec![b'x'; STREAM_BYTES + 25];
            data.stderr.append(OutputChunk {
                bytes,
                end_offset: (STREAM_BYTES + 25) as u64,
                ..Default::default()
            });
            let mut snapshot = completed_snapshot(7);
            snapshot.resources_reclaimed = false;
            data.snapshot = Some(snapshot);
        }
        let waiting = sessions.wait(
            &id,
            "owner",
            Duration::from_secs(30),
            crate::TurnInputHandle::default(),
            TurnCancellation::new(),
        );
        tokio::pin!(waiting);
        assert!(futures::poll!(&mut waiting).is_pending());
        tokio::time::advance(Duration::from_secs(14)).await;
        command.changed.notify_waiters();
        assert!(futures::poll!(&mut waiting).is_pending());
        {
            let mut data = command.data.lock().unwrap();
            data.snapshot = Some(completed_snapshot(7));
            data.terminal = true;
        }
        command.changed.notify_waiters();
        let output = waiting.await;
        assert!(output.is_error());
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["reason"], "completed");
        assert_eq!(value["exit_code"], 7);
        assert_eq!(
            value["stderr"].as_str().unwrap().len(),
            JSON_STREAM_BUDGET - 2
        );
        let retained_end = (STREAM_BYTES + 25) as u64;
        let returned_bytes = value["stderr"].as_str().unwrap().len() as u64;
        assert_eq!(value["stderr_chunk"]["end_offset"], retained_end);
        assert_eq!(
            value["stderr_chunk"]["start_offset"],
            retained_end - returned_bytes
        );
        assert_eq!(value["stderr_chunk"]["has_more"], false);
        assert_eq!(command.data.lock().unwrap().stderr.consumed, 0);
        let output = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["stderr_chunk"]["start_offset"], 0);
    }

    #[tokio::test(start_paused = true)]
    async fn command_wait_live_cancel_and_uncommitted_result_keep_final_output() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let cancellation = TurnCancellation::new();
        let waiting = sessions.wait(
            &id,
            "owner",
            Duration::from_secs(30),
            crate::TurnInputHandle::default(),
            cancellation.clone(),
        );
        tokio::pin!(waiting);
        assert!(futures::poll!(&mut waiting).is_pending());
        cancellation.cancel();
        assert!(
            waiting
                .await
                .content()
                .contains("CommandObservationCancelled")
        );
        assert!(!command.stop.is_cancelled());
        {
            let mut data = command.data.lock().unwrap();
            data.stderr.append(OutputChunk {
                bytes: b"late final".to_vec(),
                end_offset: 10,
                ..Default::default()
            });
            data.snapshot = Some(completed_snapshot(0));
            data.terminal = true;
        }
        command.changed.notify_waiters();
        // A completed future is still not a durable Agent output. Discarding
        // that result must leave all retained bytes available to the real owner.
        let uncommitted = sessions
            .wait(
                &id,
                "owner",
                Duration::from_secs(30),
                crate::TurnInputHandle::default(),
                TurnCancellation::new(),
            )
            .await;
        drop(uncommitted);
        assert_eq!(command.data.lock().unwrap().stderr.consumed, 0);
        let read = sessions.read_output(
            &id,
            "owner",
            CommandOutputStream::Stderr,
            Some(0),
            STREAM_BYTES,
            &TurnCancellation::new(),
        );
        assert!(read.content().contains("late final"));
    }

    #[tokio::test(start_paused = true)]
    async fn command_wait_timeout_fault_and_cancel_never_consume_or_stop() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        command.data.lock().unwrap().stdout.append(OutputChunk {
            bytes: b"kept".to_vec(),
            end_offset: 4,
            ..Default::default()
        });
        let output = sessions
            .wait(
                &id,
                "owner",
                Duration::from_millis(10),
                crate::TurnInputHandle::default(),
                TurnCancellation::new(),
            )
            .await;
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["reason"], "wait_timeout");
        assert_eq!(value["stdout"], "");
        assert_eq!(value["state"], "running");
        command.data.lock().unwrap().error =
            Some(json!({"code":"RestrictedExecutionObservationUnconfirmed"}));
        let output = sessions
            .wait(
                &id,
                "owner",
                Duration::from_secs(30),
                crate::TurnInputHandle::default(),
                TurnCancellation::new(),
            )
            .await;
        assert!(output.is_error());
        assert!(output.content().contains("observation_unconfirmed"));
        let cancel = TurnCancellation::new();
        cancel.cancel();
        let output = sessions
            .wait(
                &id,
                "owner",
                Duration::from_secs(30),
                crate::TurnInputHandle::default(),
                cancel,
            )
            .await;
        assert!(output.content().contains("CommandObservationCancelled"));
        let output = sessions
            .wait(
                &id,
                "other",
                Duration::ZERO,
                crate::TurnInputHandle::default(),
                TurnCancellation::new(),
            )
            .await;
        assert!(output.content().contains("UnknownCommandSession"));
        assert_eq!(command.data.lock().unwrap().stdout.consumed, 0);
        assert!(!command.stop.is_cancelled());
    }

    fn activity_seed() -> CommandActivity {
        CommandActivity {
            thread_id: "thread".into(),
            session_id: "session".into(),
            origin_turn: 1,
            origin_step: 1,
            origin_call: 1,
            process_id: "seed".into(),
            state: CommandActivityState::Running,
            exit_code: None,
            stop_reason: None,
            resources_reclaimed: false,
            continuation: CommandContinuation::Resume,
        }
    }

    #[test]
    fn quarantined_yielded_activity_reports_unknown_not_stopping_or_exited() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let mut fact = activity_seed();
        fact.process_id = id;
        *command.publication.lock().unwrap() = Some(CommandPublication {
            fact,
            yielded: false,
        });
        let handle = sessions.activity_handle();
        let mut data = command.data.lock().unwrap();
        command.publish_activity(&data, true);
        data.stopping = true;
        data.quarantined = true;
        command.publish_activity(&data, false);
        let facts = handle.snapshot("thread", "session");
        assert_eq!(facts.len(), 1);
        assert_eq!(facts[0].state, CommandActivityState::Unknown);
        assert_eq!(facts[0].continuation, CommandContinuation::Notify);
        assert_eq!(
            facts[0].stop_reason.as_deref(),
            Some("observation_unconfirmed")
        );
        assert!(!facts[0].resources_reclaimed);
        assert!(!facts[0].is_terminal());
    }

    #[test]
    fn command_wait_activity_only_after_yield_and_reclaimed_terminal() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let mut fact = activity_seed();
        fact.process_id = id.clone();
        *command.publication.lock().unwrap() = Some(CommandPublication {
            fact,
            yielded: false,
        });
        let handle = sessions.activity_handle();
        command.publish_activity(&command.data.lock().unwrap(), false);
        assert_eq!(
            handle.activity(),
            0,
            "never-yielded short commands have no notices"
        );
        command.publish_activity(&command.data.lock().unwrap(), true);
        assert_eq!(handle.activity(), 1);
        command.publish_activity(&command.data.lock().unwrap(), false);
        assert_eq!(
            handle.activity(),
            1,
            "observation ticks do not generate duplicate facts"
        );
        command.explicit_stop();
        let facts = handle.snapshot("thread", "session");
        assert_eq!(facts[0].state, CommandActivityState::Stopping);
        assert_eq!(facts[0].continuation, CommandContinuation::Notify);
        {
            let mut data = command.data.lock().unwrap();
            let mut root_only = completed_snapshot(7);
            root_only.resources_reclaimed = false;
            data.snapshot = Some(root_only);
            command.publish_activity(&data, false);
        }
        assert!(handle.snapshot("thread", "session")[0].exit_code.is_none());
        {
            let mut data = command.data.lock().unwrap();
            data.snapshot = Some(completed_snapshot(7));
            data.terminal = true;
            command.publish_activity(&data, false);
        }
        let final_fact = handle.snapshot("thread", "session").pop().unwrap();
        assert_eq!(final_fact.state, CommandActivityState::Exited);
        assert_eq!(final_fact.exit_code, Some(7));
        assert!(final_fact.resources_reclaimed);
        assert_eq!(final_fact.continuation, CommandContinuation::Notify);
        assert!(handle.snapshot("other", "session").is_empty());
    }

    #[cfg(target_os = "macos")]
    #[tokio::test]
    async fn command_wait_real_process_final_stderr_is_visible_without_polling() {
        let sessions = CommandSessions::default();
        let request = ExecutionRequest {
            argv: vec![
                "/bin/sh".into(),
                "-c".into(),
                "sleep 0.15; printf final-stderr >&2; exit 7".into(),
            ],
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            environment: Environment::Explicit(vec!["PATH=/usr/bin:/bin".into()]),
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Allow,
        };
        let job = sessions.start_job(
            &ExecutionAdapter::unrestricted(),
            request,
            ExecutionOptions::default(),
            Duration::from_millis(1),
            "owner".into(),
        );
        let runtime = crate::ToolExecutionRuntime::new(1);
        let mut executor = Managed(Some(job));
        let first = runtime
            .start(
                &mut executor,
                "owner",
                "run_command",
                "{}",
                crate::ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap()
            .await
            .unwrap();
        let first: Value = serde_json::from_str(first.content()).unwrap();
        assert_eq!(first["state"], "running");
        let id = first["process_id"].as_str().unwrap();
        let result = sessions
            .wait(
                id,
                "owner",
                Duration::from_secs(5),
                crate::TurnInputHandle::default(),
                TurnCancellation::new(),
            )
            .await;
        let value: Value = serde_json::from_str(result.content()).unwrap();
        assert!(result.is_error());
        assert_eq!(value["reason"], "completed");
        assert_eq!(value["resources_reclaimed"], true);
        assert_eq!(value["stderr"], "final-stderr");
        assert_eq!(value["exit_code"], 7);
        let peek = sessions.read_output(
            id,
            "owner",
            CommandOutputStream::Stderr,
            Some(0),
            STREAM_BYTES,
            &TurnCancellation::new(),
        );
        assert!(peek.content().contains("final-stderr"));
        assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
    }

    #[cfg(windows)]
    #[test]
    fn unrestricted_native_child() {
        if std::env::var_os("CLEW_FULL_SESSION_CHILD").is_none() {
            return;
        }
        println!("full-session-running");
        loop {
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn unrestricted_session_continues_and_stops_under_same_worker_owner() {
        use crate::{ToolConcurrency, ToolExecutionRuntime};
        let sessions = CommandSessions::default();
        let request = ExecutionRequest {
            argv: vec![
                std::env::current_exe()
                    .unwrap()
                    .to_string_lossy()
                    .into_owned(),
                "--exact".into(),
                "restricted_execution::command_sessions::tests::unrestricted_native_child".into(),
                "--nocapture".into(),
            ],
            cwd: std::env::temp_dir().to_string_lossy().into_owned(),
            environment: Environment::Explicit(vec!["CLEW_FULL_SESSION_CHILD=1".into()]),
            filesystem: FileSystemPolicy::default(),
            network: NetworkMode::Allow,
        };
        let job = sessions.start_job(
            &ExecutionAdapter::unrestricted(),
            request,
            ExecutionOptions::default(),
            Duration::from_millis(20),
            "owner".into(),
        );
        let runtime = ToolExecutionRuntime::new(1);
        let mut executor = Managed(Some(job));
        let receiver = runtime
            .start(
                &mut executor,
                "thread",
                "fixture",
                "{}",
                ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap();
        let first = tokio::time::timeout(Duration::from_secs(5), receiver)
            .await
            .unwrap()
            .unwrap();
        let value: Value = serde_json::from_str(first.content()).unwrap();
        assert_eq!(value["state"], "running");
        assert_eq!(runtime.snapshot().running, 1);
        assert!(!runtime.has_exclusive_work());
        assert_eq!(runtime.snapshot().admitted, 0);
        let id = value["process_id"].as_str().unwrap();
        let stopped = sessions
            .control(
                id,
                "owner",
                true,
                Duration::from_secs(2),
                TurnCancellation::new(),
            )
            .await;
        let value: Value = serde_json::from_str(stopped.content()).unwrap();
        assert_eq!(value["state"], "exited");
        assert_eq!(value["resources_reclaimed"], true);
        assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
        assert_eq!(runtime.snapshot().running, 0);
        assert!(!runtime.has_exclusive_work());
    }

    #[test]
    fn incremental_delivery_leaves_retained_bytes_available_for_inspection() {
        let mut output = RetainedOutput::default();
        output.append(OutputChunk {
            bytes: b"first and last".to_vec(),
            end_offset: 14,
            available_end_offset: 14,
            ..Default::default()
        });
        assert_eq!(output.take(true)["text"], "first and last");
        assert!(
            !output.unread(),
            "already delivered bytes must not occupy unread status"
        );
        assert_eq!(
            output.bytes.iter().copied().collect::<Vec<_>>(),
            b"first and last",
            "the existing output buffer must retain delivered bytes for the owner to revisit"
        );
        let second = output.take(true);
        assert_eq!(second["start_offset"], 14);
        assert_eq!(second["text"], "");
    }

    #[test]
    fn output_keeps_utf8_tail_and_reports_bounded_buffer_gaps() {
        let mut output = RetainedOutput::default();
        output.append(OutputChunk {
            bytes: vec![0xe4, 0xb8],
            end_offset: 2,
            available_end_offset: 2,
            ..Default::default()
        });
        assert_eq!(output.take(false)["text"], "");
        output.append(OutputChunk {
            bytes: vec![0xad],
            start_offset: 2,
            end_offset: 3,
            available_end_offset: 3,
            ..Default::default()
        });
        assert_eq!(output.take(false)["text"], "中");
        output.append(OutputChunk {
            bytes: vec![b'x'; RETAINED_STREAM_BYTES + 5],
            start_offset: 3,
            end_offset: 3 + (RETAINED_STREAM_BYTES + 5) as u64,
            ..Default::default()
        });
        let chunk = output.take(false);
        assert_eq!(chunk["dropped"], json!({"start_offset":3,"end_offset":8}));
        assert_eq!(
            chunk["text"].as_str().unwrap().len(),
            JSON_STREAM_BUDGET - 2
        );
    }

    #[test]
    fn absolute_and_tail_views_preserve_utf8_and_never_change_the_poll_cursor() {
        let mut output = RetainedOutput::default();
        let bytes = "a中🙂z".as_bytes();
        output.append(OutputChunk {
            bytes: bytes.to_vec(),
            end_offset: bytes.len() as u64,
            ..Default::default()
        });
        let inside_emoji = output.inspect(None, 4, true).unwrap();
        assert_eq!(inside_emoji["text"], "z");
        assert_eq!(inside_emoji["start_offset"], 8);
        assert_eq!(inside_emoji["end_offset"], 9);
        let inside_cjk = output.inspect(Some(2), 4, true).unwrap();
        assert_eq!(inside_cjk["requested_start_offset"], 2);
        assert_eq!(inside_cjk["start_offset"], 4);
        assert_eq!(inside_cjk["end_offset"], 8);
        assert_eq!(inside_cjk["text"], "🙂");
        assert_eq!(inside_cjk["has_more"], true);
        let incremental = output.take(true);
        assert_eq!(incremental["text"], "a中🙂z");
        assert_eq!(incremental["start_offset"], 0);
        assert_eq!(incremental["end_offset"], 9);
        assert_eq!(output.inspect(Some(2), 4, true).unwrap(), inside_cjk);
        assert!(!output.unread());
    }

    #[test]
    fn inspect_keeps_a_live_partial_character_distinct_from_real_invalid_bytes() {
        let mut output = RetainedOutput::default();
        output.append(OutputChunk {
            bytes: vec![0xe4, 0xb8],
            end_offset: 2,
            ..Default::default()
        });
        let before = output.inspect(Some(1), 4, false).unwrap();
        assert_eq!(before["text"], "");
        assert_eq!(before["start_offset"], 1);
        assert_eq!(before["end_offset"], 1);
        assert_eq!(before["has_more"], true);
        assert_eq!(output.take(false)["end_offset"], 0);
        output.append(OutputChunk {
            bytes: vec![0xad, 0xff, b'z'],
            start_offset: 2,
            end_offset: 5,
            ..Default::default()
        });
        let after = output.inspect(Some(1), 4, true).unwrap();
        assert_eq!(after["text"], "�z");
        assert_eq!(after["start_offset"], 3);
        assert_eq!(after["end_offset"], 5);
        assert_eq!(output.take(true)["text"], "中�z");
    }

    #[tokio::test]
    async fn inspection_keeps_owner_gap_cursor_and_exit_facts_separate() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("thread/session".into()).unwrap();
        let cancellation = TurnCancellation::new();
        {
            let mut data = command.data.lock().unwrap();
            let size = (RETAINED_STREAM_BYTES + 9) as u64;
            data.stdout.append(OutputChunk {
                bytes: vec![b'x'; size as usize],
                end_offset: size,
                ..Default::default()
            });
            data.stderr.append(OutputChunk {
                bytes: b"actual stderr".to_vec(),
                end_offset: 13,
                ..Default::default()
            });
            data.snapshot = Some(Snapshot {
                fact: ExecutionFact::RootExited(7),
                stop_reason: Some(StopReason::Completed),
                resources_reclaimed: true,
                stdout: Default::default(),
                stderr: Default::default(),
            });
            data.terminal = true;
        }
        let read =
            |owner, stream, at| sessions.read_output(&id, owner, stream, at, 4, &cancellation);
        let first = read("thread/session", CommandOutputStream::Stdout, Some(0));
        assert!(
            !first.is_error(),
            "a successful view is independent of exit code"
        );
        let first: Value = serde_json::from_str(first.content()).unwrap();
        assert_eq!(first["state"], "exited");
        assert_eq!(first["exit_code"], 7);
        assert_eq!(first["resources_reclaimed"], true);
        assert_eq!(first["dropped"], json!({"start_offset":0,"end_offset":9}));
        assert_eq!(first["available_start_offset"], 9);
        assert_eq!(first["start_offset"], 9);
        assert_eq!(first["end_offset"], 13);
        let tail: Value = serde_json::from_str(
            read("thread/session", CommandOutputStream::Stderr, None).content(),
        )
        .unwrap();
        assert_eq!(tail["text"], "derr");
        assert_eq!(tail["stream"], "stderr");
        assert_eq!(tail["available_end_offset"], 13);
        let unavailable = read("thread/session", CommandOutputStream::Stderr, Some(14));
        assert!(unavailable.is_error());
        assert!(
            unavailable
                .content()
                .contains("CommandOutputOffsetUnavailable")
        );
        let foreign = read("thread/other-session", CommandOutputStream::Stderr, None);
        assert!(foreign.is_error());
        assert!(foreign.content().contains("UnknownCommandSession"));
        assert!(!foreign.content().contains("derr"));
        assert!(!command.stop.is_cancelled());
        let poll = sessions
            .control(
                &id,
                "thread/session",
                false,
                Duration::ZERO,
                cancellation.clone(),
            )
            .await;
        assert!(
            poll.is_error(),
            "original process failure remains visible to polling"
        );
        let poll: Value = serde_json::from_str(poll.content()).unwrap();
        assert_eq!(poll["stdout_chunk"]["dropped"], first["dropped"]);
        assert_eq!(poll["stdout_chunk"]["start_offset"], 9);
        assert_eq!(poll["stderr_chunk"]["start_offset"], 0);
        assert_eq!(poll["stderr"], "actual stderr");
    }

    #[tokio::test]
    async fn owner_mismatch_and_cancelled_poll_do_not_consume_or_stop_command() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let wrong = sessions
            .control(&id, "other", true, Duration::ZERO, TurnCancellation::new())
            .await;
        assert!(wrong.content().contains("UnknownCommandSession"));
        assert!(!command.stop.is_cancelled());
        command.data.lock().unwrap().stdout.append(OutputChunk {
            bytes: b"kept".to_vec(),
            end_offset: 4,
            available_end_offset: 4,
            ..Default::default()
        });
        let cancel = TurnCancellation::new();
        cancel.cancel();
        assert!(
            sessions
                .control(&id, "owner", false, Duration::ZERO, cancel)
                .await
                .is_error()
        );
        assert!(!command.stop.is_cancelled());
        let result = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let value: Value = serde_json::from_str(result.content()).unwrap();
        assert_eq!(value["stdout"], "kept");
        let clone = sessions.clone();
        drop(sessions);
        assert!(!command.stop.is_cancelled());
        drop(clone);
        assert!(command.stop.is_cancelled());
    }

    #[test]
    fn terminal_unread_output_is_evicted_oldest_first_without_pinning_idle() {
        let sessions = CommandSessions::default();
        let mut ids = Vec::new();
        for _ in 0..RETAINED_COMMANDS {
            let (id, command) = sessions.reserve("owner".into()).unwrap();
            ids.push(id);
            let mut data = command.data.lock().unwrap();
            data.terminal = true;
            data.stdout.append(OutputChunk {
                bytes: vec![b'x'],
                end_offset: 1,
                available_end_offset: 1,
                ..Default::default()
            });
        }
        assert!(!sessions.blocks_idle_unload());
        // 32 unread terminal records: the 33rd command succeeds, and only the
        // chronologically oldest identity disappears (not lexical command-10).
        sessions.reserve("owner".into()).unwrap();
        assert!(sessions.find_owned(&ids[0], "owner").is_none());
        assert!(sessions.find_owned(&ids[1], "owner").is_some());
        assert_eq!(sessions.0.entries.lock().unwrap().len(), RETAINED_COMMANDS);
        assert!(sessions.blocks_idle_unload());
    }

    #[test]
    fn active_commands_and_unconfirmed_cleanup_are_never_evicted() {
        let sessions = CommandSessions::default();
        for _ in 0..RETAINED_COMMANDS {
            sessions.reserve("owner".into()).unwrap();
        }
        assert!(sessions.reserve("owner".into()).is_err());
        assert!(sessions.blocks_idle_unload());
    }

    #[test]
    fn poisoned_host_lock_does_not_panic_during_drop() {
        let sessions = CommandSessions::default();
        let (_, command) = sessions.reserve("owner".into()).unwrap();
        let host = sessions.0.clone();
        assert!(
            std::thread::spawn(move || {
                let _guard = host.entries.lock().unwrap();
                panic!("fixture poison");
            })
            .join()
            .is_err()
        );
        drop(sessions);
        assert!(command.stop.is_cancelled());
    }

    struct FakeProcess {
        started: Option<Arc<AtomicBool>>,
        stopped: bool,
        output_taken: bool,
        observation_failure: bool,
    }
    impl OwnedProcess for FakeProcess {
        fn observe(&mut self, _: Duration) -> io::Result<Snapshot> {
            if self.observation_failure {
                self.observation_failure = false;
                return Err(io::Error::other("fixture observer loss"));
            }
            std::thread::sleep(Duration::from_millis(1));
            Ok(Snapshot {
                fact: ExecutionFact::Unknown {
                    started_observed: self
                        .started
                        .as_ref()
                        .is_none_or(|started| started.load(Ordering::Acquire)),
                },
                stop_reason: self.stopped.then_some(StopReason::Cancelled),
                resources_reclaimed: self.stopped,
                stdout: Default::default(),
                stderr: Default::default(),
            })
        }
        fn stop(&mut self, _: bool) -> io::Result<()> {
            self.stopped = true;
            Ok(())
        }
    }
    impl SessionProcess for FakeProcess {
        fn take_output(&mut self) -> IncrementalOutput {
            let stdout = if self.output_taken {
                OutputChunk {
                    start_offset: 5,
                    end_offset: 5,
                    available_end_offset: 5,
                    ..Default::default()
                }
            } else {
                self.output_taken = true;
                OutputChunk {
                    bytes: b"first".to_vec(),
                    end_offset: 5,
                    available_end_offset: 5,
                    ..Default::default()
                }
            };
            IncrementalOutput {
                stdout,
                stderr: Default::default(),
            }
        }
    }
    struct Managed(Option<ManagedToolJob>);
    impl crate::ToolExecutor for Managed {
        fn prepare(&mut self, _: &str, _: &str) -> crate::ToolJob {
            panic!("managed only")
        }
        fn prepare_managed(
            &mut self,
            _: &str,
            _: &str,
            _: Option<&crate::ToolCallContext<'_>>,
        ) -> Option<ManagedToolJob> {
            self.0.take()
        }
    }

    #[tokio::test]
    async fn yielded_command_releases_tool_admission_but_stop_and_last_host_drop_still_reach_worker()
     {
        for stop_mode in ["stop", "drop", "cancel", "timeout"] {
            let sessions = CommandSessions::default();
            let (id, command) = sessions.reserve("owner".into()).unwrap();
            let job_id = id.clone();
            let job_command = command.clone();
            let cancel = TurnCancellation::new();
            let launch_cancel = cancel.clone();
            let mut executor = Managed(Some(Box::new(move |cancel, mut publisher| {
                let mut fake = FakeProcess {
                    started: None,
                    stopped: false,
                    output_taken: false,
                    observation_failure: false,
                };
                run_session(
                    &job_id,
                    &job_command,
                    &mut fake,
                    &cancel,
                    &mut publisher,
                    ExecutionOptions {
                        execution_timeout: if stop_mode == "timeout" {
                            Duration::from_millis(20)
                        } else {
                            Duration::from_secs(30)
                        },
                        ..ExecutionOptions::default()
                    },
                    Duration::ZERO,
                    Instant::now(),
                );
            })));
            let runtime = crate::ToolExecutionRuntime::new(1);
            let receiver = runtime
                .start(
                    &mut executor,
                    "owner",
                    "run_command",
                    "{}",
                    crate::ToolConcurrency::Exclusive,
                    launch_cancel,
                )
                .unwrap();
            let first = receiver.await.unwrap();
            let first: Value = serde_json::from_str(first.content()).unwrap();
            assert_eq!(first["state"], "running");
            assert_eq!(first["stdout"], "first");
            assert_eq!(runtime.snapshot().running, 1);
            assert!(
                !runtime.has_exclusive_work(),
                "a usable command handle must release ordinary tool admission"
            );
            assert!(runtime.has_running_thread("owner"));
            if stop_mode == "drop" {
                drop(sessions);
            } else if stop_mode == "cancel" {
                cancel.cancel();
            } else if stop_mode == "stop" {
                let result = sessions
                    .control(
                        &id,
                        "owner",
                        true,
                        Duration::from_secs(1),
                        TurnCancellation::new(),
                    )
                    .await;
                let value: Value = serde_json::from_str(result.content()).unwrap();
                assert!(matches!(
                    value["state"].as_str(),
                    Some("stopping" | "exited")
                ));
            }
            let deadline = Instant::now() + Duration::from_secs(2);
            while runtime.snapshot().running != 0 {
                assert!(Instant::now() < deadline);
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
            let data = command.data.lock().unwrap();
            assert!(data.terminal);
            assert!(data.snapshot.as_ref().unwrap().resources_reclaimed);
            assert_eq!(runtime.snapshot().quarantined, 0);
        }
    }

    #[tokio::test]
    async fn an_unconfirmed_start_keeps_admission_until_the_same_handle_can_continue() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let command_id = id.clone();
        let started = Arc::new(AtomicBool::new(false));
        let start_signal = started.clone();
        let mut executor = Managed(Some(Box::new(move |token, mut publisher| {
            let mut fake = FakeProcess {
                started: Some(start_signal),
                stopped: false,
                output_taken: false,
                observation_failure: false,
            };
            run_session(
                &command_id,
                &command,
                &mut fake,
                &token,
                &mut publisher,
                ExecutionOptions::default(),
                Duration::ZERO,
                Instant::now(),
            );
        })));
        let runtime = crate::ToolExecutionRuntime::new(1);
        let first = runtime
            .start(
                &mut executor,
                "owner",
                "run_command",
                "{}",
                crate::ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap()
            .await
            .unwrap();
        let value: Value = serde_json::from_str(first.content()).unwrap();
        assert_eq!(value["state"], "starting");
        assert_eq!(value["started_observed"], false);
        assert_eq!(value["process_id"], id);
        assert_eq!(runtime.snapshot().admitted, 1);
        assert!(runtime.has_exclusive_work());

        started.store(true, Ordering::Release);
        tokio::time::timeout(Duration::from_secs(2), async {
            while runtime.snapshot().admitted != 0 {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(runtime.has_running_thread("owner"));
        let snapshot = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let snapshot: Value = serde_json::from_str(snapshot.content()).unwrap();
        assert_eq!(snapshot["process_id"], id);
        assert_eq!(snapshot["state"], "running");
        assert_eq!(snapshot["resources_reclaimed"], false);
        assert!(runtime.shutdown_and_wait(Duration::from_secs(2)).await);
        assert!(!runtime.has_running_thread("owner"));
    }

    #[test]
    fn maximally_escaped_chunks_stay_within_tool_output_bound() {
        let mut data = Data::default();
        for stream in [&mut data.stdout, &mut data.stderr] {
            stream.append(OutputChunk {
                bytes: vec![0; STREAM_BYTES],
                end_offset: STREAM_BYTES as u64,
                available_end_offset: STREAM_BYTES as u64,
                ..Default::default()
            });
        }
        let output = response("command-test", &mut data);
        assert!(
            output.content().len() <= 32 * 1024,
            "{}",
            output.content().len()
        );
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert!(value["stdout_chunk"].get("text").is_none());
        assert_eq!(
            value["stdout_chunk"]["end_offset"],
            (JSON_STREAM_BUDGET - 2) / 6
        );
        assert_eq!(value["output_pending"], true);
    }

    #[tokio::test]
    async fn transient_observation_failure_does_not_stop_healthy_command() {
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let job_id = id.clone();
        let job_command = command.clone();
        let mut executor = Managed(Some(Box::new(move |cancel, mut publisher| {
            let mut fake = FakeProcess {
                started: None,
                stopped: false,
                output_taken: false,
                observation_failure: true,
            };
            run_session(
                &job_id,
                &job_command,
                &mut fake,
                &cancel,
                &mut publisher,
                ExecutionOptions::default(),
                Duration::from_millis(40),
                Instant::now(),
            );
        })));
        let runtime = crate::ToolExecutionRuntime::new(1);
        let output = runtime
            .start(
                &mut executor,
                "owner",
                "run_command",
                "{}",
                crate::ToolConcurrency::Exclusive,
                TurnCancellation::new(),
            )
            .unwrap()
            .await
            .unwrap();
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["process_id"], id);
        assert_eq!(value["state"], "running");
        assert_eq!(value["resources_reclaimed"], false);
        assert!(!output.is_error());
        command.explicit_stop();
        let deadline = Instant::now() + Duration::from_secs(2);
        while runtime.snapshot().running != 0 {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        let output = sessions
            .control(&id, "owner", false, Duration::ZERO, TurnCancellation::new())
            .await;
        let value: Value = serde_json::from_str(output.content()).unwrap();
        assert_eq!(value["state"], "exited");
        assert_eq!(value["resources_reclaimed"], true);
        assert!(value.get("error").is_none());
    }
    #[tokio::test]
    async fn persistent_observer_failure_quarantines_and_exits_worker() {
        struct Broken {
            calls: usize,
            stopped: usize,
        }
        impl OwnedProcess for Broken {
            fn observe(&mut self, _: Duration) -> io::Result<Snapshot> {
                self.calls += 1;
                Err(io::Error::other("fixture permanent failure"))
            }
            fn stop(&mut self, _: bool) -> io::Result<()> {
                self.stopped += 1;
                Ok(())
            }
        }
        impl SessionProcess for Broken {
            fn take_output(&mut self) -> IncrementalOutput {
                Default::default()
            }
        }
        let sessions = CommandSessions::default();
        let (id, command) = sessions.reserve("owner".into()).unwrap();
        let job_id = id.clone();
        let job_command = command.clone();
        let returned = Arc::new(AtomicBool::new(false));
        let signal = returned.clone();
        let mut executor = Managed(Some(Box::new(move |cancel, mut publisher| {
            let mut broken = Broken {
                calls: 0,
                stopped: 0,
            };
            run_session(
                &job_id,
                &job_command,
                &mut broken,
                &cancel,
                &mut publisher,
                ExecutionOptions::default(),
                Duration::ZERO,
                Instant::now(),
            );
            assert_eq!(broken.calls, OBSERVATION_RETRY_LIMIT);
            assert_eq!(broken.stopped, 1);
            signal.store(true, Ordering::Release);
        })));
        let runtime = crate::ToolExecutionRuntime::new(1);
        let result = tokio::time::timeout(
            Duration::from_secs(2),
            runtime
                .start(
                    &mut executor,
                    "owner",
                    "run_command",
                    "{}",
                    crate::ToolConcurrency::Exclusive,
                    TurnCancellation::new(),
                )
                .unwrap(),
        )
        .await
        .unwrap()
        .unwrap();
        assert!(result.is_error());
        let deadline = Instant::now() + Duration::from_secs(2);
        while runtime.snapshot().quarantined == 0 {
            assert!(Instant::now() < deadline);
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        assert!(returned.load(Ordering::Acquire));
        assert_eq!(runtime.snapshot().quarantined, 1);
        let data = command.data.lock().unwrap();
        assert!(data.quarantined && !data.terminal);
        assert_eq!(command_state(&data), "unknown");
        drop(data);
        let result = tokio::time::timeout(
            Duration::from_millis(200),
            sessions.control(
                &id,
                "owner",
                false,
                Duration::from_secs(30),
                TurnCancellation::new(),
            ),
        )
        .await
        .unwrap();
        let value: Value = serde_json::from_str(result.content()).unwrap();
        assert!(result.is_error());
        assert_eq!(value["state"], "unknown");
        assert_eq!(value["status"], "completed");
        assert_eq!(value["resources_reclaimed"], false);
        assert_eq!(value["diagnostic"], QUARANTINED_DIAGNOSTIC);
    }

    #[test]
    fn escaped_output_budget_preserves_offsets_until_all_bytes_are_delivered() {
        let bytes = ["hello\n中😀\"", "\u{0000}"]
            .concat()
            .repeat(3000)
            .into_bytes();
        let mut output = RetainedOutput::default();
        output.append(OutputChunk {
            bytes: bytes.clone(),
            end_offset: bytes.len() as u64,
            available_end_offset: bytes.len() as u64,
            ..Default::default()
        });
        let mut received = String::new();
        let mut prior = 0;
        while output.unread() {
            let chunk = output.take(true);
            assert_eq!(chunk["start_offset"], prior);
            let end = chunk["end_offset"].as_u64().unwrap();
            assert!(end > prior);
            assert!(serde_json::to_string(&chunk["text"]).unwrap().len() <= JSON_STREAM_BUDGET);
            received.push_str(chunk["text"].as_str().unwrap());
            prior = end;
        }
        assert_eq!(received.as_bytes(), bytes);
    }
}
