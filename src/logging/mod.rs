//! Local diagnostic output. This is never a source of domain state.
mod storage;
#[cfg(test)]
mod tests;

use serde::Serialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tracing::{
    Event, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};
use tracing_subscriber::{
    EnvFilter, Layer,
    filter::{FilterExt, filter_fn},
    layer::Context,
    prelude::*,
    registry::LookupSpan,
};

const QUEUE_RECORDS: usize = 1024;
const RECORD_BYTES: usize = 16 * 1024;
const FIELD_BYTES: usize = 256;

/// Process-local operation identity, separate from domain Thread/Turn identities.
pub fn new_operation_id() -> String {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    format!(
        "op-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )
}

#[derive(Default)]
struct Counters {
    dropped: AtomicU64,
    oversized: AtomicU64,
    write_failures: AtomicU64,
    maintenance_failures: AtomicU64,
    written: AtomicU64,
    degraded: AtomicBool,
    contention_retries: AtomicU64,
    contention_dropped: AtomicU64,
    shutdown_timeout: AtomicBool,
}

#[derive(Debug, Serialize)]
pub struct Health {
    pub directory: PathBuf,
    pub run_id: String,
    pub filter: String,
    pub dropped: u64,
    pub oversized: u64,
    pub write_failures: u64,
    pub maintenance_failures: u64,
    pub written: u64,
    pub degraded: bool,
    pub contention_retries: u64,
    pub contention_dropped: u64,
    pub shutdown_timeout: bool,
}

/// Owns the worker lifetime. Keep alive until all application work has stopped.
pub struct LogGuard {
    directory: PathBuf,
    run_id: String,
    filter: String,
    counters: Arc<Counters>,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

impl LogGuard {
    pub fn health(&self) -> Health {
        Health {
            directory: self.directory.clone(),
            run_id: self.run_id.clone(),
            filter: self.filter.clone(),
            dropped: self.counters.dropped.load(Ordering::Relaxed),
            oversized: self.counters.oversized.load(Ordering::Relaxed),
            write_failures: self.counters.write_failures.load(Ordering::Relaxed),
            maintenance_failures: self.counters.maintenance_failures.load(Ordering::Relaxed),
            written: self.counters.written.load(Ordering::Relaxed),
            degraded: self.counters.degraded.load(Ordering::Relaxed),
            contention_retries: self.counters.contention_retries.load(Ordering::Relaxed),
            contention_dropped: self.counters.contention_dropped.load(Ordering::Relaxed),
            shutdown_timeout: self.counters.shutdown_timeout.load(Ordering::Relaxed),
        }
    }

    pub fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !worker.is_finished() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
            if worker.is_finished() {
                let _ = worker.join();
            } else {
                self.counters
                    .shutdown_timeout
                    .store(true, Ordering::Relaxed);
            }
        }
    }
}

impl Drop for LogGuard {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Install once at the executable boundary, before loading application config.
/// `repositories` must include every repository this command can bind.
pub fn initialize(
    directory: &Path,
    repositories: &[PathBuf],
    filter: Option<&str>,
) -> Result<LogGuard, &'static str> {
    let (dispatch, guard) = prepare(directory, repositories, filter)?;
    tracing::dispatcher::set_global_default(dispatch)
        .map_err(|_| "subscriber_already_installed")?;
    Ok(guard)
}

