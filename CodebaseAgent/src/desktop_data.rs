//! One local request over inherited pipes. Read observers never open the vault,
//! authenticate to a provider, or take a writer lease. Explicit bounded model
//! probes and setup writes use their own scoped operations; lifecycle writes
//! delegate to the native catalog. Recheck selected project and full identity
//! rather than accepting a path from a thread-list result.
use crate::{
    app_config::{Authentication, ConfigFile, ProfileSettings, ServiceBackend, ServiceSettings},
    config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind},
    credentials::SystemCredentials,
    mcp_auth::McpAuthVault,
    mcp_management,
    model_catalog::{CatalogModel, CatalogScope},
    model_management::ModelManagement,
    model_memory::ModelMemory,
};
use codebase_agent::{
    ConversationCatalog, ConversationCatalogError, JsonlThreadStore, ModelAuth, ModelProtocol,
    ReasoningOptions, ReasoningPolicy, RepositoryBinding, ThreadDisplayEntry as Entry,
    ThreadDisplaySnapshot, TurnCancellation, approvals::ApprovalMode, desktop_catalog as catalog,
    local_data_root::LocalDataRoot,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

mod model_setup;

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
        repo: Option<PathBuf>,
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
        repo: Option<PathBuf>,
        profile: String,
        version: String,
    },
    McpSettings {
        repo: Option<PathBuf>,
    },
    McpWrite {
        repo: Option<PathBuf>,
        version: String,
        edit: mcp_management::Edit,
    },
    McpLogout {
        repo: Option<PathBuf>,
        version: String,
        id: String,
    },
    ModelSettings {
        repo: Option<PathBuf>,
    },
    SaveModelSetup {
        repo: Option<PathBuf>,
        version: String,
        draft: model_setup::Draft,
    },
    SaveModelService {
        repo: Option<PathBuf>,
        version: String,
        draft: model_setup::ServiceDraft,
    },
    ModelServiceAction {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "serviceId")]
        service_id: String,
        action: model_setup::ServiceAction,
        visible: Option<bool>,
    },
    SetModelVisibility {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "profileId")]
        profile_id: String,
        visible: bool,
    },
    ProbeModelSetup {
        repo: Option<PathBuf>,
        version: String,
        draft: model_setup::Draft,
    },
    ProbeModel {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "profileId")]
        profile_id: String,
    },
    RestoreModelConfig {
        repo: Option<PathBuf>,
        version: String,
    },
}

// A separate, single-purpose private pipe keeps EOF as cancellation for the
// whole operation. Ordinary desktop-data queries still read one JSON request to
// EOF and cannot run a probe with their generic process timeout.
#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum ProbeQuery {
    McpCheck {
        repo: PathBuf,
        version: String,
        id: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum LoginQuery {
    McpLogin {
        repo: PathBuf,
        version: String,
        id: String,
    },
}

async fn read_managed_request<Q: serde::de::DeserializeOwned + Send + 'static>()
-> Result<(Q, TurnCancellation), &'static str> {
    let cancellation = TurnCancellation::new();
    let disconnect = cancellation.clone();
    let (sender, receiver) = tokio::sync::oneshot::channel();
    let pipe = std::thread::Builder::new()
        .name("cba-mcp-probe-input".into())
        .spawn(move || {
            let mut input = io::stdin().lock();
            let mut frame = Vec::new();
            let decoded = match (&mut input)
                .take(MAX_REQUEST + 1)
                .read_until(b'\n', &mut frame)
            {
                Ok(_) if frame.len() as u64 > MAX_REQUEST => Err("input_too_large"),
                Ok(_) if frame.ends_with(b"\n") => {
                    serde_json::from_slice::<Q>(&frame).map_err(|_| "invalid_request")
                }
                _ => Err("invalid_input"),
            };
            frame.fill(0);
            if sender.send(decoded).is_ok() {
                // The main process never sends a second request. Drop of the
                // control pipe, an I/O error, or unexpected extra data ends this probe.
                let _ = input.read(&mut [0u8; 1]);
                disconnect.cancel();
            }
        });
    pipe.map_err(|_| "settings_unavailable")?;
    // This thread stays blocked only while its private sidecar lives.
    Ok((receiver.await.map_err(|_| "invalid_input")??, cancellation))
}

