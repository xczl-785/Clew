//! Deterministic, user-owned lifecycle hooks. Hook feedback never grants permissions.
mod config;
mod process;
use crate::{TurnCancellation, local_data_root::LocalDataRoot};
pub use config::{HookAction, HookSource};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
const OUTPUT_LIMIT: usize = 16 * 1024;
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub enum HookEvent {
    UserPromptSubmit,
    PreToolUse,
    PostToolUse,
    Stop,
}
impl HookEvent {
    pub fn name(self) -> &'static str {
        match self {
            Self::UserPromptSubmit => "UserPromptSubmit",
            Self::PreToolUse => "PreToolUse",
            Self::PostToolUse => "PostToolUse",
            Self::Stop => "Stop",
        }
    }
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HookDecision {
    #[default]
    Continue,
    Ask,
    Deny,
}
#[derive(Default, Debug)]
pub struct HookOutcome {
    pub decision: HookDecision,
    pub feedback: Vec<String>,
    pub diagnostics: Vec<String>,
}
impl HookOutcome {
    fn diagnostic(message: String) -> Self {
        Self {
            diagnostics: vec![message],
            ..Self::default()
        }
    }
    fn merge(&mut self, other: Self) {
        self.decision = self.decision.max(other.decision);
        self.feedback.extend(other.feedback);
        self.diagnostics.extend(other.diagnostics);
    }
    fn from_json(value: &Value) -> Self {
        let specific = value.get("hookSpecificOutput").unwrap_or(value);
        let decision = match specific
            .get("permissionDecision")
            .or_else(|| value.get("decision"))
            .and_then(Value::as_str)
        {
            Some("deny" | "block") => HookDecision::Deny,
            Some("ask") => HookDecision::Ask,
            _ => HookDecision::Continue,
        };
        let mut feedback = Vec::new();
        for key in ["reason", "permissionDecisionReason", "additionalContext"] {
            if let Some(text) = specific
                .get(key)
                .or_else(|| value.get(key))
                .and_then(Value::as_str)
            {
                feedback.push(scrub_text(text));
            }
        }
        Self {
            decision,
            feedback,
            diagnostics: Vec::new(),
        }
    }
    pub fn message(&self) -> String {
        bounded(&self.feedback.join("\n"), OUTPUT_LIMIT)
    }
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct HookNotice {
    pub event: String,
    pub message: String,
}
struct Inner {
    root: LocalDataRoot,
    workspace: PathBuf,
    active: AtomicUsize,
    background: Mutex<Vec<tokio::task::JoinHandle<()>>>,
    notices: Mutex<VecDeque<HookNotice>>,
    observer: Mutex<Option<Arc<dyn Fn(HookNotice) + Send + Sync>>>,
}
impl Drop for Inner {
    fn drop(&mut self) {
        for handle in self.background.get_mut().unwrap().drain(..) {
            handle.abort();
        }
    }
}
#[derive(Clone)]
pub struct HookManager {
    inner: Arc<Inner>,
}
impl HookManager {
    pub fn new(root: LocalDataRoot, workspace: impl Into<PathBuf>) -> Self {
        let workspace = workspace.into();
        let workspace = std::fs::canonicalize(&workspace).unwrap_or(workspace);
        Self {
            inner: Arc::new(Inner {
                root,
                workspace,
                active: AtomicUsize::new(0),
                background: Mutex::new(Vec::new()),
                notices: Mutex::new(VecDeque::new()),
                observer: Mutex::new(None),
            }),
        }
    }
    pub fn with_notice_observer(&self, observer: Arc<dyn Fn(HookNotice) + Send + Sync>) {
        *self.inner.observer.lock().unwrap() = Some(observer);
    }
    pub fn drain_notices(&self) -> Vec<HookNotice> {
        self.inner.notices.lock().unwrap().drain(..).collect()
    }
    fn notice(&self, event: HookEvent, message: impl Into<String>) {
        let notice = HookNotice {
            event: event.name().into(),
            message: bounded(&message.into(), OUTPUT_LIMIT),
        };
        if let Some(observer) = self.inner.observer.lock().unwrap().clone() {
            observer(notice);
            return;
        }
        let mut notices = self.inner.notices.lock().unwrap();
        if notices.len() == 64 {
            notices.pop_front();
        }
        notices.push_back(notice);
    }
    pub fn pending_notice(&self) -> Option<String> {
        let sources = self.sources();
        let pending = sources
            .iter()
            .filter(|s| s.exists && !s.trusted && s.enabled)
            .count();
        (pending > 0).then(|| format!("{pending} project Hook source(s) await trust. Review /hooks or Settings → Hooks; no untrusted Hook has run."))
    }
    fn prepare_input(&self, event: HookEvent, tool: Option<&str>, payload: &Value) -> Value {
        let mut input = payload.as_object().cloned().unwrap_or_default();
        input.insert("hook_event_name".into(), json!(event.name()));
        input.insert("cwd".into(), json!(self.inner.workspace));
        input.insert("tool_name".into(), json!(tool));
        let input = sanitize(Value::Object(input));
        if serde_json::to_vec(&input).is_ok_and(|v| v.len() > 64 * 1024) {
            return json!({"hook_event_name":event.name(),"cwd":self.inner.workspace,"tool_name":tool,"summary":"Context exceeded 64 KiB; use the local workspace to inspect details."});
        }
        input
    }
    pub async fn run(
        &self,
        event: HookEvent,
        tool: Option<&str>,
        payload: Value,
        cancellation: &TurnCancellation,
    ) -> HookOutcome {
        let mut combined = HookOutcome::default();
        // Derive the bounded, redacted context only when a valid command
        // actually matches. Empty / unmatched configurations stay cheap.
        let mut prepared_input = None;
        let sources = self.sources();
        let async_limit = sources
            .iter()
            .filter(|s| s.exists && s.trusted && s.enabled && s.problem.is_none())
            .filter_map(|s| serde_json::from_str::<config::Config>(&s.content).ok())
            .filter_map(|c| c.async_limit)
            .last()
            .unwrap_or(8)
            .max(1);
        for source in sources {
            if !source.exists || !source.enabled {
                continue;
            }
            if let Some(problem) = source.problem {
                self.notice(event, format!("{}: {problem}", source.layer));
                continue;
            }
            if !source.trusted {
                continue;
            }
            let Ok(config) = serde_json::from_str::<config::Config>(&source.content) else {
                continue;
            };
            let Some(groups) = config.hooks.get(event.name()) else {
                continue;
            };
            for group in groups {
                let regex = match regex::Regex::new(&group.matcher) {
                    Ok(regex) => regex,
                    Err(e) => {
                        self.notice(event, format!("Invalid matcher: {e}"));
                        continue;
                    }
                };
                if !regex.is_match(tool.unwrap_or("")) {
                    continue;
                }
                for command in &group.hooks {
                    if cancellation.is_cancelled() {
                        return combined;
                    }
                    if command.kind != "command" || command.command.trim().is_empty() {
                        self.notice(event, "Unsupported or empty Hook command");
                        continue;
                    }
                    let input = prepared_input
                        .get_or_insert_with(|| self.prepare_input(event, tool, &payload));
                    self.notice(
                        event,
                        format!(
                            "{} Hook triggered{}",
                            source.layer,
                            if command.asynchronous {
                                " (background)"
                            } else {
                                ""
                            }
                        ),
                    );
                    if command.asynchronous {
                        if self
                            .inner
                            .active
                            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| {
                                (n < async_limit).then_some(n + 1)
                            })
                            .is_err()
                        {
                            self.notice(
                                event,
                                "Background Hook capacity reached; this trigger was skipped",
                            );
                            continue;
                        }
                        let weak = Arc::downgrade(&self.inner);
                        let workspace = self.inner.workspace.clone();
                        let command = command.clone();
                        let input = input.clone();
                        let cancellation = cancellation.clone();
                        let handle = tokio::spawn(async move {
                            let outcome =
                                process::run(&command, &workspace, &input, &cancellation).await;
                            if let Some(inner) = weak.upgrade() {
                                inner.active.fetch_sub(1, Ordering::SeqCst);
                                let manager = HookManager { inner };
                                manager.notice(
                                    event,
                                    format!(
                                        "Background Hook finished{}",
                                        if outcome.decision != HookDecision::Continue {
                                            " (decision ignored: async Hooks cannot block)"
                                        } else {
                                            ""
                                        }
                                    ),
                                );
                                for message in
                                    outcome.diagnostics.into_iter().chain(outcome.feedback)
                                {
                                    manager.notice(event, message);
                                }
                            }
                        });
                        let mut handles = self.inner.background.lock().unwrap();
                        handles.retain(|h| !h.is_finished());
                        handles.push(handle);
                    } else {
                        let outcome =
                            process::run(command, &self.inner.workspace, input, cancellation).await;
                        for message in &outcome.diagnostics {
                            self.notice(event, message.clone());
                        }
                        if outcome.decision != HookDecision::Continue {
                            self.notice(
                                event,
                                format!("Hook {:?}: {}", outcome.decision, outcome.message()),
                            );
                        }
                        combined.merge(outcome);
                    }
                }
            }
        }
        combined
    }
}
fn bounded(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_owned();
    }
    let mut end = limit;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[truncated]", &text[..end])
}
fn secret_key(key: &str) -> bool {
    let key = key.to_ascii_lowercase();
    [
        "api_key",
        "apikey",
        "access_key",
        "secret",
        "token",
        "password",
        "credential",
        "authorization",
        "private_key",
    ]
    .iter()
    .any(|needle| key.contains(needle))
}
fn scrub_text(text: &str) -> String {
    let mut result = bounded(text, OUTPUT_LIMIT);
    for (key, value) in std::env::vars_os() {
        let (Some(key), Some(value)) = (key.to_str(), value.to_str()) else {
            continue;
        };
        if secret_key(key) && value.len() >= 6 {
            result = result.replace(value, "[redacted]");
        }
    }
    // Strip HTTP schemes first: otherwise an Authorization matcher could consume
    // only "Bearer" and accidentally leave its credential behind.
    static AUTH_SCHEME: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    result = AUTH_SCHEME
        .get_or_init(|| regex::Regex::new(r#"(?i)\b(?:bearer|basic)\s+[^\s"']+"#).unwrap())
        .replace_all(&result, "[redacted]")
        .into_owned();
    // Common credential syntax inside otherwise unstructured command/output text.
    static SECRET: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let regex = SECRET.get_or_init(|| regex::Regex::new(r#"(?i)(bearer\s+|(?:api[_-]?key|token|password|secret|authorization)\s*(?:[=:]\s*|\s+)["']?)[^\s"']+|\bsk-[A-Za-z0-9_-]{12,}"#).unwrap());
    regex.replace_all(&result, "[redacted]").into_owned()
}
fn sanitize(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| {
                    let value = if secret_key(&key) {
                        json!("[redacted]")
                    } else {
                        sanitize(value)
                    };
                    (key, value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(sanitize).collect()),
        Value::String(text) => Value::String(scrub_text(&text)),
        value => value,
    }
}
#[cfg(test)]
mod tests;