fn prepare(
    directory: &Path,
    repositories: &[PathBuf],
    filter: Option<&str>,
) -> Result<(tracing::Dispatch, LogGuard), &'static str> {
    let filter = filter.unwrap_or("codebase_agent=info");
    let env_filter = EnvFilter::builder()
        .with_default_directive(tracing::level_filters::LevelFilter::OFF.into())
        .parse(filter)
        .map_err(|_| "invalid_log_filter")?;
    let directory = safe_directory(directory, repositories)?;
    let run_id = format!(
        "{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let counters = Arc::new(Counters::default());
    let store = retry_contention(
        || storage::Store::new(directory.clone(), &run_id, storage::Policy::default()),
        &counters,
    )
    .map_err(|_| "log_storage_unavailable")?;
    let stop = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::sync_channel(QUEUE_RECORDS);
    let worker_counters = counters.clone();
    let worker_stop = stop.clone();
    let worker_run_id = run_id.clone();
    let worker = std::thread::Builder::new()
        .name("diagnostic-log".into())
        .spawn(move || {
            write_loop(
                store,
                receiver,
                worker_counters,
                worker_stop,
                &worker_run_id,
            )
        })
        .map_err(|_| "log_worker_unavailable")?;
    let layer = SafeLayer {
        sender,
        counters: counters.clone(),
        run_id: run_id.clone(),
    };
    // Identity spans must survive WARN/ERROR filtering; filtering decides which
    // events are emitted, not which causal fields those events can retain.
    // A per-layer filter owns callsite interest caching. Keeping this allowlist
    // only in SafeLayer::enabled can be bypassed by a cached `always` interest.
    let event_filter = filter_fn(|metadata| {
        metadata.target() == "codebase_agent" || metadata.target().starts_with("codebase_agent::")
    })
    .and(env_filter.or(filter_fn(|metadata| metadata.is_span())));
    let subscriber = tracing_subscriber::registry().with(layer.with_filter(event_filter));
    let guard = LogGuard {
        directory,
        run_id,
        filter: filter.to_owned(),
        counters,
        stop,
        worker: Some(worker),
    };
    Ok((tracing::Dispatch::new(subscriber), guard))
}

fn write_loop(
    mut store: storage::Store,
    receiver: mpsc::Receiver<Vec<u8>>,
    counters: Arc<Counters>,
    stop: Arc<AtomicBool>,
    run_id: &str,
) {
    let mut maintenance = Instant::now();
    let mut retry_after = Instant::now();
    let mut shutdown_deadline = None;
    loop {
        let stopping = stop.load(Ordering::Acquire);
        if stopping {
            let deadline =
                *shutdown_deadline.get_or_insert_with(|| Instant::now() + Duration::from_secs(2));
            if Instant::now() >= deadline {
                counters
                    .dropped
                    .fetch_add(receiver.try_iter().count() as u64, Ordering::Relaxed);
                break;
            }
        }
        let next = if stopping {
            receiver.try_recv().ok()
        } else {
            receiver.recv_timeout(Duration::from_millis(100)).ok()
        };
        if let Some(line) = next {
            if Instant::now() < retry_after {
                counters.dropped.fetch_add(1, Ordering::Relaxed);
            } else {
                match retry_contention(|| store.write(&line), &counters) {
                    Ok(()) => {
                        counters.written.fetch_add(1, Ordering::Relaxed);
                        counters.degraded.store(false, Ordering::Relaxed);
                    }
                    Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                        counters.contention_dropped.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(_) => {
                        counters.write_failures.fetch_add(1, Ordering::Relaxed);
                        counters.degraded.store(true, Ordering::Relaxed);
                        retry_after = Instant::now() + Duration::from_secs(1);
                    }
                }
            }
        } else if stopping {
            break;
        }
        if maintenance.elapsed() >= Duration::from_secs(3600) {
            if retry_contention(|| store.maintain(), &counters).is_err() {
                counters
                    .maintenance_failures
                    .fetch_add(1, Ordering::Relaxed);
            }
            maintenance = Instant::now();
        }
    }
    let mut summary = serde_json::to_vec(&json!({
        "timestamp_ms": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
        "run_id": run_id, "level": "INFO", "target": "codebase_agent::logging",
        "fields": {"event": "logging_health", "written": counters.written.load(Ordering::Relaxed),
            "dropped": counters.dropped.load(Ordering::Relaxed), "oversized": counters.oversized.load(Ordering::Relaxed),
            "write_failures": counters.write_failures.load(Ordering::Relaxed),
            "maintenance_failures": counters.maintenance_failures.load(Ordering::Relaxed),
            "contention_retries": counters.contention_retries.load(Ordering::Relaxed),
            "contention_dropped": counters.contention_dropped.load(Ordering::Relaxed),
            "degraded": counters.degraded.load(Ordering::Relaxed)}
    })).expect("finite health JSON");
    summary.push(b'\n');
    if retry_contention(|| store.write(&summary), &counters).is_err() {
        counters.write_failures.fetch_add(1, Ordering::Relaxed);
        counters.degraded.store(true, Ordering::Relaxed);
    }
    if store.flush().is_err() {
        counters.write_failures.fetch_add(1, Ordering::Relaxed);
        counters.degraded.store(true, Ordering::Relaxed);
    }
}