fn exact_binding(repo: &Path) -> Result<RepositoryBinding, &'static str> {
    let repository = binding(repo)?;
    #[cfg(windows)]
    let (supplied, bound) = (
        dunce::simplified(repo),
        dunce::simplified(repository.root()),
    );
    #[cfg(not(windows))]
    let (supplied, bound) = (repo, repository.root());
    if supplied != bound {
        return Err("invalid_project");
    }
    Ok(repository)
}

pub(crate) async fn run_mcp_probe(root: Option<&LocalDataRoot>) -> ExitCode {
    let result = async {
        let (ProbeQuery::McpCheck { repo, version, id }, cancellation) =
            read_managed_request().await?;
        let root = root.ok_or("data_root_unavailable")?;
        let repository = exact_binding(&repo)?;
        let store = config_store(root, Some(repository.root()))?;
        let report = mcp_management::check(
            &store,
            &version,
            &id,
            &repository,
            Some(root),
            &cancellation,
        )
        .await
        .map_err(mcp_management::EditError::code)?;
        Ok(json!(report))
    }
    .await;
    write_reply(result)
}

pub(crate) async fn run_mcp_login(root: Option<&LocalDataRoot>) -> ExitCode {
    let result = async {
        let (LoginQuery::McpLogin { repo, version, id }, cancellation) =
            read_managed_request().await?;
        let root = root.ok_or("data_root_unavailable")?;
        let repository = exact_binding(&repo)?;
        let store = config_store(root, Some(repository.root()))?;
        let outcome = mcp_management::login(
            &store,
            &version,
            &id,
            &repository,
            root,
            &cancellation,
            |url| async move {
                use codebase_agent::mcp::oauth::OAuthError;
                // This frame has a main-process-only consumer; it is never a
                // desktop-data result, renderer IPC payload, argument or log.
                let url = crate::mcp_auth::checked_browser_url(&url)?;
                let mut stdout = io::stdout().lock();
                writeln!(stdout, "{}", json!({"kind":"authorize","url":url.as_str()}))
                    .and_then(|_| stdout.flush())
                    .map_err(|_| OAuthError::Cancelled)
            },
        )
        .await
        .map_err(mcp_management::EditError::code)?;
        Ok(json!(outcome))
    }
    .await;
    write_reply(result)
}

pub(crate) async fn run(root: Option<&LocalDataRoot>) -> ExitCode {
    let result = async {
        let mut data = Vec::new();
        io::stdin()
            .lock()
            .take(MAX_REQUEST + 1)
            .read_to_end(&mut data)
            .map_err(|_| "invalid_input")?;
        if data.len() as u64 > MAX_REQUEST {
            data.fill(0);
            return Err("input_too_large");
        }
        let req = serde_json::from_slice(&data);
        data.fill(0);
        execute(
            root.ok_or("data_root_unavailable")?,
            req.map_err(|_| "invalid_request")?,
        )
        .await
    }
    .await;
    write_reply(result)
}

