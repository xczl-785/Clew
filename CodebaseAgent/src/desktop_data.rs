//! One local request over inherited pipes. No socket, model startup, or provider
//! authentication. Read observers never take a writer lease; lifecycle writes
//! delegate to the native catalog. Recheck selected project and full identity
//! rather than accepting a path from a thread-list result.
use crate::{
    app_config::{Authentication, ConfigFile, ServiceSettings},
    config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind},
};
use codebase_agent::{
    ConversationCatalog, ConversationCatalogError, JsonlThreadStore, RepositoryBinding,
    ThreadDisplayEntry as Entry, ThreadDisplaySnapshot, approvals::ApprovalMode,
    desktop_catalog as catalog, local_data_root::LocalDataRoot,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    process::ExitCode,
};

type Reply = Result<Value, &'static str>;
const MAX_REQUEST: u64 = 64 * 1024;
const MAX_VISIBLE_TEXT: usize = 32 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Query {
    Projects,
    CatalogRevision {
        repo: Option<PathBuf>,
    },
    List {
        repo: PathBuf,
        archived: Option<bool>,
        offset: Option<usize>,
        limit: Option<usize>,
    },
    Read {
        repo: PathBuf,
        id: String,
        before: Option<usize>,
        limit: Option<usize>,
    },
    Usage {
        repo: PathBuf,
        id: String,
    },
    Owns {
        repo: PathBuf,
        id: String,
    },
    Archive {
        repo: PathBuf,
        id: String,
    },
    Restore {
        repo: PathBuf,
        id: String,
    },
    Rename {
        repo: PathBuf,
        id: String,
        title: String,
    },
    Skills {
        repo: PathBuf,
    },
    ChildAgents {
        repo: PathBuf,
        id: String,
    },
    ChildHistory {
        repo: PathBuf,
        id: String,
        child: String,
        before: Option<usize>,
        limit: Option<usize>,
    },
    Settings {
        repo: PathBuf,
    },
    SetReasoning {
        repo: PathBuf,
        profile: String,
        effort: String,
        version: String,
    },
    SetPermission {
        repo: PathBuf,
        mode: ApprovalMode,
        version: String,
    },
    SetProfile {
        repo: PathBuf,
        profile: String,
        version: String,
    },
}

pub(crate) fn run(root: Option<&LocalDataRoot>) -> ExitCode {
    let result = (|| {
        let mut data = Vec::new();
        io::stdin()
            .lock()
            .take(MAX_REQUEST + 1)
            .read_to_end(&mut data)
            .map_err(|_| "invalid_input")?;
        if data.len() as u64 > MAX_REQUEST {
            return Err("input_too_large");
        }
        let req: Query = serde_json::from_slice(&data).map_err(|_| "invalid_request")?;
        execute(root.ok_or("data_root_unavailable")?, req)
    })();
    match result {
        Ok(response) => {
            println!("{response}");
            ExitCode::SUCCESS
        }
        Err(code) => {
            let msg = match code {
                "version_conflict" => "Settings changed. Reload before trying again.",
                "thread_not_found" => "This thread is no longer available in the selected project.",
                "thread_active" => {
                    "A client owns this thread. Release it before changing its archive status."
                }
                "thread_archived" => "This thread is archived. Restore it before continuing it.",
                "invalid_archive_state" => "This thread's archive state could not be validated.",
                "undeclared_effort" => "This profile has no matching configured reasoning level.",
                "invalid_profile" => "Select a visible, configured model profile.",
                "invalid_cursor" => "History changed. Reload this thread.",
                "snapshot_too_large" => {
                    "This conversation is too large for a validated desktop snapshot."
                }
                "history_unavailable" => "Conversation history could not be validated.",
                "revision_limit" => {
                    "The number of catalog directories exceeds the revision probe limit."
                }
                "protected_path" => "The selected location is not a valid managed CBA path.",
                "busy" => "Another process is saving configuration. Retry after it finishes.",
                _ => "The requested local data is unavailable or the request is invalid.",
            };
            println!("{}", json!({"error":{"code":code,"message":msg}}));
            ExitCode::FAILURE
        }
    }
}