/// Lock competition is normal; retain the current record while the bounded queue
/// absorbs new events. Startup/each append spends at most 250ms retrying this case.
fn retry_contention<T>(
    mut action: impl FnMut() -> std::io::Result<T>,
    counters: &Counters,
) -> std::io::Result<T> {
    let deadline = Instant::now() + Duration::from_millis(250);
    loop {
        match action() {
            Err(error)
                if error.kind() == std::io::ErrorKind::WouldBlock && Instant::now() < deadline =>
            {
                counters.contention_retries.fetch_add(1, Ordering::Relaxed);
                std::thread::sleep(Duration::from_millis(5));
            }
            result => return result,
        }
    }
}

/// Last completed runs, read-only. An absent summary means unavailable evidence,
/// never proof of a healthy exit. Only the bounded tail of managed regular files is read.
pub fn completed_runs(directory: &Path) -> std::io::Result<Vec<Value>> {
    let mut summaries = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        if !entry.file_name().to_str().is_some_and(storage::is_log_name) {
            continue;
        }
        let metadata = fs::symlink_metadata(entry.path())?;
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            continue;
        }
        let mut file = match fs::File::open(entry.path()) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => return Err(error),
        };
        match file.try_lock_shared() {
            Ok(()) => {}
            Err(std::fs::TryLockError::WouldBlock) => continue,
            Err(std::fs::TryLockError::Error(error)) => return Err(error),
        }
        file.seek(SeekFrom::Start(metadata.len().saturating_sub(64 * 1024)))?;
        let mut tail = Vec::new();
        file.take(64 * 1024).read_to_end(&mut tail)?;
        for line in String::from_utf8_lossy(&tail).lines() {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            if value["fields"]["event"] == "logging_health" {
                // Read only known scalar health data, never echo arbitrary file content.
                let Some(id) = value["run_id"].as_str().filter(|id| {
                    id.len() <= 128 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                }) else {
                    continue;
                };
                let mut record = json!({"run_id": id, "timestamp_ms": value["timestamp_ms"].as_u64().unwrap_or(0)});
                for name in [
                    "written",
                    "dropped",
                    "oversized",
                    "write_failures",
                    "maintenance_failures",
                    "contention_retries",
                    "contention_dropped",
                ] {
                    record[name] = json!(value["fields"][name].as_u64().unwrap_or(0));
                }
                record["degraded"] = json!(value["fields"]["degraded"].as_bool().unwrap_or(true));
                summaries.push(record);
            }
        }
    }
    summaries.sort_by_key(|value| std::cmp::Reverse(value["timestamp_ms"].as_u64().unwrap_or(0)));
    let mut seen = std::collections::BTreeSet::new();
    summaries.retain(|value| seen.insert(value["run_id"].as_str().unwrap_or_default().to_owned()));
    summaries.truncate(20);
    Ok(summaries)
}

struct SafeLayer {
    sender: mpsc::SyncSender<Vec<u8>>,
    counters: Arc<Counters>,
    run_id: String,
}

#[derive(Default, Clone)]
struct SafeFields(BTreeMap<String, Value>);

fn allowed(name: &str) -> bool {
    matches!(
        name,
        "event"
            | "operation_id"
            | "thread_id"
            | "session_id"
            | "turn_id"
            | "step_id"
            | "call_id"
            | "sequence"
            | "attempt"
            | "failed_attempt"
            | "result"
            | "reason"
            | "kind"
            | "stage"
            | "command"
            | "elapsed_ms"
            | "count"
            | "bytes"
            | "history_len"
            | "delay_ms"
            | "status_code"
            | "cancelled"
            | "dropped"
            | "written"
            | "write_failures"
            | "maintenance_failures"
            | "oversized"
            | "degraded"
            | "capacity"
            | "threshold"
            | "checkpoint_sequence"
            | "max_output_tokens"
            | "output_tokens"
            | "reasoning_tokens"
    )
}

impl Visit for SafeFields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if allowed(field.name()) && value.len() <= FIELD_BYTES {
            self.0.insert(field.name().into(), json!(value));
        }
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        if allowed(field.name()) {
            self.0.insert(field.name().into(), json!(value));
        }
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        if allowed(field.name()) {
            self.0.insert(field.name().into(), json!(value));
        }
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        if allowed(field.name()) {
            self.0.insert(field.name().into(), json!(value));
        }
    }
    // Deliberately never format arbitrary Debug/Display values, even at TRACE.
    fn record_debug(&mut self, _: &Field, _: &dyn std::fmt::Debug) {}
}