fn write_reply(result: Reply) -> ExitCode {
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
                "invalid_model_setup" => "Check the model, provider, protocol and limits.",
                "shared_service_confirmation" => {
                    "Other profiles use this service. Confirm its shared scope."
                }
                "protected_credential_unsupported" => {
                    "This OS does not have a CBA protected credential store."
                }
                "credential_storage" => "The protected credential could not be saved.",
                "backup_unavailable" => "No valid configuration backup is available.",
                "probe_destination" => {
                    "The configured endpoint is not eligible for a safe connection test."
                }
                "probe_profile" => "Choose a saved, visible model to test.",
                "probe_credential" => {
                    "The credentials needed to test this configuration are unavailable."
                }
                "probe_failed" => "The model did not complete the bounded text test.",
                "invalid_mcp_edit" => "Check the MCP service fields and selected tool names.",
                "mcp_server_exists" => "An MCP service with that identity already exists.",
                "mcp_server_not_found" => "The saved MCP service was not found.",
                "mcp_tools_required" => {
                    "Select an MCP tool or allow resources before enabling the service."
                }
                "mcp_stop_before_revoking" => {
                    "Stop this MCP service before removing its last configured grant."
                }
                "mcp_policy_unavailable" => "The restricted MCP workspace policy is unavailable.",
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
async fn execute(root: &LocalDataRoot, req: Query) -> Reply {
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
            repo.as_deref(),
            Some((Setting::Reasoning { profile, effort }, version)),
        ),
        Query::SetPermission {
            repo,
            mode,
            version,
        } => settings(
            root,
            Some(&repo),
            Some((Setting::Permission(mode), version)),
        ),
        Query::Settings { repo } => settings(root, Some(&repo), None),
        Query::SetProfile {
            repo,
            profile,
            version,
        } => settings(
            root,
            repo.as_deref(),
            Some((Setting::Profile(profile), version)),
        ),
        Query::McpSettings { repo } => {
            let store = config_store(root, repo.as_deref())?;
            let auth = McpAuthVault::system(root, &store);
            let settings = mcp_management::read_with_auth(&store, Some(&auth))
                .map_err(mcp_management::EditError::code)?;
            Ok(json!(settings))
        }
        Query::McpWrite {
            repo,
            version,
            edit,
        } => {
            let store = config_store(root, repo.as_deref())?;
            let auth = McpAuthVault::system(root, &store);
            let settings = mcp_management::apply_with_auth(&store, &version, edit, Some(&auth))
                .map_err(mcp_management::EditError::code)?;
            Ok(json!(settings))
        }
        Query::McpLogout { repo, version, id } => {
            let store = config_store(root, repo.as_deref())?;
            let settings = mcp_management::logout(&store, &version, &id, root)
                .map_err(mcp_management::EditError::code)?;
            Ok(json!(settings))
        }
        Query::ModelSettings { repo } => model_setup::inspect(root, repo.as_deref()),
        Query::SaveModelSetup {
            repo,
            version,
            draft,
        } => model_setup::save(root, repo.as_deref(), &version, draft),
        Query::SaveModelService {
            repo,
            version,
            draft,
        } => model_setup::save_service(root, repo.as_deref(), &version, draft),
        Query::ModelServiceAction {
            repo,
            version,
            service_id,
            action,
            visible,
        } => {
            model_setup::service_action(
                root,
                repo.as_deref(),
                &version,
                &service_id,
                action,
                visible,
            )
            .await
        }
        Query::SetModelVisibility {
            repo,
            version,
            profile_id,
            visible,
        } => model_setup::set_visibility(root, repo.as_deref(), &version, &profile_id, visible),
        Query::ProbeModelSetup {
            repo,
            version,
            draft,
        } => model_setup::probe_setup(root, repo.as_deref(), &version, draft).await,
        Query::ProbeModel {
            repo,
            version,
            profile_id,
        } => model_setup::probe(root, repo.as_deref(), &version, &profile_id).await,
        Query::RestoreModelConfig { repo, version } => {
            model_setup::restore(root, repo.as_deref(), &version)
        }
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
fn config_store(root: &LocalDataRoot, repo: Option<&Path>) -> Result<ConfigStore, &'static str> {
    let repo = repo.map(binding).transpose()?;
    let config = root.config_path();
    if fs::symlink_metadata(root.path()).is_ok_and(|m| !m.is_dir())
        || fs::symlink_metadata(&config).is_ok_and(|m| !m.is_file() || m.len() > 4 * 1024 * 1024)
    {
        return Err("protected_path");
    }
    let store = ConfigStore::new(config, repo.as_ref().map(|repo| repo.root()))
        .map_err(|_| "protected_path")?;
    if repo
        .as_ref()
        .is_some_and(|repo| store.path().starts_with(repo.root()))
    {
        return Err("protected_path");
    }
    Ok(store)
}

fn settings(root: &LocalDataRoot, repo: Option<&Path>, change: Option<(Setting, String)>) -> Reply {
    let store = config_store(root, repo)?;
    let base = store
        .load_unobserved()
        .map_err(|_| "settings_unavailable")?;
    let mut doc = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    let memory = doc
        .models
        .services
        .values()
        .any(|service| service.visible && service.backend == ServiceBackend::ChatgptSiwc)
        .then(|| store.desktop_model_memory())
        .flatten();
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
                if !available(&doc, &profile) {
                    return Err("undeclared_effort");
                }
                let choice = reasoning(&doc, &profile, &store, memory.as_ref())
                    .1
                    .into_iter()
                    .find(|choice| choice.value == effort)
                    .ok_or("undeclared_effort")?;
                doc.models
                    .profiles
                    .get_mut(&profile)
                    .expect("available profile")
                    .reasoning = choice.policy;
            }
        }
        let saved = store.save(&base, &doc).map_err(|e| match e.kind {
            ConfigStoreErrorKind::VersionConflict => "version_conflict",
            ConfigStoreErrorKind::Busy => "busy",
            ConfigStoreErrorKind::WriteProtected => "protected_path",
            _ => "settings_unavailable",
        })?;
        return view(&saved, &store, memory.as_ref());
    }
    view(&base, &store, memory.as_ref())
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
#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum ReasoningSource {
    Declared,
    OfficialReference,
    CachedAccount,
    Unknown,
}