fn error(e: ConversationCatalogError) -> &'static str {
    match e {
        ConversationCatalogError::ThreadNotFound => "thread_not_found",
        ConversationCatalogError::ThreadAlreadyActive => "thread_active",
        ConversationCatalogError::ThreadArchived => "thread_archived",
        ConversationCatalogError::InvalidArchiveState => "invalid_archive_state",
        ConversationCatalogError::InvalidConversationId
        | ConversationCatalogError::InvalidConversationPath
        | ConversationCatalogError::StateInsideRepository => "protected_path",
        _ => "history_unavailable",
    }
}
fn binding(path: &Path) -> Result<RepositoryBinding, &'static str> {
    if !path.is_absolute() {
        return Err("invalid_project");
    }
    RepositoryBinding::new(path).map_err(|_| "invalid_project")
}
fn limit(value: Option<usize>) -> Result<usize, &'static str> {
    match value.unwrap_or(30) {
        n @ 1..=60 => Ok(n),
        _ => Err("invalid_limit"),
    }
}
fn execute(root: &LocalDataRoot, req: Query) -> Reply {
    match req {
        Query::Projects => Ok(
            json!({"projects":catalog::projects(root).map_err(error)?.into_iter().map(|repo|json!({"repo":repo})).collect::<Vec<_>>()}),
        ),
        Query::CatalogRevision { repo } => {
            let repo = repo.as_deref().map(binding).transpose()?;
            let revision = catalog::revision(root, repo.as_ref()).map_err(|e| match e {
                catalog::RevisionError::Limit => "revision_limit",
                catalog::RevisionError::Catalog(e) => error(e),
            })?;
            Ok(json!(revision))
        }
        Query::List {
            repo,
            archived,
            offset,
            limit: n,
        } => {
            let (threads, next) = catalog::list(
                root,
                &binding(&repo)?,
                archived.unwrap_or(false),
                offset.unwrap_or(0),
                limit(n)?,
            )
            .map_err(error)?;
            Ok(json!({"threads":threads,"nextOffset":next}))
        }
        Query::Read {
            repo,
            id,
            before,
            limit: n,
        } => {
            let (s, path) = root_snapshot(root, &repo, &id)?;
            let end = before.unwrap_or(s.entries.len());
            if end > s.entries.len() {
                return Err("invalid_cursor");
            }
            let from = end.saturating_sub(limit(n)?);
            let entries = s.entries[from..end]
                .iter()
                .enumerate()
                .map(|(i, e)| display(from + i, e))
                .collect::<Vec<_>>();
            Ok(
                json!({"entries":entries, "before":(from>0).then_some(from), "partialTail":s.partial_tail,
                "authority":"read_only_snapshot","sequence":s.sequence,
                "archiveState":catalog::observed_archive_state(&path)}),
            )
        }
        Query::Usage { repo, id } => {
            let (snapshot, _) = root_snapshot(root, &repo, &id)?;
            let usage = &snapshot.usage;
            let last = usage.last.as_ref().map(|sample| {
                json!({
                    "model": sample.model.as_ref().map(|model|clip(&model.model,256)),
                    "input": sample.billed_input_tokens().to_string(),
                    "cached": sample.cached_input_tokens.map(|v|v.to_string()),
                    "cacheWrite": sample.cache_write_input_tokens.map(|v|v.to_string()),
                    "output": sample.output_tokens.to_string(),
                })
            });
            // Use decimal strings so even native u64 totals arrive losslessly.
            Ok(json!({
                "requests": usage.requests.to_string(),
                "input": usage.billed_input_tokens.to_string(),
                "cached": usage.cached_total().map(|v|v.to_string()),
                "cacheWrite": usage.cache_write_input_tokens.to_string(),
                "output": usage.output_tokens.to_string(),
                "last": last,
                "historyIncomplete": usage.history_incomplete,
                "partialTail": snapshot.partial_tail,
            }))
        }
        Query::Skills { repo } => crate::desktop_extensions::skills(root, &binding(&repo)?),
        Query::ChildAgents { repo, id } => {
            crate::desktop_extensions::children(root, &binding(&repo)?, &id)
        }
        Query::ChildHistory {
            repo,
            id,
            child,
            before,
            limit: n,
        } => crate::desktop_extensions::child_history(
            root,
            &binding(&repo)?,
            &id,
            &child,
            before,
            limit(n)?,
        ),
        Query::Owns { repo, id } => match catalog::selected_path(root, &binding(&repo)?, &id) {
            Ok(path) => {
                ConversationCatalog::ensure_resumable(&path).map_err(error)?;
                Ok(json!({"exists":true}))
            }
            Err(ConversationCatalogError::ThreadNotFound) => Ok(json!({"exists":false})),
            Err(e) => Err(error(e)),
        },
        Query::Archive { repo, id } => set_archive(root, &repo, &id, true),
        Query::Restore { repo, id } => set_archive(root, &repo, &id, false),
        Query::Rename { repo, id, title } => {
            if title.chars().count() > 112 {
                return Err("invalid_title");
            }
            let repo = binding(&repo)?;
            let path = catalog::selected_path(root, &repo, &id).map_err(error)?;
            // Reuse the native lock, atomic sidecar commit and generated-title tombstone.
            ConversationCatalog::with_data_root(root, repo)
                .map_err(error)?
                .rename(&path, &title)
                .map_err(error)?;
            Ok(json!({"id":id,"title":catalog::selected_title(&path,&id)}))
        }
        Query::SetReasoning {
            repo,
            profile,
            effort,
            version,
        } => settings(
            root,
            &repo,
            Some((Setting::Reasoning { profile, effort }, version)),
        ),
        Query::SetPermission {
            repo,
            mode,
            version,
        } => settings(root, &repo, Some((Setting::Permission(mode), version))),
        Query::Settings { repo } => settings(root, &repo, None),
        Query::SetProfile {
            repo,
            profile,
            version,
        } => settings(root, &repo, Some((Setting::Profile(profile), version))),
    }
}