impl<S> Layer<S> for SafeLayer
where
    S: Subscriber + for<'a> LookupSpan<'a>,
{
    fn enabled(&self, metadata: &tracing::Metadata<'_>, _: Context<'_, S>) -> bool {
        metadata.target() == "codebase_agent" || metadata.target().starts_with("codebase_agent::")
    }
    fn on_new_span(&self, attrs: &Attributes<'_>, id: &Id, ctx: Context<'_, S>) {
        let mut fields = SafeFields::default();
        attrs.record(&mut fields);
        if let Some(span) = ctx.span(id) {
            span.extensions_mut().insert(fields);
        }
    }
    fn on_record(&self, id: &Id, record: &Record<'_>, ctx: Context<'_, S>) {
        if let Some(span) = ctx.span(id)
            && let Some(fields) = span.extensions_mut().get_mut::<SafeFields>()
        {
            record.record(fields);
        }
    }
    fn on_event(&self, event: &Event<'_>, ctx: Context<'_, S>) {
        let mut fields = SafeFields::default();
        if let Some(scope) = ctx.event_scope(event) {
            for span in scope.from_root() {
                if let Some(parent) = span.extensions().get::<SafeFields>() {
                    if let (Some(previous), Some(current)) =
                        (fields.0.get("operation_id"), parent.0.get("operation_id"))
                        && previous != current
                    {
                        fields
                            .0
                            .insert("parent_operation_id".into(), previous.clone());
                    }
                    fields.0.extend(parent.0.clone());
                }
            }
        }
        let previous_operation = fields.0.get("operation_id").cloned();
        event.record(&mut fields);
        if let (Some(previous), Some(current)) = (previous_operation, fields.0.get("operation_id"))
            && &previous != current
        {
            fields.0.insert("parent_operation_id".into(), previous);
        }
        if !fields.0.contains_key("event") {
            return;
        }
        let value = json!({"timestamp_ms": SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis(),
            "run_id": self.run_id, "level": event.metadata().level().as_str(), "target": event.metadata().target(), "fields": fields.0});
        if let Ok(mut line) = serde_json::to_vec(&value) {
            if line.len() >= RECORD_BYTES {
                self.counters.oversized.fetch_add(1, Ordering::Relaxed);
                return;
            }
            line.push(b'\n');
            if self.sender.try_send(line).is_err() {
                self.counters.dropped.fetch_add(1, Ordering::Relaxed);
            }
        }
    }
}

fn safe_directory(directory: &Path, repositories: &[PathBuf]) -> Result<PathBuf, &'static str> {
    fn resolve(path: &Path) -> Result<PathBuf, &'static str> {
        let absolute = if path.is_absolute() {
            path.to_owned()
        } else {
            std::env::current_dir()
                .map_err(|_| "path_unavailable")?
                .join(path)
        };
        // Reject parent components before resolving existing ancestors.
        if absolute
            .components()
            .any(|part| matches!(part, Component::ParentDir))
        {
            return Err("invalid_log_path");
        }
        let mut existing = absolute.as_path();
        let mut suffix = Vec::new();
        while !existing.exists() {
            suffix.push(existing.file_name().ok_or("invalid_log_path")?.to_owned());
            existing = existing.parent().ok_or("invalid_log_path")?;
        }
        let mut resolved = fs::canonicalize(existing).map_err(|_| "path_unavailable")?;
        for part in suffix.iter().rev() {
            resolved.push(part);
        }
        Ok(resolved)
    }
    let roots: Vec<_> = repositories
        .iter()
        .map(|root| fs::canonicalize(root).map_err(|_| "repository_unavailable"))
        .collect::<Result<_, _>>()?;
    let path = resolve(directory)?;
    if roots.iter().any(|root| path.starts_with(root)) {
        return Err("log_path_inside_repository");
    }
    fs::create_dir_all(&path).map_err(|_| "log_directory_unavailable")?;
    let path = fs::canonicalize(path).map_err(|_| "log_directory_unavailable")?;
    if roots.iter().any(|root| path.starts_with(root)) {
        return Err("log_path_inside_repository");
    }
    Ok(path)
}