#[derive(Serialize)]
struct DesktopReasoningChoice {
    value: String,
    #[serde(flatten)]
    policy: ReasoningPolicy,
}

impl DesktopReasoningChoice {
    fn new(policy: ReasoningPolicy) -> Self {
        let value = match &policy {
            ReasoningPolicy::Off => "none",
            ReasoningPolicy::ServiceDefault => "service_default",
            ReasoningPolicy::Enabled { effort } => effort.as_deref().unwrap_or("enabled"),
        };
        Self {
            value: value.to_owned(),
            policy,
        }
    }
}

// SIWC's existing catalog scope binds to the configured account registration,
// not its token. No other backend cache is reopened here: its scope may need
// secrets. Reading/reusing this sanitized cache never instantiates Accounts.
fn siwc_cached_model<'a>(
    store: &ConfigStore,
    memory: &'a ModelMemory,
    service: &ServiceSettings,
    profile: &ProfileSettings,
) -> Option<&'a CatalogModel> {
    if service.backend != ServiceBackend::ChatgptSiwc
        || !matches!(service.auth, Authentication::SiwcAccount { .. })
    {
        return None;
    }
    let scope = CatalogScope {
        backend: service.backend,
        endpoint: service.effective_url().to_owned(),
        auth_source: service.auth.clone(),
        auth: ModelAuth::None,
        accounts_root: None,
    };
    let catalog = memory.catalogs.get(&profile.service)?;
    if catalog.scope != memory.catalog_scope(store.path(), &profile.service, &scope) {
        return None;
    }
    let mut matches = catalog
        .models
        .iter()
        .filter(|model| model.id == profile.model);
    let model = matches.next()?;
    matches.next().is_none().then_some(model)
}

fn compatible_reasoning(
    service: &ServiceSettings,
    profile: &ProfileSettings,
    policy: &ReasoningPolicy,
) -> bool {
    if service.backend == ServiceBackend::ChatgptSiwc {
        return profile.protocol == "responses"
            && policy.effort().is_none_or(|level| {
                !level.is_empty()
                    && level.len() <= 32
                    && level
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
    }
    let provider = service.backend.provider();
    let protocol = if profile.protocol == "responses" {
        ModelProtocol::Responses
    } else {
        ModelProtocol::ChatCompletions
    };
    let options = ReasoningOptions {
        dialect: if protocol == ModelProtocol::Responses {
            None
        } else {
            provider
                .and_then(|p| p.reasoning_dialect())
                .or_else(|| service.reasoning.as_ref().map(|declared| declared.dialect))
        },
        policy: policy.clone(),
    };
    let valid_protocol = if protocol == ModelProtocol::Responses {
        options.validate_responses()
    } else {
        options.validate()
    }
    .is_ok();
    valid_protocol
        && provider.is_none_or(|p| {
            p.validate_reasoning(&profile.model, protocol, policy)
                .is_ok()
        })
}

fn reasoning(
    doc: &ConfigFile,
    id: &str,
    store: &ConfigStore,
    memory: Option<&ModelMemory>,
) -> (ReasoningSource, Vec<DesktopReasoningChoice>) {
    use ReasoningPolicy::{Enabled, Off, ServiceDefault};
    use ServiceBackend::{ChatgptSiwc, Custom, MimoApiSdk, MimoTokenPlanSdk};
    let profile = &doc.models.profiles[id];
    let service = &doc.models.services[&profile.service];
    let actual = memory.and_then(|memory| siwc_cached_model(store, memory, service, profile));
    let capability = ModelManagement::capability_for(service, profile, actual);
    let native = profile.protocol == "responses";
    let has_chat_switch = !native
        && (service
            .backend
            .provider()
            .and_then(|p| p.reasoning_dialect())
            .is_some()
            || service.reasoning.is_some());
    let mimo_switch = native && matches!(service.backend, MimoApiSdk | MimoTokenPlanSdk);
    let source = match service.backend {
        ChatgptSiwc
            if actual.and_then(|model| model.effort.as_ref()).is_some()
                && !capability.levels.is_empty() =>
        {
            ReasoningSource::CachedAccount
        }
        Custom
            if (!native && service.reasoning.is_some())
                || (native && !profile.responses_reasoning_levels.is_empty()) =>
        {
            ReasoningSource::Declared
        }
        backend
            if !matches!(backend, ChatgptSiwc | Custom)
                && capability.available
                && (!capability.levels.is_empty() || has_chat_switch || mimo_switch) =>
        {
            ReasoningSource::OfficialReference
        }
        _ => return (ReasoningSource::Unknown, Vec::new()),
    };
    let mut policies = vec![ServiceDefault];
    if capability.levels.iter().any(|level| level == "none") || has_chat_switch || mimo_switch {
        policies.push(Off);
    }
    if has_chat_switch || mimo_switch {
        policies.push(Enabled { effort: None });
    }
    for level in capability
        .levels
        .into_iter()
        .filter(|level| !matches!(level.as_str(), "none" | "service_default" | "enabled"))
    {
        let policy = Enabled {
            effort: Some(level),
        };
        if !policies.contains(&policy) {
            policies.push(policy);
        }
    }
    let choices = policies
        .into_iter()
        .filter(|policy| compatible_reasoning(service, profile, policy))
        .map(DesktopReasoningChoice::new)
        .collect();
    (source, choices)
}
#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum CredentialStatus {
    EnvMissing,
    Unverified,
    ProtectedConfigured,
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
        // Availability of the saved native reference itself is checked by
        // actual launches/probes, never through read-only settings.
        Authentication::LocalCredential { .. } if SystemCredentials::supported() => {
            CredentialStatus::ProtectedConfigured
        }
        // Existing Keychain / account-based resolution is deliberately not
        // invoked, even if doing so could give a more precise readiness status.
        Authentication::None
        | Authentication::LocalCredential { .. }
        | Authentication::SiwcAccount { .. } => CredentialStatus::Unknown,
    }
}