fn set_archive(root: &LocalDataRoot, repo: &Path, id: &str, archived: bool) -> Reply {
    let repo = binding(repo)?;
    let path = catalog::selected_path(root, &repo, id).map_err(error)?;
    let catalog = ConversationCatalog::open_existing(root, repo)
        .map_err(error)?
        .ok_or("thread_not_found")?;
    if archived {
        catalog.archive(&path)
    } else {
        catalog.restore(&path)
    }
    .map_err(error)?;
    Ok(json!({"id":id, "archived":archived}))
}

fn root_snapshot(
    root: &LocalDataRoot,
    repo: &Path,
    id: &str,
) -> Result<(ThreadDisplaySnapshot, PathBuf), &'static str> {
    let repo = binding(repo)?;
    let path = catalog::selected_path(root, &repo, id).map_err(error)?;
    if fs::metadata(&path)
        .map_err(|_| "history_unavailable")?
        .len()
        > MAX_SNAPSHOT_BYTES
    {
        return Err("snapshot_too_large");
    }
    let s = JsonlThreadStore::read_display_snapshot(&path).map_err(|_| "history_unavailable")?;
    if s.thread_id != id || s.repository != repo || s.subagent_origin.is_some() {
        return Err("protected_path");
    }
    Ok((s, path))
}

/// Return only the presentational projection, not internal model replay state,
/// prompts, credentials, or arbitrary JSONL payloads.
pub(crate) fn display(i: usize, e: &Entry) -> Value {
    let (kind, text) = match e {
        Entry::UserMessage(t) => ("user", t.clone()),
        Entry::AssistantMessage {
            content,
            delivered: true,
        } => ("assistant", content.clone()),
        Entry::AssistantMessage {
            content,
            delivered: false,
        } => (
            "status",
            format!("Unconfirmed assistant message: {content}"),
        ),
        Entry::AssistantProcessMessage { content, .. } => ("status", content.clone()),
        Entry::ToolCall(t) => {
            let outcome = if t.outcome_unknown {
                "Outcome unknown"
            } else if t.is_error {
                "Error"
            } else if t.output.is_some() {
                "Completed"
            } else {
                "Requested"
            };
            (
                "tool",
                format!(
                    "{} · {}\n{}{}",
                    t.tool_name,
                    outcome,
                    clip(&t.arguments, 4096),
                    t.output
                        .as_ref()
                        .map(|s| format!("\n{}", clip(s, 16384)))
                        .unwrap_or_default()
                ),
            )
        }
        Entry::ToolCalls { count } => ("tool", format!("{count} tool calls")),
        Entry::ToolOutput { is_error } => (
            "tool",
            if *is_error {
                "Tool failed"
            } else {
                "Tool completed"
            }
            .into(),
        ),
        Entry::CollaborationMessage(m) => ("status", format!("Agent message: {}", m.content)),
        Entry::SessionBoundary { .. } => ("status", "Session opened".into()),
        Entry::TurnStarted { .. } => ("status", "Turn started".into()),
        Entry::TurnCompleted { .. } => ("status", "Turn completed".into()),
        Entry::TurnFailed { kind } => ("status", format!("Turn failed: {kind}")),
        Entry::TurnCancelled => ("status", "Turn cancelled".into()),
        Entry::Interrupted => ("status", "Interrupted".into()),
        Entry::CallOutcomeUnknown => ("status", "Tool outcome unknown".into()),
        Entry::CompactionCheckpoint { .. } => ("status", "Context compacted".into()),
    };
    json!({"id":format!("history:{i}"),"kind":kind,"text":clip(&text,MAX_VISIBLE_TEXT)})
}
fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        return s.to_owned();
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n[… truncated in preview]", &s[..end])
}

enum Setting {
    Profile(String),
    Permission(ApprovalMode),
    Reasoning { profile: String, effort: String },
}
fn settings(root: &LocalDataRoot, repo: &Path, change: Option<(Setting, String)>) -> Reply {
    let repo = binding(repo)?;
    let config = root.config_path();
    if fs::symlink_metadata(&config).is_ok_and(|m| !m.is_file() || m.len() > 4 * 1024 * 1024) {
        return Err("protected_path");
    }
    let store = ConfigStore::new(config, Some(repo.root())).map_err(|_| "protected_path")?;
    if store.path().starts_with(repo.root()) {
        return Err("protected_path");
    }
    let base = store
        .load_unobserved()
        .map_err(|_| "settings_unavailable")?;
    let mut doc = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    if let Some((setting, version)) = change {
        if version != base.desktop_revision() {
            return Err("version_conflict");
        }
        match setting {
            Setting::Profile(profile) => {
                if !available(&doc, &profile) {
                    return Err("invalid_profile");
                }
                doc.models.default_profile = Some(profile);
            }
            Setting::Permission(mode) => doc.permissions.mode = mode,
            Setting::Reasoning { profile, effort } => {
                if !available(&doc, &profile) || !declared_levels(&doc, &profile).contains(&effort)
                {
                    return Err("undeclared_effort");
                }
                let policy = if effort == "none" {
                    codebase_agent::ReasoningPolicy::Off
                } else {
                    codebase_agent::ReasoningPolicy::Enabled {
                        effort: Some(effort),
                    }
                };
                doc.models
                    .profiles
                    .get_mut(&profile)
                    .expect("available profile")
                    .reasoning = policy;
            }
        }
        let saved = store.save(&base, &doc).map_err(|e| match e.kind {
            ConfigStoreErrorKind::VersionConflict => "version_conflict",
            ConfigStoreErrorKind::Busy => "busy",
            ConfigStoreErrorKind::WriteProtected => "protected_path",
            _ => "settings_unavailable",
        })?;
        return view(&saved);
    }
    view(&base)
}
fn available(doc: &ConfigFile, id: &str) -> bool {
    doc.models.profiles.get(id).is_some_and(|p| {
        p.visible
            && doc
                .models
                .services
                .get(&p.service)
                .is_some_and(|s| s.visible)
    })
}
/// Only explicit operator declarations are available offline. A backend or
/// model name alone is never evidence of support; account-dependent choices
/// continue to be owned by the existing model selector.
fn declared_levels<'a>(doc: &'a ConfigFile, id: &str) -> &'a [String] {
    let p = &doc.models.profiles[id];
    let service = &doc.models.services[&p.service];
    if !service.backend.is_custom() {
        return &[];
    }
    if p.protocol == "responses" {
        &p.responses_reasoning_levels
    } else {
        service
            .reasoning
            .as_ref()
            .map_or(&[], |r| r.supported_levels.as_slice())
    }
}
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum CredentialStatus {
    EnvMissing,
    Unverified,
    NotRequired,
    Unknown,
}

fn credential_status(service: &ServiceSettings) -> CredentialStatus {
    match &service.auth {
        Authentication::BearerEnv { variable } => {
            // Match the runtime's non-blank UTF-8 requirement, but never
            // construct ModelAuth or return the variable's name/value. This
            // reflects just this inherited environment, not linked terminals.
            if std::env::var_os(variable)
                .is_some_and(|value| value.to_str().is_some_and(|value| !value.trim().is_empty()))
            {
                CredentialStatus::Unverified
            } else {
                CredentialStatus::EnvMissing
            }
        }
        Authentication::None if service.backend.is_custom() => CredentialStatus::NotRequired,
        // Existing Keychain / account-based resolution is deliberately not
        // invoked, even if doing so could give a more precise readiness status.
        Authentication::None
        | Authentication::LocalCredential { .. }
        | Authentication::SiwcAccount { .. } => CredentialStatus::Unknown,
    }
}

fn view(snapshot: &ConfigSnapshot) -> Reply {
    let doc = snapshot
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?;
    let profiles = doc
        .models
        .profiles
        .iter()
        .filter(|(id, _)| available(doc, id))
        .map(|(id, p)| {
            let service = &doc.models.services[&p.service];
            json!({
                "id": id, "model": p.model, "displayName": p.display_name,
                "service": p.service, "backend": service.backend.label(),
                "reasoning": p.reasoning, "reasoningLevels": declared_levels(doc,id),
                "protocol": p.protocol, "credentialStatus": credential_status(service),
            })
        })
        .collect::<Vec<_>>();
    let diagnostic = if profiles.is_empty() {
        "no_visible_profile"
    } else {
        "configured"
    };
    Ok(json!({
        "profiles": profiles, "defaultProfile": doc.models.default_profile,
        "version": snapshot.desktop_revision(), "permission": doc.permissions.mode,
        "diagnostic": diagnostic,
    }))
}