fn view(snapshot: &ConfigSnapshot, store: &ConfigStore, memory: Option<&ModelMemory>) -> Reply {
    view_profiles(snapshot, store, memory, false)
}

fn view_profiles(
    snapshot: &ConfigSnapshot,
    store: &ConfigStore,
    memory: Option<&ModelMemory>,
    include_hidden: bool,
) -> Reply {
    let doc = snapshot
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?;
    let profiles = doc
        .models
        .profiles
        .iter()
        .filter(|(id, _)| include_hidden || available(doc, id))
        .map(|(id, p)| {
            let service = &doc.models.services[&p.service];
            let (reasoning_source, choices) = reasoning(doc, id, store, memory);
            let levels: Vec<_> = choices
                .iter()
                .filter_map(|choice| match &choice.policy {
                    ReasoningPolicy::Off => Some("none"),
                    ReasoningPolicy::Enabled {
                        effort: Some(effort),
                    } => Some(effort.as_str()),
                    _ => None,
                })
                .collect();
            json!({
                "id": id, "model": p.model, "displayName": p.display_name, "visible":p.visible,
                "service": p.service, "backend": service.backend.label(),
                "serviceLabel": service.display_name,
                "reasoning": p.reasoning, "reasoningLevels": levels,
                "reasoningChoices": choices, "reasoningSource": reasoning_source,
                "protocol": p.protocol, "credentialStatus": credential_status(service),
                "contextWindowTokens":p.context_window_tokens,"maxOutputTokens":p.max_output_tokens,
            })
        })
        .collect::<Vec<_>>();
    let diagnostic = if !doc.models.profiles.keys().any(|id| available(doc, id)) {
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

#[cfg(test)]
mod reasoning_tests {
    use super::*;
    use crate::model_memory::Catalog;

    #[test]
    fn cached_account_options_require_matching_registration_model_and_regular_metadata() {
        let base = std::env::temp_dir().join(crate::new_runtime_id("desktop-model-metadata"));
        fs::create_dir_all(base.join("repo")).unwrap();
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(base.clone());
        let root = LocalDataRoot::new(base.join("data"));
        fs::create_dir_all(root.path()).unwrap();
        let repo = base.join("repo");
        let store = ConfigStore::new(root.config_path(), Some(&repo)).unwrap();
        let mut raw: Value = serde_json::from_str(include_str!("../config.example.json")).unwrap();
        raw["models"]["services"]["acct"] = json!({"backend":"chatgpt_siwc","auth":{"type":"siwc_account","registration":"synthetic-registration"}});
        let mut profile = raw["models"]["profiles"]["strata-responses"].clone();
        profile["service"] = json!("acct");
        profile["model"] = json!("account-model");
        profile["reasoning"] = json!({"mode":"service_default"});
        raw["models"]["profiles"]["acct"] = profile;
        fs::write(store.path(), raw.to_string()).unwrap();
        let snapshot = store.load_unobserved().unwrap();
        let doc = snapshot.document.as_ref().unwrap();
        let service = &doc.models.services["acct"];
        let mut memory = ModelMemory::empty().unwrap();
        let scope = CatalogScope {
            backend: service.backend,
            endpoint: service.effective_url().to_owned(),
            auth_source: service.auth.clone(),
            auth: ModelAuth::None,
            accounts_root: None,
        };
        let models = crate::model_catalog::parse(&json!({"data":[
            {"id":"account-model","effort":{"supported_levels":["high","xhigh"],"default_level":"high"}},
            {"id":"other-model","effort":{"supported_levels":["low"],"default_level":"low"}}
        ]})).unwrap();
        memory.catalogs.insert(
            "acct".to_owned(),
            Catalog {
                scope: memory.catalog_scope(store.path(), "acct", &scope),
                models,
                updated_at_unix_seconds: None,
            },
        );
        let first = settings(&root, Some(&repo), None).unwrap();
        let find = |s: &Value| {
            s["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == "acct")
                .unwrap()
                .clone()
        };
        assert_eq!(find(&first)["reasoningSource"], "unknown");
        assert!(
            find(&first)["reasoningChoices"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        let state_path = root.path().join("config.json.model-state.json");
        let cache_path = root.path().join("config.json.model-cache.json");
        let state = memory.encode().unwrap();
        let cache = memory.encode_cache().unwrap();
        fs::write(&state_path, &state).unwrap();
        fs::write(&cache_path, &cache).unwrap();
        let known = settings(&root, Some(&repo), None).unwrap();
        assert_eq!(find(&known)["reasoningSource"], "cached_account");
        assert_eq!(find(&known)["reasoningLevels"], json!(["high", "xhigh"]));
        assert_eq!(
            find(&known)["reasoningChoices"][0],
            json!({"value":"service_default","mode":"service_default"})
        );
        assert!(!known.to_string().contains("synthetic-registration"));
        assert!(!known.to_string().contains("other-model"));
        assert_eq!(
            settings(
                &root,
                Some(&repo),
                Some((
                    Setting::Reasoning {
                        profile: "acct".into(),
                        effort: "low".into(),
                    },
                    known["version"].as_str().unwrap().to_owned()
                ))
            ),
            Err("undeclared_effort")
        );

        let applied = settings(
            &root,
            Some(&repo),
            Some((
                Setting::Reasoning {
                    profile: "acct".into(),
                    effort: "xhigh".into(),
                },
                known["version"].as_str().unwrap().to_owned(),
            )),
        )
        .unwrap();
        assert_eq!(
            find(&applied)["reasoning"],
            json!({"mode":"enabled","effort":"xhigh"})
        );
        assert_eq!(fs::read(&state_path).unwrap(), state);
        assert_eq!(fs::read(&cache_path).unwrap(), cache);

        // An edited registration is not the cached registration.
        raw["models"]["services"]["acct"]["auth"]["registration"] = json!("changed-registration");
        fs::write(store.path(), raw.to_string()).unwrap();
        assert_eq!(
            find(&settings(&root, Some(&repo), None).unwrap())["reasoningSource"],
            "unknown"
        );

        // A linked cache is never selected, even if it has valid contents and scope.
        #[cfg(unix)]
        {
            raw["models"]["services"]["acct"]["auth"]["registration"] =
                json!("synthetic-registration");
            fs::write(store.path(), raw.to_string()).unwrap();
            let elsewhere = base.join("outside-cache");
            fs::rename(&cache_path, &elsewhere).unwrap();
            std::os::unix::fs::symlink(&elsewhere, &cache_path).unwrap();
            assert_eq!(
                find(&settings(&root, Some(&repo), None).unwrap())["reasoningSource"],
                "unknown"
            );
        }
    }
}
