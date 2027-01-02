//! One local request over inherited pipes. Model settings may verify cached
//! catalog evidence against the configured service's local credential. Reads
//! never authenticate to a provider or take a writer lease. Explicit bounded
//! probes and setup writes use their own scoped operations. Recheck selected
//! project and full identity rather than accepting a path from a thread list.
use crate::{
    app_config::{Authentication, ConfigFile, ProfileSettings, ServiceBackend, ServiceSettings},
    config_store::{ConfigSnapshot, ConfigStore, ConfigStoreErrorKind},
    credentials::{CredentialStore, SystemCredentials},
    mcp_auth::McpAuthVault,
    mcp_management,
    model_catalog::{CatalogModel, CatalogScope},
    model_management::ModelManagement,
    model_memory::{Catalog, ModelMemory},
};
use clew::{
    ConversationCatalog, ConversationCatalogError, JsonlThreadStore, ModelProtocol,
    ReasoningOptions, ReasoningPolicy, RepositoryBinding, ThreadDisplayEntry as Entry,
    ThreadDisplaySnapshot, ThreadPermissionStore, TurnCancellation, approvals::ApprovalMode,
    desktop_catalog as catalog, local_data_root::LocalDataRoot,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

mod model_setup;

type Reply = Result<Value, &'static str>;
const MAX_REQUEST: u64 = 64 * 1024;
// A 1 MiB Markdown file can expand sixfold in JSON; ordinary queries retain 64 KiB.
const MAX_MEMORY_REQUEST: u64 = 6 * clew::project_memory::FILE_BYTES as u64 + MAX_REQUEST;
const MAX_VISIBLE_TEXT: usize = 32 * 1024;
const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum Query {
    Worktree {
        repo: PathBuf,
        action: String,
        #[serde(default, rename = "discardIgnored")]
        discard_ignored: bool,
        id: Option<String>,
        thread: Option<String>,
        cutoff: Option<u64>,
    },
    Projects,
    Language {
        preference: Option<String>,
        version: Option<String>,
    },
    CatalogRevision {
        repo: Option<PathBuf>,
    },
    List {
        repo: PathBuf,
        archived: Option<bool>,
        offset: Option<usize>,
        limit: Option<usize>,
    },
    ArchivedTitles {
        repo: PathBuf,
        query: String,
        after: Option<catalog::ArchivedTitleCursor>,
        limit: Option<usize>,
    },
    Search {
        repo: PathBuf,
        query: String,
        offset: Option<usize>,
        limit: Option<usize>,
    },
    DeleteArchived {
        repo: PathBuf,
        id: String,
    },
    Read {
        repo: PathBuf,
        id: String,
        before: Option<usize>,
        limit: Option<usize>,
        #[serde(rename = "beforeEditSequence")]
        before_edit_sequence: Option<u64>,
    },
    #[serde(rename = "peer_inbox")]
    PeerInbox {
        repo: PathBuf,
        thread: String,
    },
    EditInput {
        repo: PathBuf,
        id: String,
        anchor: Option<clew::EditInputAnchor>,
    },
    EditReceipt {
        repo: PathBuf,
        id: String,
        #[serde(rename = "operationId")]
        operation_id: String,
        #[serde(rename = "inputId")]
        input_id: String,
    },
    Rewind {
        repo: PathBuf,
        id: String,
        request: clew::rewind::service::RewindCommand,
    },
    ForkPoints {
        repo: PathBuf,
        id: String,
    },
    Fork {
        repo: PathBuf,
        id: String,
        #[serde(rename = "targetId")]
        target_id: String,
        cutoff: Option<u64>,
    },
    QueuedSteerReceipt {
        repo: PathBuf,
        id: String,
        #[serde(rename = "runtimeSessionId")]
        runtime_session_id: String,
        turn: u64,
        #[serde(rename = "inputId")]
        input_id: String,
    },
    ImageAttachment {
        repo: PathBuf,
        id: String,
        #[serde(rename = "refId")]
        ref_id: String,
        #[serde(default)]
        thumbnail: bool,
    },
    Usage {
        repo: PathBuf,
        id: String,
    },
    ThreadPermission {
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
    SetSkillEnabled {
        repo: PathBuf,
        id: String,
        enabled: bool,
        version: String,
    },
    UseAutomaticBudget {
        repo: Option<PathBuf>,
        profile: String,
        version: String,
    },
    ProjectFileCandidates {
        repo: PathBuf,
        query: String,
        #[serde(rename = "includeIgnored")]
        include_ignored: Option<bool>,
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
    ProjectMemory {
        repo: PathBuf,
        request: clew::project_memory::MemoryRequest,
    },
    Verification {
        repo: PathBuf,
        thread: String,
        change: Option<clew::verification::VerifyAction>,
    },
    Hooks {
        repo: PathBuf,
        change: Option<clew::hooks::HookAction>,
    },
    GlobalRules,
    PolicySnapshot,
    ReadPolicyFile {
        name: String,
    },
    SavePolicyFile {
        name: String,
        revision: String,
        content: String,
    },
    SetPolicyRule {
        id: String,
        enabled: bool,
    },
    RemovePolicyRule {
        id: String,
    },
    SaveGlobalRules {
        version: String,
        #[serde(rename = "contentBase64")]
        content_base64: String,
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
    PluginsSettings {
        repo: Option<PathBuf>,
    },
    PluginsWrite {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "pluginId")]
        plugin_id: String,
        action: crate::plugin_management::Action,
        secret: Option<String>,
        options: Option<clew::plugins::PluginOptions>,
    },
    PluginsGhStatus {
        repo: Option<PathBuf>,
        #[serde(default, rename = "excludedRepos")]
        excluded_repos: Vec<PathBuf>,
        version: String,
        #[serde(rename = "pluginId")]
        plugin_id: String,
    },
    PluginsCheck {
        repo: Option<PathBuf>,
        #[serde(default, rename = "excludedRepos")]
        excluded_repos: Vec<PathBuf>,
        version: String,
        #[serde(rename = "pluginId")]
        plugin_id: String,
    },
    PluginsCatalogList {
        repo: Option<PathBuf>,
    },
    PluginsCatalogAdd {
        repo: Option<PathBuf>,
        version: String,
        source: clew::external_plugin_package::catalog::Source,
    },
    PluginsCatalogRefresh {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "catalogId")]
        catalog_id: String,
    },
    PluginsCatalogRemove {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "catalogId")]
        catalog_id: String,
    },
    PluginsCatalogSelect {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "catalogId")]
        catalog_id: String,
        #[serde(rename = "entryId")]
        entry_id: String,
    },
    PluginsExternalRegistry {
        repo: Option<PathBuf>,
        url: String,
    },
    PluginsExternalPreview {
        repo: Option<PathBuf>,
        version: String,
        source: clew::external_plugin_package::PackageSource,
    },
    PluginsExternalInstall {
        repo: Option<PathBuf>,
        version: String,
        source: clew::external_plugin_package::PackageSource,
        #[serde(rename = "expectedId")]
        expected_id: String,
        #[serde(rename = "expectedDigest")]
        expected_digest: String,
        #[serde(rename = "trackedReference", default)]
        tracked_reference: Option<String>,
    },
    PluginsExternalUpdateStatus {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "pluginIds")]
        plugin_ids: Vec<String>,
    },
    PluginsExternalProbe {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "pluginId")]
        plugin_id: String,
        #[serde(rename = "serverId")]
        server_id: String,
    },
    PluginsExternalSetTools {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "pluginId")]
        plugin_id: String,
        #[serde(rename = "serverId")]
        server_id: String,
        #[serde(rename = "enabledTools")]
        enabled_tools: Option<Vec<String>>,
        #[serde(rename = "deniedTools")]
        denied_tools: Option<Vec<String>>,
    },
    PluginsExternalAuth {
        repo: Option<PathBuf>,
        version: String,
        #[serde(rename = "pluginId")]
        plugin_id: String,
        #[serde(rename = "serverId")]
        server_id: String,
        action: crate::plugin_management::ExternalAuthAction,
        secret: Option<String>,
    },
    PluginsPortableExport {
        repo: Option<PathBuf>,
        version: String,
    },
    PluginsPortablePreview {
        repo: Option<PathBuf>,
        version: String,
        content: String,
    },
    PluginsPortableImport {
        repo: Option<PathBuf>,
        version: String,
        content: String,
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
        repo: Option<PathBuf>,
        version: String,
        id: String,
    },
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
enum LoginQuery {
    McpLogin {
        google: Option<clew::mcp::oauth::google::Client>,
        repo: Option<PathBuf>,
        version: String,
        id: String,
        #[serde(rename = "pluginId")]
        plugin_id: Option<String>,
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
        let repository = repo.as_deref().map(exact_binding).transpose()?;
        let store = config_store(root, repository.as_ref().map(RepositoryBinding::root))?;
        let report = mcp_management::check(
            &store,
            &version,
            &id,
            repository.as_ref(),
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
        let (
            LoginQuery::McpLogin {
                google,
                repo,
                version,
                id,
                plugin_id,
            },
            cancellation,
        ) = read_managed_request().await?;
        let root = root.ok_or("data_root_unavailable")?;
        let store = config_store(root, repo.as_deref())?;
        if plugin_id.as_deref() == Some("google-workspace") && id == "clew_google_workspace" {
            return crate::plugin_management::google_login(
                &store,
                root,
                &version,
                &cancellation,
                google,
                |url| {
                    let mut stdout = io::stdout().lock();
                    writeln!(stdout, "{}", json!({"kind":"authorize","url":url}))
                        .and_then(|_| stdout.flush())
                        .map_err(|_| "oauth_cancelled")
                },
            )
            .await;
        }
        if google.is_some() {
            return Err("invalid_request");
        }
        if plugin_id.as_deref() == Some("github") {
            return crate::plugin_management::github_login(
                &store,
                root,
                &version,
                &id,
                &cancellation,
                |code| {
                    let mut stdout = io::stdout().lock();
                    writeln!(stdout, "{}", json!({"kind":"githubDevice","userCode":code}))
                        .and_then(|_| stdout.flush())
                        .map_err(|_| "oauth_cancelled")
                },
            )
            .await;
        }
        if let Some(plugin_id) = plugin_id.as_deref() {
            crate::plugin_management::verify_oauth_claim(&store, root, &version, plugin_id, &id)?;
        } else {
            crate::plugin_management::verify_manual_oauth(&store, &version, &id)?;
        }
        let outcome = mcp_management::login(
            &store,
            &version,
            &id,
            root,
            &cancellation,
            |url| async move {
                use clew::mcp::oauth::OAuthError;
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ChatgptLoginQuery {
    repo: Option<PathBuf>,
    version: String,
    service_id: Option<String>,
}

/// The trusted TUI owner owns Windows browser launch, callback and storage. EOF cancels it.
pub(crate) async fn run_chatgpt_login(root: Option<&LocalDataRoot>) -> ExitCode {
    let result = async {
        let (request, cancellation): (ChatgptLoginQuery, _) = read_managed_request().await?;
        if !cfg!(windows) { return Err("account_platform_unsupported"); }
        let root = root.ok_or("data_root_unavailable")?;
        let repo = request.repo.as_deref().map(exact_binding).transpose()?;
        let repo = repo.as_ref().map(|repo| repo.root());
        let store = config_store(root, repo)?;
        let snapshot = store.load_unobserved().map_err(|_| "settings_unavailable")?;
        if snapshot.desktop_revision() != request.version { return Err("version_conflict"); }
        let registration = if let Some(id) = request.service_id.as_deref() {
            let service = snapshot.document.as_ref().map_err(|_| "settings_unavailable")?.models.services.get(id).ok_or("invalid_model_setup")?;
            match (&service.backend, &service.auth) {
                (ServiceBackend::ChatgptSiwc, Authentication::SiwcAccount {registration}) => Some(registration.clone()),
                _ => return Err("invalid_model_setup"),
            }
        } else { None };
        let expected = snapshot.version();
        let mut manager = ModelManagement::new_desktop(store, snapshot);
        use crate::model_management::Command;
        use crate::siwc_management::AccountCommand;
        if cancellation.is_cancelled() { return Err("account_cancelled"); }
        manager.execute_at(Command::Siwc(AccountCommand::Login(registration)), &expected).map_err(|_| "account_login_failed")?;
        let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(320);
        loop {
            tokio::select! { biased;
                _ = cancellation.cancelled() => { let _ = manager.execute(Command::Siwc(AccountCommand::Cancel)); return Err("account_cancelled"); }
                _ = tokio::time::sleep_until(deadline) => { let _ = manager.execute(Command::Siwc(AccountCommand::Cancel)); return Err("account_timeout"); }
                _ = tokio::time::sleep(std::time::Duration::from_millis(30)) => {}
            }
            let (view, pending) = manager.desktop_account_poll();
            if view.authorization_url.is_some() && !view.browser_opened && pending {
                // Do not send the OAuth URL through the renderer or add a generic
                // shell-open escape hatch. Retry the same trusted owner explicitly.
                let _ = manager.execute(Command::Siwc(AccountCommand::Cancel));
                return Err("account_browser_unavailable");
            }
            if !pending {
                let mut reply = model_setup::inspect(root, repo)?;
                // Account messages are fixed local copy; neither the authorization URL
                // nor connection/token fields are included in this projection.
                reply["accountNotice"] = json!(clew::i18n::LocaleSnapshot::new("en").unwrap().text(&view.message));
                return Ok(reply);
            }
        }
    }.await;
    write_reply(result)
}

pub(crate) async fn run(root: Option<&LocalDataRoot>) -> ExitCode {
    let result = async {
        let mut data = Vec::new();
        io::stdin()
            .lock()
            .take(MAX_MEMORY_REQUEST + 1)
            .read_to_end(&mut data)
            .map_err(|_| "invalid_input")?;
        if data.len() as u64 > MAX_MEMORY_REQUEST {
            data.fill(0);
            return Err("input_too_large");
        }
        let length = data.len() as u64;
        let req: Result<Query, _> = serde_json::from_slice(&data);
        data.fill(0);
        let req = req.map_err(|_| "invalid_request")?;
        if length > MAX_REQUEST && !matches!(&req, Query::ProjectMemory { .. }) {
            return Err("input_too_large");
        }
        execute(root.ok_or("data_root_unavailable")?, req).await
    }
    .await;
    write_reply(result)
}

fn write_reply(result: Reply) -> ExitCode {
    match result {
        Ok(response) => {
            println!("{response}");
            if response.pointer("/error/code").and_then(Value::as_str)
                == Some("plugin_package_too_large")
            {
                ExitCode::FAILURE
            } else {
                ExitCode::SUCCESS
            }
        }
        Err(code) => {
            let msg = match code {
                "version_conflict" => "Settings changed. Reload before trying again.",
                "global_rules_unreadable" => "The Clew global rules file could not be read.",
                "global_rules_invalid" => {
                    "Clew global rules must be valid UTF-8 text (at most 32 KiB, without NUL)."
                }
                "global_rules_protected" => {
                    "The Clew global rules path is not a regular editable file."
                }
                "global_rules_write_failed" => "The Clew global rules file could not be saved.",
                "global_rules_saved_reload" => {
                    "Clew saved the file but could not re-read the effective rules."
                }
                "thread_not_found" => "This thread is no longer available in the selected project.",
                "thread_active" => {
                    "A client owns this thread. Release it before changing its archive status."
                }
                "thread_not_archived" => {
                    "Only an archived conversation can be permanently deleted. Its state changed; reload the list."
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
                "protected_path" => "The selected location is not a valid managed Clew path.",
                "busy" => "Another process is saving configuration. Retry after it finishes.",
                "invalid_model_setup" => "Check the model, provider, protocol and limits.",
                "shared_service_confirmation" => {
                    "Other profiles use this service. Confirm its shared scope."
                }
                "protected_credential_unsupported" => {
                    "This OS does not have a Clew protected credential store."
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
                "plugin_package_too_large" => "The plugin package exceeds a source or size limit.",
                "plugin_github_login_required" => {
                    "Sign in to the built-in GitHub plugin to access this source."
                }
                "plugin_github_access_denied" => {
                    "Verify the repository and ref, and that the GitHub App can read its contents."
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
        ConversationCatalogError::ThreadNotArchived => "thread_not_archived",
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
    RepositoryBinding::for_history(path).map_err(|_| "invalid_project")
}
fn limit(value: Option<usize>) -> Result<usize, &'static str> {
    match value.unwrap_or(30) {
        n @ 1..=60 => Ok(n),
        _ => Err("invalid_limit"),
    }
}
async fn execute(root: &LocalDataRoot, req: Query) -> Reply {
    match req {
        Query::Language {
            preference,
            version,
        } => {
            use clew::application_settings::{LanguageController, SettingsStore, system_language};
            let store = SettingsStore::new(root.path(), None);
            let baseline = store.load().map_err(|_| "language_settings_unavailable")?;
            if let Some(value) = preference.as_deref() {
                if version.as_deref() != Some(baseline.version().as_str()) {
                    return Err("version_conflict");
                }
                // save compares original bytes under its lock. Never overwrite
                // a damaged/future or concurrently changed settings document.
                store.save(&baseline, value).map_err(|e| match e {
                    clew::application_settings::SettingsError::Conflict => "version_conflict",
                    _ => "language_settings_unavailable",
                })?;
            }
            let environment = std::env::var("CLEW_LANG").ok();
            let language = LanguageController::new(
                Some(root),
                preference.as_deref(),
                environment.as_deref(),
                &system_language::detect(),
            )
            .map_err(|_| "language_settings_unavailable")?;
            let saved = store.load().map_err(|_| "language_settings_unavailable")?;
            Ok(
                json!({"preference":saved.preference().unwrap_or("auto"),"locale":language.selection.locale.id(),"source":if preference.is_some() { "Selection".to_owned() } else {format!("{:?}",language.selection.source)},"version":saved.version(),"writable":true}),
            )
        }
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
        Query::ArchivedTitles {
            repo,
            query,
            after,
            limit: n,
        } => {
            if query.len() > 1024 || after.as_ref().is_some_and(|cursor| !cursor.valid()) {
                return Err("invalid_request");
            }
            let (threads, has_more) =
                catalog::archived_titles(root, &binding(&repo)?, &query, after.as_ref(), limit(n)?)
                    .map_err(error)?;
            Ok(json!({"threads":threads,"hasMore":has_more}))
        }
        Query::Search {
            repo,
            query,
            offset,
            limit: n,
        } => {
            if query.len() > 1024 {
                return Err("invalid_request");
            }
            let (threads, next, complete) = catalog::search(
                root,
                &binding(&repo)?,
                query.trim(),
                offset.unwrap_or(0),
                limit(n)?,
            )
            .map_err(error)?;
            Ok(json!({"threads":threads,"nextOffset":next,"complete":complete}))
        }
        Query::DeleteArchived { repo, id } => {
            let repo = binding(&repo)?;
            let path = catalog::selected_path(root, &repo, &id).map_err(error)?;
            let owner = ConversationCatalog::with_data_root(root, repo).map_err(error)?;
            let warning = owner.delete_archived(&path).map_err(error)?;
            Ok(json!({"deleted":true,"cleanupWarning":warning.is_some()}))
        }
        Query::PeerInbox { repo, thread } => {
            let repo = binding(&repo)?;
            let path = catalog::selected_path(root, &repo, &thread).map_err(error)?;
            if catalog::observed_archive_state(&path) != "active" {
                return Err("peer_thread_unavailable");
            }
            let journal = crate::peer_thread_journal::Journal::open(root.path())
                .map_err(|failure| failure.code())?;
            let mut items = journal.list_inbox(&thread).map_err(|failure| failure.code())?
                .into_iter().filter(|record| !record.dispatch.wake && record.dispatch.target_repo == repo.root())
                .rev().take(13).map(|record| {
                    let message = record.dispatch;
                    json!({"id":format!("peer:{}", message.id),"kind":"peer_thread",
                        "text":clip(&message.body,MAX_VISIBLE_TEXT),"source_thread_id":message.source_thread_id,
                        "source_title":message.source_title,"source_workspace":message.source_workspace,
                        "passive":true,"is_result":false})
                }).collect::<Vec<_>>();
            let more = items.len() > 12;
            items.truncate(12);
            Ok(json!({"items":items,"hasMore":more}))
        }
        Query::Read {
            repo,
            id,
            before,
            limit: n,
            before_edit_sequence,
        } => {
            let (s, path) = root_snapshot(root, &repo, &id)?;
            let ceiling = before_edit_sequence.map_or(Ok(s.entries.len()), |sequence| {
                if sequence == 0 || !s.entry_sequences.contains(&sequence) {
                    return Err("edit_cursor_unavailable");
                }
                Ok(s.entry_sequences.partition_point(|entry| *entry < sequence))
            })?;
            let end = before.unwrap_or(ceiling);
            if end > ceiling {
                return Err("invalid_cursor");
            }
            if end > s.entries.len() {
                return Err("invalid_cursor");
            }
            let from = end.saturating_sub(limit(n)?);
            let mut entries =
                crate::app_server::activity::history_page(&s.entries[..ceiling], from, end);
            for action in s
                .actions
                .iter()
                .filter(|action| (from..end).contains(&action.entry_index))
            {
                let row = &mut entries[action.entry_index - from];
                if let Some(anchor) = &action.edit_input {
                    row["editInput"] = json!(anchor);
                }
                if let Some(cutoff) = action.fork_cutoff {
                    row["forkCutoff"] = json!(cutoff);
                }
            }
            entries.retain(|entry| entry["kind"] != "command_activity");
            let working_model = (!s.working_model_selection_invalid)
                .then(|| {
                    s.working_model_selection
                        .as_ref()
                        .or(s.last_sampled_model_identity.as_ref())
                })
                .flatten()
                .and_then(|choice| {
                    let store = config_store(root, Some(&repo)).ok()?;
                    let cfg = store.load().ok()?.document.ok()?;
                    let settings = crate::app_config::AppConfig::from_document_text(&cfg).ok()?;
                    crate::model_runtime::resolve_thread_working_model(
                        &settings,
                        Some(store.path()),
                        choice,
                    )
                    .ok()
                    .map(|model| crate::model_management::desktop_working_model(&model))
                });
            Ok(
                json!({"entries":entries, "workingModel":working_model, "before":(from>0).then_some(from), "compatibilityWarning":s.compatibility_warning,"partialTail":s.partial_tail,
                "authority":"read_only_snapshot","sequence":s.sequence,
                "archiveState":catalog::observed_archive_state(&path),
                "occupied":clew::is_thread_occupied(&path),
                "forkOrigin":s.fork_origin().map(|(thread_id, cutoff)| json!({"threadId":thread_id,"cutoff":cutoff,"repositoryRoot":s.fork_source_repository}))}),
            )
        }
        Query::EditInput { repo, id, anchor } => {
            let repo = binding(&repo)?;
            let path = catalog::selected_path(root, &repo, &id).map_err(error)?;
            JsonlThreadStore::offline_edit_draft(&path, anchor.as_ref())
                .map(|draft| json!(draft))
                .map_err(|error| error.code())
        }
        Query::EditReceipt {
            repo,
            id,
            operation_id,
            input_id,
        } => {
            let repo = binding(&repo)?;
            let path = catalog::selected_path(root, &repo, &id).map_err(error)?;
            match JsonlThreadStore::offline_edit_receipt(&path, &operation_id, &input_id) {
                Ok(Some(result)) => Ok(
                    json!({"status":"committed","operationId":result.operation_id,"inputId":result.input_id,"sequence":result.sequence}),
                ),
                Ok(None) => Ok(json!({"status":"not_committed"})),
                Err(clew::EditError::PendingTurn | clew::EditError::Storage) => {
                    Ok(json!({"status":"unknown"}))
                }
                Err(error) => Err(error.code()),
            }
        }
        Query::Rewind { repo, id, request } => {
            let catalog = ConversationCatalog::open_existing(root, binding(&repo)?)
                .map_err(error)?
                .ok_or("thread_not_found")?;
            clew::rewind::service::handle(&catalog, &id, None, request)
                .map_err(|e| clew::rewind::service::error_code(&e))
        }
        Query::Worktree {
            repo,
            action,
            discard_ignored,
            id,
            thread,
            cutoff,
        } => Ok(
            match worktree_request(
                root,
                &repo,
                &action,
                id.as_deref(),
                thread.as_deref(),
                cutoff,
                discard_ignored,
            ) {
                Ok(value) => value,
                Err(message) => json!({"error":message}),
            },
        ),
        Query::ForkPoints { repo, id } => {
            let catalog = ConversationCatalog::open_existing(root, binding(&repo)?)
                .map_err(error)?
                .ok_or("thread_not_found")?;
            catalog
                .fork_points(&id, None)
                .map(|points| json!(points))
                .map_err(|error| error.code())
        }
        Query::Fork {
            repo,
            id,
            target_id,
            cutoff,
        } => {
            let catalog = ConversationCatalog::open_existing(root, binding(&repo)?)
                .map_err(error)?
                .ok_or("thread_not_found")?;
            catalog
                .fork_conversation(&id, &target_id, cutoff, None)
                .map(|outcome| json!(outcome))
                .map_err(|error| error.code())
        }
        Query::QueuedSteerReceipt {
            repo,
            id,
            runtime_session_id,
            turn,
            input_id,
        } => {
            let read = || {
                let valid_identity = |value: &str, limit| {
                    !value.trim().is_empty()
                        && !value.contains('\0')
                        && value.encode_utf16().count() <= limit
                };
                if turn == 0
                    || !valid_identity(&runtime_session_id, 256)
                    || !valid_identity(&input_id, 160)
                {
                    return None;
                }
                let repo = binding(&repo).ok()?;
                let path = catalog::selected_path(root, &repo, &id).ok()?;
                JsonlThreadStore::offline_user_input_recorded(
                    &path,
                    &repo,
                    &id,
                    &runtime_session_id,
                    turn,
                    &input_id,
                    MAX_SNAPSHOT_BYTES,
                )
                .ok()
            };
            let status = match read() {
                Some(true) => "recorded",
                Some(false) => "not_recorded",
                None => "uncertain",
            };
            Ok(json!({"status":status}))
        }
        Query::ImageAttachment {
            repo,
            id,
            ref_id,
            thumbnail,
        } => {
            let repo = binding(&repo)?;
            let path = catalog::selected_path(root, &repo, &id).map_err(error)?;
            let image = JsonlThreadStore::read_image_attachment(&path, &repo, &id, &ref_id)
                .map_err(|_| "image_unavailable")?;
            let image = if thumbnail {
                image.thumbnail().map_err(|error| error.code())?
            } else {
                image
            };
            Ok(json!({"sourceId":ref_id,"ref":image.reference(),"preview":image.data_url()}))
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
            let recent = usage
                .recent
                .iter()
                .map(|sample| {
                    json!({
                        "input": sample.billed_input_tokens().to_string(),
                        "cached": sample.cached_input_tokens.map(|v|v.to_string()),
                        "cacheWrite": sample.cache_write_input_tokens.map(|v|v.to_string()),
                        "output": sample.output_tokens.to_string(),
                        "changes": sample.context.as_ref().and_then(|c|c.changes.as_ref()),
                    })
                })
                .collect::<Vec<_>>();
            let context = usage.recent.back().and_then(|s|s.context.as_ref()).map(|c| json!({
                "rules": c.estimate.rules.to_string(), "tools": c.estimate.tools.to_string(),
                "images": c.estimate.images.to_string(), "history": c.estimate.history.to_string(),
            }));
            // Use decimal strings so even native u64 totals arrive losslessly.
            Ok(json!({
                "requests": usage.requests.to_string(),
                "input": usage.billed_input_tokens.to_string(),
                "cached": usage.cached_total().map(|v|v.to_string()),
                "cacheWrite": usage.cache_write_input_tokens.to_string(),
                "output": usage.output_tokens.to_string(),
                "last": last,
                "recent": recent,
                "context": context,
                "historyIncomplete": usage.history_incomplete,
                "partialTail": snapshot.partial_tail,
            }))
        }
        Query::SetSkillEnabled {
            repo,
            id,
            enabled,
            version,
        } => crate::desktop_extensions::set_skill_enabled(
            root,
            &exact_binding(&repo)?,
            &id,
            enabled,
            &version,
        ),
        Query::UseAutomaticBudget {
            repo,
            profile,
            version,
        } => model_setup::automatic_budget(root, repo.as_deref(), &version, &profile),
        Query::Skills { repo } => crate::desktop_extensions::skills(root, &binding(&repo)?),
        Query::ThreadPermission { repo, id } => {
            let repository = binding(&repo)?;
            let path = catalog::selected_path(root, &repository, &id).map_err(error)?;
            let mode = ThreadPermissionStore::observe_saved(&path, &repository, &id)
                .map_err(|_| "permission_unavailable")?;
            Ok(json!({"mode":mode}))
        }
        Query::ProjectFileCandidates {
            repo,
            query,
            include_ignored,
        } => project_file_candidates(root, &repo, &query, include_ignored.unwrap_or(false)),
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
        Query::ProjectMemory { repo, request } => {
            clew::project_memory::MemoryStore::new(root, &repo)?.execute(request, false)
        }
        Query::Verification {
            repo,
            thread,
            change,
        } => {
            let repository = binding(&repo)?;
            let manager =
                clew::verification::Verification::new(root.clone(), repository.root(), thread);
            Ok(json!(match change {
                Some(action) => manager.change(action).map_err(|e| match e.as_str() {
                    "version_conflict" => "version_conflict",
                    "busy" => "busy",
                    _ => "verification_configuration_invalid",
                })?,
                None => manager.view(),
            }))
        }
        Query::Hooks { repo, change } => {
            let repository = binding(&repo)?;
            let manager = clew::hooks::HookManager::new(root.clone(), repository.root());
            Ok(json!({"sources": match change {
                Some(action) => manager.change(action)?,
                None => manager.sources(),
            }}))
        }

        Query::PolicySnapshot => Ok(json!(
            clew::execpolicy::PolicyStore::new(root.path().join("rules")).snapshot()
        )),
        Query::ReadPolicyFile { name } => {
            let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
            Ok(match store.read_file(&name) {
                Ok(file) => json!({"file":file}),
                Err(problem) => json!({"problem":problem}),
            })
        }
        Query::SavePolicyFile {
            name,
            revision,
            content,
        } => {
            let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
            Ok(match store.save_file(&name, &revision, &content) {
                Ok(()) => json!({"snapshot":store.snapshot()}),
                Err(problem) => json!({"problem":problem}),
            })
        }
        Query::SetPolicyRule { id, enabled } => {
            let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
            store
                .set_enabled(&id, enabled)
                .map_err(|_| "policy_save_failed")?;
            Ok(json!(store.snapshot()))
        }
        Query::RemovePolicyRule { id } => {
            let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
            store.remove(&id).map_err(|_| "policy_save_failed")?;
            Ok(json!(store.snapshot()))
        }
        Query::GlobalRules => Ok(json!(clew::project_instructions::editor::read(root)?)),
        Query::SaveGlobalRules {
            version,
            content_base64,
        } => {
            use base64::{Engine, engine::general_purpose::STANDARD};
            let bytes = STANDARD
                .decode(content_base64)
                .map_err(|_| "global_rules_invalid")?;
            let content = std::str::from_utf8(&bytes).map_err(|_| "global_rules_invalid")?;
            Ok(json!(clew::project_instructions::editor::save(
                root, &version, content
            )?))
        }
        Query::SetProfile {
            repo,
            profile,
            version,
        } => settings(
            root,
            repo.as_deref(),
            Some((Setting::Profile(profile), version)),
        ),
        Query::PluginsSettings { repo } => {
            let store = config_store(root, repo.as_deref())?;
            crate::plugin_management::list(&store, root)
        }
        Query::PluginsWrite {
            repo,
            version,
            plugin_id,
            action,
            secret,
            options,
        } => {
            let store = config_store(root, repo.as_deref())?;
            crate::plugin_management::edit(
                &store,
                root,
                &version,
                &plugin_id,
                action,
                secret.as_deref(),
                options,
            )
        }
        Query::PluginsGhStatus {
            repo,
            mut excluded_repos,
            version,
            plugin_id,
        } => {
            // The Desktop host supplies paths canonicalized at registration.
            // These are only exclusion hints, not cwd or config authority, so
            // detached/missing project drives do not require any I/O here.
            excluded_repos.extend(repo.into_iter().filter(|path| path.is_absolute()));
            let store = config_store(root, None)?;
            crate::plugin_management::gh_status(&store, &version, &plugin_id, root, &excluded_repos)
                .await
        }
        Query::PluginsCheck {
            repo,
            mut excluded_repos,
            version,
            plugin_id,
        } => {
            excluded_repos.extend(repo.into_iter().filter(|path| path.is_absolute()));
            let store = config_store(root, None)?;
            crate::plugin_management::check(&store, root, &excluded_repos, &version, &plugin_id)
                .await
        }
        Query::PluginsCatalogList { repo } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::catalog::list(&store)
        }
        Query::PluginsCatalogAdd {
            repo,
            version,
            source,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::catalog::add(&store, root, &version, &source).await
        }
        Query::PluginsCatalogRefresh {
            repo,
            version,
            catalog_id,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::catalog::refresh(&store, root, &version, &catalog_id).await
        }
        Query::PluginsCatalogRemove {
            repo,
            version,
            catalog_id,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::catalog::remove(&store, &version, &catalog_id)
        }
        Query::PluginsCatalogSelect {
            repo,
            version,
            catalog_id,
            entry_id,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::catalog::select(&store, &version, &catalog_id, &entry_id)
        }
        Query::PluginsExternalRegistry { repo, url } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_registry(&store, &url).await
        }
        Query::PluginsExternalPreview {
            repo,
            version,
            source,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_preview(&store, root, &version, &source).await
        }
        Query::PluginsExternalInstall {
            repo,
            version,
            source,
            expected_id,
            expected_digest,
            tracked_reference,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_install(
                &store,
                root,
                &version,
                &source,
                &expected_id,
                &expected_digest,
                tracked_reference.as_deref(),
            )
            .await
        }
        Query::PluginsExternalUpdateStatus {
            repo,
            version,
            plugin_ids,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_update_status(&store, root, &version, &plugin_ids)
                .await
        }
        Query::PluginsExternalProbe {
            repo,
            version,
            plugin_id,
            server_id,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_probe(&store, root, &version, &plugin_id, &server_id)
                .await
        }
        Query::PluginsExternalSetTools {
            repo,
            version,
            plugin_id,
            server_id,
            enabled_tools,
            denied_tools,
        } => {
            let repo = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repo.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_set_tools(
                &store,
                root,
                &version,
                &plugin_id,
                &server_id,
                enabled_tools,
                denied_tools,
            )
            .await
        }
        Query::PluginsExternalAuth {
            repo,
            version,
            plugin_id,
            server_id,
            action,
            secret,
        } => {
            let repository = repo.as_deref().map(exact_binding).transpose()?;
            let store = config_store(root, repository.as_ref().map(RepositoryBinding::root))?;
            crate::plugin_management::external_edit_auth(
                &store,
                root,
                &version,
                &plugin_id,
                &server_id,
                action,
                secret.as_deref(),
            )
        }
        Query::PluginsPortableExport { repo, version } => {
            let store = config_store(root, repo.as_deref())?;
            crate::plugin_management::portable_export(&store, &version)
        }
        Query::PluginsPortablePreview {
            repo,
            version,
            content,
        } => {
            let store = config_store(root, repo.as_deref())?;
            crate::plugin_management::portable_preview(&store, root, &version, &content)
        }
        Query::PluginsPortableImport {
            repo,
            version,
            content,
        } => {
            let store = config_store(root, repo.as_deref())?;
            crate::plugin_management::portable_apply(&store, root, &version, &content)
        }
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

fn project_file_candidates(
    root: &LocalDataRoot,
    repo: &Path,
    query: &str,
    include_ignored: bool,
) -> Reply {
    use clew::file_search::{FileSearchError, MAXIMUM_QUERY_CHARACTERS};

    if query.chars().count() > MAXIMUM_QUERY_CHARACTERS
        || query
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace())
    {
        return Err("invalid_file_query");
    }
    if query.is_empty() {
        return Ok(json!({"status":"empty","items":[]}));
    }
    let repo = exact_binding(repo)?;
    let store = config_store(root, Some(repo.root()))?;
    let Ok(source) = crate::model_runtime::preview_file_search_source(repo, root, store.path())
    else {
        return Ok(json!({"status":"restricted","items":[]}));
    };
    let index = match source.scan_with_ignored(&TurnCancellation::new(), include_ignored) {
        Ok(index) => index,
        Err(FileSearchError::Repository(_)) => {
            return Ok(json!({"status":"restricted","items":[]}));
        }
        Err(FileSearchError::Cancelled) => return Ok(json!({"status":"failed","items":[]})),
    };
    let status = if index.truncated || index.ignore_rules_incomplete || index.skipped_entries > 0 {
        "limited"
    } else {
        "ready"
    };
    let items = index
        .search_desktop_mentions(query, 8)
        .into_iter()
        .map(|item| json!({"path":item.path, "isDirectory":item.is_directory}))
        .collect::<Vec<_>>();
    Ok(json!({"status":status, "items":items}))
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
    let s = JsonlThreadStore::read_display_snapshot(&path).map_err(|_| "history_unavailable")?;
    if s.thread_id != id || s.repository != repo || s.subagent_origin.is_some() {
        return Err("protected_path");
    }
    Ok((s, path))
}

// Historical child results contain this runtime-owned envelope. Only decode
// it after establishing provenance from the typed collaboration record.
#[derive(Deserialize)]
#[serde(tag = "status", rename_all = "snake_case", deny_unknown_fields)]
enum ChildFeedbackResult {
    Completed { content: String },
    Failed { error_code: String },
    Cancelled,
}

fn subagent_feedback(
    id: usize,
    message: &clew::collaboration_input::CollaborationMessage,
) -> Option<Value> {
    use clew::collaboration_input::CollaborationKind;
    let raw = message.content.as_str();
    let (text, feedback) = match message.kind {
        CollaborationKind::Message => (clip(raw, MAX_VISIBLE_TEXT), Some("message")),
        CollaborationKind::Result => match serde_json::from_str::<ChildFeedbackResult>(raw) {
            Ok(ChildFeedbackResult::Completed { content }) => {
                (clip(&content, MAX_VISIBLE_TEXT), Some("completed"))
            }
            Ok(ChildFeedbackResult::Failed { error_code }) => {
                (clip(&error_code, MAX_VISIBLE_TEXT), Some("failed"))
            }
            Ok(ChildFeedbackResult::Cancelled) => (raw.to_owned(), Some("cancelled")),
            Err(_) => (clip(raw, MAX_VISIBLE_TEXT), None),
        },
        CollaborationKind::Trigger | CollaborationKind::InitialTask => return None,
    };
    Some(json!({
        "id":format!("history:{id}"), "kind":"subagent_feedback",
        "text":text, "feedback":feedback
    }))
}

/// Return only the presentational projection, not internal model replay state,
/// prompts, credentials, or arbitrary JSONL payloads.
pub(crate) fn display(i: usize, e: &Entry) -> Value {
    if let Entry::PeerThreadMessage(input) = e {
        return json!({"id":format!("peer:{}",input.dispatch_id()),"kind":"peer_thread","text":clip(input.body(),MAX_VISIBLE_TEXT),
            "source_thread_id":input.source_thread_id(),"source_title":input.source_title(),
            "source_workspace":input.source_workspace(),"is_result":input.is_result()});
    }
    let (kind, text) = match e {
        Entry::UserMessage(t) => ("user", t.clone()),
        Entry::UserMessageWithImages { content, .. } => ("user", content.clone()),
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
        Entry::CollaborationMessage(m) => {
            if let Some(feedback) = subagent_feedback(i, m) {
                return feedback;
            }
            ("status", format!("Agent message: {}", m.content))
        }
        Entry::PeerThreadMessage(_) => unreachable!("projected without losing source metadata"),
        Entry::CommandActivity(_) => ("command_activity", String::new()),
        Entry::SessionBoundary { .. } => ("status", "Session opened".into()),
        Entry::TurnStarted { .. } => ("status", "Turn started".into()),
        Entry::TurnCompleted { .. } => ("status", "Turn completed".into()),
        Entry::TurnFailed { kind } => ("status", format!("Turn failed: {kind}")),
        Entry::TurnCancelled => ("status", "Turn cancelled".into()),
        Entry::Interrupted => ("status", "Interrupted".into()),
        Entry::CallOutcomeUnknown => ("status", "Tool outcome unknown".into()),
        Entry::CompactionCheckpoint { .. } => ("status", "Context compacted".into()),
    };
    let mut value =
        json!({"id":format!("history:{i}"),"kind":kind,"text":clip(&text,MAX_VISIBLE_TEXT)});
    if let Entry::UserMessageWithImages { attachments, .. } = e {
        value["attachments"] = json!(attachments);
    }
    let scope = match e {
        Entry::ToolCall(t) => Some((&t.session_id, t.turn_id)),
        Entry::AssistantProcessMessage {
            session_id,
            turn_id,
            ..
        } => Some((session_id, *turn_id)),
        _ => None,
    };
    if let Some((session, turn)) = scope {
        value["turnKey"] = json!(json!([session, turn]).to_string());
    }
    if let Entry::ToolCall(t) = e {
        value["text"] = json!(t.tool_name);
        if !t.session_id.is_empty()
            && let Some(step) = t.step_id
        {
            value["toolCallKey"] =
                json!(json!([t.session_id, t.turn_id, step, t.call_id.to_string()]).to_string());
        }
        if let Some(output) = &t.output {
            value["detail"] = json!(clip(output, 16384));
            if let Some(patch) = crate::app_server::activity::patch_details(&t.tool_name, output) {
                value["patch"] = patch;
            }
            // Only a successful, committed invocation of the platform-owned
            // tool may offer navigation. Main revalidates registration and ID.
            if !t.is_error
                && !t.outcome_unknown
                && matches!(t.tool_name.as_str(), "create_thread" | "message_thread")
                && let Some(target) = crate::peer_threads::tool_navigation(output)
            {
                value["peerTarget"] = target;
            }
        }
        value["error"] = json!(t.is_error);
        value["activity"] = json!({"state":if t.outcome_unknown {"unknown"}else if t.output.is_none(){"unknown"}else if t.is_error{"failure"}else{"success"},"arguments":clip(&t.arguments,4096),"approval":t.approval,"truncated":t.arguments.len()>4096||t.output.as_ref().is_some_and(|v|v.len()>16384)});
    }
    value
}
pub(crate) fn clip(s: &str, max: usize) -> String {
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
    settings_with_credentials(root, repo, change, &SystemCredentials)
}

fn settings_with_credentials(
    root: &LocalDataRoot,
    repo: Option<&Path>,
    change: Option<(Setting, String)>,
    vault: &impl CredentialStore,
) -> Reply {
    let store = config_store(root, repo)?;
    let base = store
        .load_unobserved()
        .map_err(|_| "settings_unavailable")?;
    let mut doc = base
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?
        .clone();
    let memory = desktop_model_memory(&doc, &store);
    let reference = crate::models_dev::read_reference(store.path());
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
                let settings = &doc.models.profiles[&profile];
                let actual = memory.as_ref().and_then(|memory| {
                    let service = &doc.models.services[&settings.service];
                    let catalog = scoped_desktop_catalog(
                        &store,
                        memory,
                        &doc,
                        &settings.service,
                        service,
                        vault,
                    )?;
                    catalog_model(catalog, &settings.model)
                });
                let choice = reasoning(&doc, &profile, actual, reference.as_ref())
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
        return view(&saved, &store, memory.as_ref(), vault);
    }
    view(&base, &store, memory.as_ref(), vault)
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
    CachedCatalog,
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

fn desktop_model_memory(doc: &ConfigFile, store: &ConfigStore) -> Option<ModelMemory> {
    doc.models
        .profiles
        .keys()
        .any(|id| {
            let profile = &doc.models.profiles[id];
            available(doc, id)
                && (!doc.models.services[&profile.service].backend.is_custom()
                    || doc
                        .models
                        .native_catalog_protocol(&profile.service)
                        .is_some())
        })
        .then(|| store.desktop_model_memory())
        .flatten()
}

fn scoped_desktop_catalog<'a>(
    store: &ConfigStore,
    memory: &'a ModelMemory,
    doc: &ConfigFile,
    id: &str,
    service: &ServiceSettings,
    vault: &impl CredentialStore,
) -> Option<&'a Catalog> {
    let protocol = doc.models.native_catalog_protocol(id);
    if !service.visible
        || (service.backend.is_custom() && protocol.is_none())
        || (service.backend == ServiceBackend::ChatgptSiwc
            && !matches!(service.auth, Authentication::SiwcAccount { .. }))
    {
        return None;
    }
    let catalog = memory.catalogs.get(id)?;
    // The native scope uses the registration for SIWC and the resolved
    // credential for SDKs. A configured reference alone cannot validate it.
    let mut scope = CatalogScope::of(service, vault).ok()?;
    scope.protocol = protocol;
    (catalog.scope == memory.catalog_scope(store.path(), id, &scope)).then_some(catalog)
}

fn catalog_model<'a>(catalog: &'a Catalog, id: &str) -> Option<&'a CatalogModel> {
    let mut matches = catalog.models.iter().filter(|model| model.id == id);
    let model = matches.next()?;
    matches.next().is_none().then_some(model)
}

fn compatible_reasoning(
    service: &ServiceSettings,
    profile: &ProfileSettings,
    policy: &ReasoningPolicy,
) -> bool {
    let Some(protocol) = profile.effective_protocol(service) else {
        return false;
    };
    if service.backend.is_google() {
        return protocol == ModelProtocol::GeminiGenerateContent
            && policy.effort().is_none_or(|level| {
                !level.is_empty()
                    && level.len() <= 32
                    && level
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
    }
    if service.backend == ServiceBackend::ChatgptSiwc {
        return protocol == ModelProtocol::Responses
            && policy.effort().is_none_or(|level| {
                !level.is_empty()
                    && level.len() <= 32
                    && level
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
            });
    }
    let provider = service.backend.provider();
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
    actual: Option<&CatalogModel>,
    reference: Option<&crate::models_dev::ModelsDevSnapshot>,
) -> (ReasoningSource, Vec<DesktopReasoningChoice>) {
    use crate::model_facts::{CatalogField, Support};
    use ReasoningPolicy::{Enabled, Off, ServiceDefault};
    use ServiceBackend::{ChatgptSiwc, Custom, MimoApiSdk, MimoTokenPlanSdk};
    let profile = &doc.models.profiles[id];
    let service = &doc.models.services[&profile.service];
    let configured_protocol = profile.effective_protocol_label(service);
    if configured_protocol == "anthropic_messages" {
        let capability =
            ModelManagement::capability_for_with_reference(service, profile, actual, reference);
        let source = if capability.anthropic_thinking.is_some() {
            ReasoningSource::CachedCatalog
        } else {
            ReasoningSource::Unknown
        };
        return (
            source,
            capability
                .native_anthropic_policies(profile.max_output_tokens)
                .into_iter()
                .map(DesktopReasoningChoice::new)
                .collect(),
        );
    }
    let default_only = || {
        let choices = if (service.backend.is_google() || profile.reasoning != ServiceDefault)
            && compatible_reasoning(service, profile, &ServiceDefault)
        {
            vec![DesktopReasoningChoice::new(ServiceDefault)]
        } else {
            Vec::new()
        };
        (ReasoningSource::Unknown, choices)
    };
    let evidence = crate::models_dev::lookup_from(reference, service.backend, &profile.model);
    if service.backend.provider().is_some()
        && (actual.is_some_and(|entry| {
            entry.metadata.thinking.state == Support::Unsupported
                || (entry.effort.is_none() && entry.has_issue(CatalogField::EffortLevels))
        }) || crate::model_metadata::project_with_reference(
            service,
            &profile.model,
            actual,
            evidence.as_ref(),
        )
        .applicability_for(configured_protocol)
            == Support::Unsupported)
    {
        return default_only();
    }
    let capability =
        ModelManagement::capability_for_with_reference(service, profile, actual, reference);
    if service.backend.is_google() && !capability.google_has_controls(profile.max_output_tokens) {
        return default_only();
    }
    let native = configured_protocol == "responses";
    let has_chat_switch = !native
        && (service
            .backend
            .provider()
            .and_then(|p| p.reasoning_dialect())
            .is_some()
            || service.reasoning.is_some());
    let mimo_switch = native && matches!(service.backend, MimoApiSdk | MimoTokenPlanSdk);
    let source = match service.backend {
        _ if crate::model_catalog::vertex_catalog::is_public_key_catalog(service) => {
            ReasoningSource::OfficialReference
        }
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
            if (backend.provider().is_some() || backend.is_google())
                && !mimo_switch
                && actual.and_then(|model| model.effort.as_ref()).is_some()
                && !capability.levels.is_empty() =>
        {
            ReasoningSource::CachedCatalog
        }
        backend
            if !matches!(backend, ChatgptSiwc | Custom)
                && capability.available
                && (!capability.levels.is_empty() || has_chat_switch || mimo_switch) =>
        {
            ReasoningSource::OfficialReference
        }
        _ => return default_only(),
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
        .iter()
        .cloned()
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
        .filter(|policy| {
            compatible_reasoning(service, profile, policy)
                && (!service.backend.is_google()
                    || capability
                        .native_google_thinking(policy, profile.max_output_tokens)
                        .is_ok())
        })
        .map(DesktopReasoningChoice::new)
        .collect();
    (source, choices)
}
#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
enum CredentialStatus {
    EnvMissing,
    Unverified,
    ProtectedConfigured,
    AdcConfigured,
    NotRequired,
    Unknown,
    SiwcReady,
    SiwcSignedOut,
    SiwcIdentityOnly,
    SiwcNeedsLogin,
    SiwcRefreshUncertain,
    SiwcUnavailable,
    SiwcUnsupported,
}

type CredentialStatuses<'a> = std::collections::BTreeMap<&'a str, CredentialStatus>;

fn credential_statuses<'a>(
    snapshot: &'a ConfigSnapshot,
    store: &ConfigStore,
) -> CredentialStatuses<'a> {
    let Ok(doc) = &snapshot.document else {
        return CredentialStatuses::new();
    };
    let accounts_root = crate::siwc_management::accounts_root(store.path());
    let mut account_statuses = std::collections::BTreeMap::new();
    doc.models
        .services
        .iter()
        .map(|(id, service)| {
            let status = match &service.auth {
                Authentication::SiwcAccount { registration } => *account_statuses
                    .entry(registration.as_str())
                    .or_insert_with(|| account_credential_status(&accounts_root, registration)),
                _ => credential_status(service),
            };
            (id.as_str(), status)
        })
        .collect()
}

fn account_credential_status(root: &Path, registration: &str) -> CredentialStatus {
    use clew::siwc_auth::{AuthErrorKind, ConnectionStatus, SiwcConnection};
    match SiwcConnection::stored_status(root, registration) {
        Ok(ConnectionStatus::Ready) => CredentialStatus::SiwcReady,
        Ok(ConnectionStatus::SignedOut) => CredentialStatus::SiwcSignedOut,
        Ok(ConnectionStatus::IdentityOnly) => CredentialStatus::SiwcIdentityOnly,
        Ok(ConnectionStatus::NeedsLogin) => CredentialStatus::SiwcNeedsLogin,
        Ok(ConnectionStatus::RefreshUncertain) => CredentialStatus::SiwcRefreshUncertain,
        Err(error) if error.kind == AuthErrorKind::UnsupportedPlatform => {
            CredentialStatus::SiwcUnsupported
        }
        Err(_) => CredentialStatus::SiwcUnavailable,
    }
}

fn credential_status(service: &ServiceSettings) -> CredentialStatus {
    match &service.auth {
        Authentication::GoogleAdc => CredentialStatus::AdcConfigured,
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
        // Bound account state is read once by credential_statuses above.
        Authentication::None
        | Authentication::LocalCredential { .. }
        | Authentication::SiwcAccount { .. } => CredentialStatus::Unknown,
    }
}

fn view(
    snapshot: &ConfigSnapshot,
    store: &ConfigStore,
    memory: Option<&ModelMemory>,
    vault: &impl CredentialStore,
) -> Reply {
    view_profiles(
        snapshot,
        store,
        memory,
        false,
        vault,
        &credential_statuses(snapshot, store),
    )
}

fn view_profiles(
    snapshot: &ConfigSnapshot,
    store: &ConfigStore,
    memory: Option<&ModelMemory>,
    include_hidden: bool,
    vault: &impl CredentialStore,
    credentials: &CredentialStatuses<'_>,
) -> Reply {
    let doc = snapshot
        .document
        .as_ref()
        .map_err(|_| "settings_unavailable")?;
    let mut catalogs = BTreeMap::new();
    let reference = crate::models_dev::read_reference(store.path());
    let service_labels = doc.models.service_labels();
    let profiles = doc
        .models
        .profiles
        .iter()
        .filter(|(id, _)| include_hidden || available(doc, id))
        .map(|(id, p)| {
            let service = &doc.models.services[&p.service];
            let actual = memory.and_then(|memory| {
                let catalog = catalogs.entry(p.service.as_str()).or_insert_with(|| {
                    scoped_desktop_catalog(store, memory, doc, &p.service, service, vault)
                });
                catalog.and_then(|catalog| catalog_model(catalog, &p.model))
            });
            let (reasoning_source, choices) = reasoning(doc, id, actual, reference.as_ref());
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
                "serviceLabel": service_labels[p.service.as_str()],
                "reasoning": p.reasoning, "reasoningLevels": levels,
                "reasoningChoices": choices, "reasoningSource": reasoning_source,
                "protocol": p.effective_protocol_label(service),
                "protocolChoice": p.protocol,
                "credentialStatus": credentials[p.service.as_str()],
                "contextWindowTokens":p.context_window_tokens,"maxOutputTokens":p.max_output_tokens,
                "imageInput":p.image_input,
                "toolImageInput":p.tool_image_input,
                "contextMode":p.context_mode,"compactThresholdMode":p.compact_threshold_mode,
            })
        })
        .collect::<Vec<_>>();
    let diagnostic = if !doc.models.profiles.keys().any(|id| available(doc, id)) {
        "no_visible_profile"
    } else {
        "configured"
    };
    let working = (!include_hidden)
        .then(|| {
            crate::model_management::ModelManagement::new_desktop(store.clone(), snapshot.clone())
                .selection(None)
                .ok()
                .flatten()
                .map(|m| crate::model_management::desktop_working_model(&m))
        })
        .flatten();
    Ok(json!({
        "profiles": profiles, "defaultProfile": doc.models.default_profile,
        "workingModel": working,
        "version": snapshot.desktop_revision(), "permission": doc.permissions.mode,
        "diagnostic": diagnostic,
    }))
}

#[cfg(test)]
mod subagent_feedback_tests {
    use super::*;
    use clew::collaboration_input::{CollaborationKind, CollaborationMessage, CollaborationSource};

    fn entry(kind: CollaborationKind, content: &str) -> Entry {
        Entry::CollaborationMessage(CollaborationMessage {
            id: "feedback-fixture".into(),
            source: CollaborationSource {
                thread_id: "child".into(),
                session_id: "child-session".into(),
                turn_id: Some(1),
            },
            kind,
            content: content.into(),
            trigger_ids: Vec::new(),
        })
    }

    #[test]
    fn only_durable_child_content_is_a_disclosure() {
        let body = "### Child report\n\n- Return the complete visible text.";
        let raw = json!({"status":"completed","content":body}).to_string();
        let result = display(4, &entry(CollaborationKind::Result, &raw));
        assert_eq!(result["id"], "history:4");
        assert_eq!(result["kind"], "subagent_feedback");
        assert_eq!(result["feedback"], "completed");
        assert_eq!(result["text"], body);
        let note = display(5, &entry(CollaborationKind::Message, &raw));
        assert_eq!(note["feedback"], "message");
        assert_eq!(note["text"], raw);
        assert_eq!(
            display(6, &entry(CollaborationKind::Trigger, &raw))["kind"],
            "status",
        );
        let lookalike = format!("Agent message: {raw}");
        assert_eq!(
            display(7, &Entry::UserMessage(lookalike.clone()))["kind"],
            "user"
        );
        assert_eq!(
            display(
                8,
                &Entry::AssistantMessage {
                    content: lookalike,
                    delivered: true
                }
            )["kind"],
            "assistant",
        );
    }

    #[test]
    fn failed_cancelled_and_malformed_results_do_not_invent_status_or_drop_detail() {
        let failed = display(
            0,
            &entry(
                CollaborationKind::Result,
                r#"{"status":"failed","error_code":"turn_failed"}"#,
            ),
        );
        assert_eq!(failed["feedback"], "failed");
        assert_eq!(failed["text"], "turn_failed");
        let cancelled = r#"{"status":"cancelled"}"#;
        let stopped = display(1, &entry(CollaborationKind::Result, cancelled));
        assert_eq!(stopped["feedback"], "cancelled");
        assert_eq!(stopped["text"], cancelled);
        for raw in [
            "<img src=x> malformed old receipt",
            r#"{"status":"completed","content":1}"#,
            r#"{"status":"completed","content":"body","other":"must remain visible"}"#,
        ] {
            let row = display(2, &entry(CollaborationKind::Result, raw));
            assert_eq!(row["kind"], "subagent_feedback");
            assert!(row["feedback"].is_null());
            assert_eq!(row["text"], raw);
        }
    }
}

#[cfg(test)]
mod reasoning_tests {
    use super::*;
    use clew::ModelAuth;

    #[test]
    fn native_google_all_levels_withdrawn_still_offers_explicit_service_default() {
        let doc: ConfigFile = serde_json::from_value(json!({"models":{
            "services":{"test":{"backend":"google_vertex","auth":{"type":"local_credential","reference":"fixture"}}},
            "profiles":{"test":{"service":"test","model":"gemini-4-neon","protocol":"gemini_generate_content",
                "reasoning":{"mode":"service_default"},"context_window_tokens":65536,
                "max_output_tokens":8192,"output_reserve_tokens":8192,"compact_threshold_tokens":40960}}
        }})).unwrap();
        let snapshot = crate::models_dev::parse_v2_catalog(
            &json!({"google-vertex":{"models":{
                "gemini-4-neon":{"capabilities":{"reasoning":{"supported":false}}}
            }}}),
            None,
            10,
        )
        .unwrap();
        let (_, choices) = reasoning(&doc, "test", None, Some(&snapshot));
        assert_eq!(choices.len(), 1);
        assert_eq!(choices[0].value, "service_default");
        assert_eq!(choices[0].policy, ReasoningPolicy::ServiceDefault);
    }

    #[test]
    fn desktop_sdk_directory_levels_beat_official_fallback_and_explicit_denials() {
        use crate::model_facts::{Evidence, Support};

        let mut doc: ConfigFile =
            serde_json::from_str(include_str!("../config.example.json")).unwrap();
        let profile = doc.models.profiles.get_mut("strata-responses").unwrap();
        profile.model = "gpt-6.1-sol".into();
        profile.reasoning = ReasoningPolicy::ServiceDefault;
        let service = doc.models.services.get_mut(&profile.service).unwrap();
        service.backend = ServiceBackend::OpenaiSdk;
        service.base_url.clear();
        let choices = |actual| {
            reasoning(&doc, "strata-responses", actual, None)
                .1
                .into_iter()
                .map(|choice| choice.value)
                .collect::<Vec<_>>()
        };
        let load = |levels| {
            crate::model_catalog::parse(&json!({"data":[
                {"id":"gpt-6.1-sol","effort":{"supported_levels":levels}}
            ]}))
            .unwrap()
            .remove(0)
        };
        let valid = load(json!(["high"]));
        let malformed = load(json!([]));
        let mut denied = valid.clone();
        denied.metadata.thinking = Evidence::new(Support::Unsupported, "test catalog");
        assert!(choices(None).contains(&"max".to_owned()));
        assert_eq!(choices(Some(&valid)), ["service_default", "high"]);
        assert!(choices(Some(&malformed)).is_empty());
        assert!(choices(Some(&denied)).is_empty());
    }

    #[test]
    fn desktop_sdk_choices_and_save_use_current_catalog_scope() {
        struct Vault<'a>(&'a str);
        impl CredentialStore for Vault<'_> {
            fn read(&self, reference: &str) -> Result<Option<String>, String> {
                assert_eq!(reference, "fixture-go-reference");
                Ok(Some(self.0.to_owned()))
            }
            fn create(&self, _: &str) -> Result<String, String> {
                panic!("settings never create credentials");
            }
            fn delete(&self, _: &str) -> Result<(), String> {
                panic!("settings never delete credentials");
            }
        }

        let base = std::env::temp_dir().join(crate::new_runtime_id("desktop-sdk-reasoning"));
        struct Cleanup(PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(base.clone());
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let root = LocalDataRoot::new(base.join("data"));
        fs::create_dir_all(root.path()).unwrap();
        let store = ConfigStore::new(root.config_path(), Some(&repo)).unwrap();
        let mut raw: Value = serde_json::from_str(include_str!("../config.example.json")).unwrap();
        raw["models"]["services"]["go"] = json!({
            "backend":"opencode_go",
            "auth":{"type":"local_credential","reference":"fixture-go-reference"}
        });
        let mut profile = raw["models"]["profiles"]["strata-responses"].clone();
        profile["service"] = json!("go");
        profile["model"] = json!("deepseek-v4.1-flash");
        profile["reasoning"] = json!({"mode":"service_default"});
        raw["models"]["profiles"]["go"] = profile;
        fs::write(store.path(), raw.to_string()).unwrap();
        let snapshot = store.load_unobserved().unwrap();
        let service = &snapshot.document.as_ref().unwrap().models.services["go"];
        let vault = Vault("fixture-go-key");
        let scope = CatalogScope::of(service, &vault).unwrap();
        let mut memory = ModelMemory::empty().unwrap();
        let catalog = crate::model_catalog::parse_go(&json!({"data":[
            {"id":"deepseek-v4.1-flash","capabilities":{"reasoning":{"supported":true,"effort":["low","high","max"]}}}
        ]})).unwrap();
        memory.catalogs.insert(
            "go".into(),
            Catalog {
                scope: memory.catalog_scope(store.path(), "go", &scope),
                models: catalog,
                updated_at_unix_seconds: None,
            },
        );
        fs::write(
            root.path().join("config.json.model-state.json"),
            memory.encode().unwrap(),
        )
        .unwrap();
        fs::write(
            root.path().join("config.json.model-cache.json"),
            memory.encode_cache().unwrap(),
        )
        .unwrap();

        let find = |snapshot: &Value| {
            snapshot["profiles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|profile| profile["id"] == "go")
                .unwrap()
                .clone()
        };
        let current = settings_with_credentials(&root, Some(&repo), None, &vault).unwrap();
        assert_eq!(find(&current)["reasoningSource"], "cached_catalog");
        assert_eq!(
            find(&current)["reasoningLevels"],
            json!(["low", "high", "max"])
        );
        assert!(!current.to_string().contains("fixture-go-key"));
        let set_level = |settings: &Value, level: &str, vault: &Vault| {
            settings_with_credentials(
                &root,
                Some(&repo),
                Some((
                    Setting::Reasoning {
                        profile: "go".into(),
                        effort: level.into(),
                    },
                    settings["version"].as_str().unwrap().to_owned(),
                )),
                vault,
            )
        };
        assert_eq!(
            set_level(&current, "medium", &vault),
            Err("undeclared_effort")
        );
        let saved = set_level(&current, "max", &vault).unwrap();
        assert_eq!(
            find(&saved)["reasoning"],
            json!({"mode":"enabled","effort":"max"})
        );
        let rotated = Vault("fixture-rotated-key");
        let stale = settings_with_credentials(&root, Some(&repo), None, &rotated).unwrap();
        assert_eq!(find(&stale)["reasoningSource"], "unknown");
        assert_eq!(find(&stale)["reasoningLevels"], json!([]));
        assert_eq!(set_level(&stale, "low", &rotated), Err("undeclared_effort"));
        let fallback = set_level(&stale, "service_default", &rotated).unwrap();
        assert_eq!(
            find(&fallback)["reasoning"],
            json!({"mode":"service_default"})
        );
    }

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
            protocol: None,
            backend: service.backend,
            endpoint: service.effective_url().to_owned(),
            auth_source: service.auth.clone(),
            auth: ModelAuth::None,
            accounts_root: None,
            vertex: None,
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
        // SIWC's protected-store implementation now works cross-platform.
        let unready = "siwc_signed_out";
        assert_eq!(find(&first)["credentialStatus"], unready);
        let setup = model_setup::inspect(&root, Some(&repo)).unwrap();
        assert_eq!(find(&setup)["credentialStatus"], unready);
        let account = setup["services"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["id"] == "acct")
            .unwrap();
        assert_eq!(account["credentialStatus"], unready);
        assert_eq!(account["connected"], false);
        assert!(!crate::siwc_management::accounts_root(store.path()).exists());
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

#[cfg(test)]
mod user_image_metadata_tests {
    use super::*;
    use clew::user_image::ImageAttachmentRef;

    #[test]
    fn history_image_projection_is_only_small_owned_metadata() {
        let reference = ImageAttachmentRef {
            id: "a".repeat(64),
            mime: "image/png".into(),
            width: 2,
            height: 1,
            byte_len: 80,
        };
        let value = display(
            3,
            &Entry::UserMessageWithImages {
                content: "look at this".into(),
                attachments: vec![reference.clone()],
            },
        );
        assert_eq!(value["kind"], "user");
        assert_eq!(value["text"], "look at this");
        assert_eq!(value["attachments"], json!([reference]));
        assert!(value.get("preview").is_none());
        assert!(!value.to_string().contains("base64"));
        assert!(
            display(4, &Entry::UserMessage("old text".into()))
                .get("attachments")
                .is_none()
        );
    }

    #[test]
    fn explicit_image_read_takes_ids_not_a_path_or_uri() {
        assert!(serde_json::from_value::<Query>(json!({"op":"imageAttachment","repo":"/fixture","id":"thread","refId":"a".repeat(64)})).is_ok());
        assert!(serde_json::from_value::<Query>(json!({"op":"imageAttachment","repo":"/fixture","id":"thread","path":"/private/data"})).is_err());
        assert!(serde_json::from_value::<Query>(json!({"op":"imageAttachment","repo":"/fixture","id":"thread","refId":"a".repeat(64),"url":"file:///private/data"})).is_err());
    }
}

#[cfg(test)]
mod queued_steer_receipt_tests {
    use super::*;

    struct Fixture {
        _temp: tempfile::TempDir,
        root: LocalDataRoot,
        repo: RepositoryBinding,
        other_repo: RepositoryBinding,
        path: PathBuf,
    }

    impl Fixture {
        fn new() -> Self {
            let temp = tempfile::tempdir().unwrap();
            let repo = temp.path().join("project");
            let other_repo = temp.path().join("other");
            fs::create_dir(&repo).unwrap();
            fs::create_dir(&other_repo).unwrap();
            let repo = RepositoryBinding::new(repo).unwrap();
            let other_repo = RepositoryBinding::new(other_repo).unwrap();
            let root = LocalDataRoot::new(temp.path().join("state"));
            let catalog = ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
            let thread = catalog.create("queue-thread").unwrap();
            let path = thread.path().to_path_buf();
            drop(thread);
            Self {
                _temp: temp,
                root,
                repo,
                other_repo,
                path,
            }
        }

        fn append(&self, bytes: &[u8]) {
            fs::OpenOptions::new()
                .append(true)
                .open(&self.path)
                .unwrap()
                .write_all(bytes)
                .unwrap();
        }

        fn record(&self, sequence: u64, event: Value) {
            let mut scope = json!({
                "schema_version":1,
                "thread_id":"queue-thread",
                "session_id":"original-runtime",
                "turn_id":4,
                "sequence":sequence,
            });
            scope
                .as_object_mut()
                .unwrap()
                .extend(event.as_object().unwrap().clone());
            self.append(format!("{scope}\n").as_bytes());
        }

        fn start(&self) {
            self.record(2, json!({"event":"turn_started"}));
            self.record(
                3,
                json!({"event":"user_message_submitted","input_id":"first-input","content":"same text"}),
            );
        }

        fn lock_path(&self) -> PathBuf {
            let mut path = self.path.as_os_str().to_os_string();
            path.push(".lock");
            path.into()
        }

        async fn status(
            &self,
            repo: &RepositoryBinding,
            session: &str,
            turn: u64,
            input: &str,
        ) -> Value {
            let query: Query = serde_json::from_value(json!({
                "op":"queuedSteerReceipt",
                "repo":repo.root(),
                "id":"queue-thread",
                "runtimeSessionId":session,
                "turn":turn,
                "inputId":input,
            }))
            .unwrap();
            execute(&self.root, query).await.unwrap()
        }
    }

    #[tokio::test]
    async fn exact_thread_session_turn_and_input_includes_skill_submissions() {
        let f = Fixture::new();
        f.start();
        f.record(4, json!({
            "event":"skill_user_message_submitted","input_id":"steer-id","content":"same text",
            "selections":[{"id":"synthetic/SKILL.md","name":"synthetic","description":"fixture","allow_implicit_invocation":false}],
        }));
        f.record(5, json!({"event":"turn_completed"}));
        assert_eq!(
            f.status(&f.repo, "original-runtime", 4, "steer-id").await,
            json!({"status":"recorded"}),
        );
        assert_eq!(
            f.status(&f.repo, "original-runtime", 4, "first-input")
                .await,
            json!({"status":"recorded"}),
        );
        for (session, turn, input) in [
            ("new-runtime", 4, "steer-id"),
            ("original-runtime", 5, "steer-id"),
            ("original-runtime", 4, "same text"),
        ] {
            assert_eq!(
                f.status(&f.repo, session, turn, input).await,
                json!({"status":"not_recorded"}),
            );
        }
        assert_eq!(
            f.status(&f.other_repo, "original-runtime", 4, "steer-id")
                .await,
            json!({"status":"uncertain"}),
        );
    }

    #[tokio::test]
    async fn settled_file_with_interrupted_scope_proves_absence_only_after_writer_releases() {
        let f = Fixture::new();
        f.start();
        let lock = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(f.lock_path())
            .unwrap();
        lock.try_lock().unwrap();
        for input in ["steer-id", "first-input"] {
            assert_eq!(
                f.status(&f.repo, "original-runtime", 4, input).await,
                json!({"status":"uncertain"}),
            );
        }
        drop(lock);
        let bytes = fs::read(&f.path).unwrap();
        assert_eq!(
            f.status(&f.repo, "original-runtime", 4, "steer-id").await,
            json!({"status":"not_recorded"}),
        );
        assert_eq!(fs::read(&f.path).unwrap(), bytes);
        fs::remove_file(f.lock_path()).unwrap();
        assert_eq!(
            f.status(&f.repo, "original-runtime", 4, "first-input")
                .await,
            json!({"status":"recorded"}),
        );
        assert_eq!(fs::read(&f.path).unwrap(), bytes);
        assert!(!f.lock_path().exists());
    }

    #[tokio::test]
    async fn recoverable_tail_preserves_committed_receipts_without_modifying_storage() {
        for tail in [b"{partial".as_slice(), b"{invalid}\n"] {
            let f = Fixture::new();
            f.start();
            f.append(tail);
            let bytes = fs::read(&f.path).unwrap();
            for (input, status) in [("first-input", "recorded"), ("steer-id", "not_recorded")] {
                assert_eq!(
                    f.status(&f.repo, "original-runtime", 4, input).await,
                    json!({"status":status}),
                );
            }
            assert_eq!(fs::read(&f.path).unwrap(), bytes);
        }
    }
}

#[cfg(test)]
mod archived_title_tests {
    use super::*;
    use std::{
        fs::FileTimes,
        time::{Duration, UNIX_EPOCH},
    };

    struct Fixture {
        _home: tempfile::TempDir,
        root: LocalDataRoot,
        repo: RepositoryBinding,
        catalog: ConversationCatalog,
    }

    impl Fixture {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            let path = home.path().join("repository");
            fs::create_dir(&path).unwrap();
            let repo = RepositoryBinding::new(path).unwrap();
            let root = LocalDataRoot::new(home.path().join("store"));
            let catalog = ConversationCatalog::with_data_root(&root, repo.clone()).unwrap();
            Self {
                _home: home,
                root,
                repo,
                catalog,
            }
        }

        fn thread(
            &self,
            id: &str,
            title: Option<&str>,
            prefix: Option<&str>,
            archived: bool,
            ms: u64,
        ) -> PathBuf {
            let thread = self.catalog.create(id).unwrap();
            let path = thread.path().to_path_buf();
            drop(thread);
            if let Some(prefix) = prefix {
                let mut f = fs::OpenOptions::new().append(true).open(&path).unwrap();
                f.write_all(prefix.as_bytes()).unwrap();
            }
            if let Some(title) = title {
                self.catalog.rename(&path, title).unwrap();
            }
            if archived {
                self.catalog.archive(&path).unwrap();
            }
            fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_times(FileTimes::new().set_modified(UNIX_EPOCH + Duration::from_millis(ms)))
                .unwrap();
            path
        }

        async fn page(&self, needle: &str, size: usize, after: Option<Value>) -> Value {
            let request = json!({
                "op":"archivedTitles",
                "repo":self.repo.root(),
                "query":needle,
                "limit":size,
                "after":after
            });
            execute(
                &self.root,
                serde_json::from_value(request).expect("archived title operation"),
            )
            .await
            .unwrap()
        }
    }

    fn ids(value: &Value) -> Vec<&str> {
        value["threads"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["id"].as_str().unwrap())
            .collect()
    }

    #[tokio::test]
    async fn streams_archive_titles_and_uses_an_exact_total_order_cursor() {
        let f = Fixture::new();
        for (id, ms) in [
            ("new", 5000),
            ("same-c", 4000),
            ("same-a", 4000),
            ("same-b", 4000),
            ("old", 3000),
        ] {
            f.thread(id, None, None, true, ms);
        }
        f.thread("active", Some("same-a"), None, false, 6000);
        let first = f.page("", 2, None).await;
        assert_eq!(ids(&first), ["new", "same-a"]);
        assert_eq!(first["threads"][1]["updatedAt"], 4000);
        assert_eq!(first["hasMore"], true);
        let after = |include_equal| {
            Some(json!({"updatedAt":4000, "id":"same-b", "includeEqual":include_equal}))
        };
        let include = f.page("", 2, after(true)).await;
        assert_eq!(ids(&include), ["same-b", "same-c"]);
        let exclude = f.page("", 2, after(false)).await;
        assert_eq!(ids(&exclude), ["same-c", "old"]);
        assert_eq!(exclude["hasMore"], false);
        fs::remove_file(catalog::selected_path(&f.root, &f.repo, "same-b").unwrap()).unwrap();
        let removed = f.page("", 2, after(true)).await;
        assert_eq!(
            ids(&removed),
            ["same-c", "old"],
            "a removed cursor still orders the survivors"
        );
    }

    #[tokio::test]
    async fn filters_the_display_title_before_paging_without_searching_full_prompts() {
        let f = Fixture::new();
        for i in 0..65 {
            f.thread(
                &format!("newer-{i:02}"),
                Some("Not relevant"),
                None,
                true,
                6000 + i,
            );
        }
        f.thread("matched", Some("ＦＯＯ Ｂａｒ"), None, true, 5000);
        f.thread("older-match", Some("foo bar again"), None, true, 4500);
        let record = |body: &str| format!("{}\n", json!({"event":"user_message","content":body}));
        f.thread(
            "display-cap",
            None,
            Some(&record(&format!("{}hidden only here", "x".repeat(112)))),
            true,
            4900,
        );
        let deep = format!(
            "{}{}",
            record(&" ".repeat(25 * 1024)),
            record("beyond title budget")
        );
        f.thread("read-cap", None, Some(&deep), true, 4800);
        f.thread("active-hit", Some("foo bar"), None, false, 5100);
        let found = f.page("\u{feff}fOo bar\u{3000}", 1, None).await;
        assert_eq!(ids(&found), ["matched"]);
        assert_eq!(found["threads"][0]["title"], "ＦＯＯ Ｂａｒ");
        assert_eq!(found["hasMore"], true);
        let next = f
            .page(
                "foo bar",
                1,
                Some(json!({
                    "updatedAt":5000, "id":"matched", "includeEqual":false
                })),
            )
            .await;
        assert_eq!(ids(&next), ["older-match"]);
        assert_eq!(next["hasMore"], false);
        assert!(ids(&f.page("hidden only here", 12, None).await).is_empty());
        assert!(ids(&f.page("beyond title budget", 12, None).await).is_empty());
        let fallback = f.page("read-cap", 1, None).await;
        assert_eq!(ids(&fallback), ["read-cap"]);
        assert_eq!(fallback["threads"][0]["title"], "read-cap");
    }

    #[tokio::test]
    async fn future_archive_metadata_is_readable_but_unreadable_and_foreign_roots_are_not() {
        use clew::subagent_context::{ForkHistory, SubagentOrigin};
        let f = Fixture::new();
        let known = f.thread("known", Some("Known display title"), None, true, 2500);
        let part = known.parent().unwrap();
        let future = f.thread("future-marker", None, None, true, 7100);
        let marker = |id: &str, version| {
            json!({"version":version,"thread_id":id,"archived":true}).to_string()
        };
        fs::write(
            future.with_extension("archive.json"),
            marker("future-marker", 2),
        )
        .unwrap();
        let other_root = f.repo.root().parent().unwrap().join("different-project");
        fs::create_dir(&other_root).unwrap();
        let other_repo = RepositoryBinding::new(other_root).unwrap();
        let other_catalog =
            ConversationCatalog::with_data_root(&f.root, other_repo.clone()).unwrap();
        let other = other_catalog.create("foreign").unwrap();
        let other_path = other.path().to_path_buf();
        drop(other);
        other_catalog.archive(&other_path).unwrap();
        // A valid-looking header in the wrong partition does not belong here.
        let misplaced = part.join("foreign.jsonl");
        fs::copy(&other_path, &misplaced).unwrap();
        fs::write(
            misplaced.with_extension("archive.json"),
            marker("foreign", 1),
        )
        .unwrap();

        let child = part.join("child.jsonl");
        drop(
            JsonlThreadStore::create_subagent(
                &child,
                "child",
                &f.repo,
                SubagentOrigin::from_history("known", "Synthetic child", ForkHistory::None, &[])
                    .unwrap(),
            )
            .unwrap(),
        );
        fs::write(child.with_extension("archive.json"), marker("child", 1)).unwrap();
        let damaged = part.join("damaged.jsonl");
        fs::write(&damaged, b"incomplete header").unwrap();
        fs::write(damaged.with_extension("archive.json"), marker("damaged", 1)).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let symlink_path = part.join("shortcut.jsonl");
            symlink(&other_path, &symlink_path).unwrap();
            fs::write(
                symlink_path.with_extension("archive.json"),
                marker("shortcut", 1),
            )
            .unwrap();
            let no_read = f.thread("unreadable", None, None, true, 1900);
            fs::set_permissions(&no_read, fs::Permissions::from_mode(0)).unwrap();
            // A privileged test runner can still read mode 000; keep its
            // other invalid-record checks independent of that OS privilege.
            if fs::File::open(&no_read).is_ok() {
                fs::remove_file(&no_read).unwrap();
            }
        }

        let result = f.page("", 60, None).await;
        assert_eq!(ids(&result), ["future-marker", "known"]);
        assert_eq!(
            result["hasMore"], false,
            "invalid candidates don't count as a next result"
        );
        assert_eq!(result["threads"][1]["title"], "Known display title");
        let other = execute(
            &f.root,
            serde_json::from_value(json!({
                "op":"archivedTitles","repo":other_repo.root(),"query":""
            }))
            .unwrap(),
        )
        .await
        .unwrap();
        assert_eq!(ids(&other), ["foreign"]);
    }

    #[tokio::test]
    async fn rejects_invalid_requests_without_scanning_a_project() {
        let f = Fixture::new();
        for (fields, expected) in [
            (json!({"query":"界".repeat(342)}), "invalid_request"),
            (json!({"limit":61}), "invalid_limit"),
            (json!({"limit":0}), "invalid_limit"),
            (json!({"repo":"relative"}), "invalid_project"),
            (
                json!({"after":{"updatedAt":4,"id":"../outside","includeEqual":true}}),
                "invalid_request",
            ),
        ] {
            let mut request = json!({"op":"archivedTitles","repo":f.repo.root(),"query":""});
            request
                .as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            assert_eq!(
                execute(&f.root, serde_json::from_value(request).unwrap()).await,
                Err(expected),
            );
        }
        assert!(
            serde_json::from_value::<Query>(json!({
                "op":"archivedTitles","repo":f.repo.root(),"query":"",
                "after":{"updatedAt":4,"id":"unknown","includeEqual":true,"repo":"other"}
            }))
            .is_err()
        );
    }
}

#[cfg(test)]
mod policy_management_tests {
    use super::*;
    #[tokio::test]
    async fn desktop_policy_management_works_without_a_repository_or_live_session() {
        let directory = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(directory.path());
        let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
        store.save_prefix(&["npm".into(), "test".into()]).unwrap();
        let value = execute(&root, Query::PolicySnapshot).await.unwrap();
        let id = value["rules"][0]["id"].as_str().unwrap().to_owned();
        let disabled = execute(
            &root,
            Query::SetPolicyRule {
                id: id.clone(),
                enabled: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(disabled["rules"][0]["enabled"], false);
        let enabled = execute(
            &root,
            Query::SetPolicyRule {
                id: id.clone(),
                enabled: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(enabled["rules"][0]["enabled"], true);
        let removed = execute(&root, Query::RemovePolicyRule { id })
            .await
            .unwrap();
        assert_eq!(removed["rules"], json!([]));
    }
    #[tokio::test]
    async fn desktop_policy_source_editor_validates_and_reloads_arbitrary_prefixes() {
        use clew::execpolicy::Decision;
        let directory = tempfile::tempdir().unwrap();
        let root = LocalDataRoot::new(directory.path());
        let store = clew::execpolicy::PolicyStore::new(root.path().join("rules"));
        let name = "manual.rules".to_owned();
        let open = || Query::ReadPolicyFile { name: name.clone() };
        let first = execute(&root, open()).await.unwrap();
        let revision = first["file"]["revision"].as_str().unwrap();
        let save = |revision: &str, content: &str| Query::SavePolicyFile {
            name: name.clone(),
            revision: revision.to_owned(),
            content: content.to_owned(),
        };
        let argv = ["rm".to_owned(), "fixture".to_owned()];
        let allow = "prefix_rule(pattern=['rm'],decision='allow')";
        let prompt = "prefix_rule(pattern=['rm'],decision='prompt')";
        let forbid = "prefix_rule(pattern=['rm'],decision='forbidden')";
        assert_eq!(
            execute(&root, save(revision, allow)).await.unwrap()["snapshot"]["rules"][0]["decision"],
            "allow"
        );
        assert_eq!(
            store.snapshot().evaluate(&argv, Decision::Prompt).decision,
            Decision::Allow
        );
        let current = execute(&root, open()).await.unwrap();
        let current_rev = current["file"]["revision"].as_str().unwrap();
        assert_eq!(current["file"]["content"], allow);
        assert!(
            execute(&root, save(current_rev, "prefix_rule(!"))
                .await
                .unwrap()["problem"]
                .is_string()
        );
        assert!(execute(&root, save(revision, prompt)).await.unwrap()["problem"].is_string());
        assert_eq!(store.read_file(&name).unwrap().content, allow);
        assert_eq!(
            execute(&root, save(current_rev, prompt)).await.unwrap()["snapshot"]["rules"][0]["decision"],
            "prompt"
        );
        assert_eq!(
            store.snapshot().evaluate(&argv, Decision::Allow).decision,
            Decision::Prompt
        );
        let current = execute(&root, open()).await.unwrap();
        assert_eq!(
            execute(
                &root,
                save(current["file"]["revision"].as_str().unwrap(), forbid)
            )
            .await
            .unwrap()["snapshot"]["rules"][0]["decision"],
            "forbidden"
        );
        assert_eq!(
            store.snapshot().evaluate(&argv, Decision::Allow).decision,
            Decision::Forbidden
        );
    }
}

fn worktree_request(
    root: &LocalDataRoot,
    repo: &Path,
    action: &str,
    id: Option<&str>,
    thread: Option<&str>,
    cutoff: Option<u64>,
    discard_ignored: bool,
) -> Result<Value, String> {
    use clew::worktrees::ManagedWorktree;
    if matches!(action, "create" | "fork") {
        let owner = crate::new_runtime_id("fork");
        let mut record = ManagedWorktree::create(root, repo, &owner)?;
        if action == "fork" {
            let run = || -> Result<(), String> {
                let catalog = ConversationCatalog::with_data_root(
                    root,
                    RepositoryBinding::new(repo).map_err(|e| format!("{e:?}"))?,
                )
                .map_err(|e| format!("{e:?}"))?;
                let destination = ConversationCatalog::with_data_root(
                    root,
                    RepositoryBinding::new(&record.path).map_err(|e| format!("{e:?}"))?,
                )
                .map_err(|e| format!("{e:?}"))?;
                catalog
                    .fork_conversation_into(
                        &destination,
                        thread.ok_or("source thread required")?,
                        &owner,
                        cutoff,
                        None,
                    )
                    .map_err(|e| e.code().to_owned())?;
                Ok(())
            };
            if let Err(error) = run() {
                let _ = record.cleanup();
                return Err(error);
            }
        }
        return Ok(
            json!({"worktree":record,"threadId": if action=="fork" {Some(owner)} else {None}}),
        );
    }
    let current = ManagedWorktree::for_path(repo)?;
    // Desktop must restore cwd before spawning the core; only explicit open
    // reaches this internal operation. History/list reads remain read-only.
    if action == "ensure" {
        let mut record = current.ok_or("Workspace unavailable")?;
        record.ensure_checkout()?;
        return Ok(json!({"current": record}));
    }
    if action == "current" {
        return Ok(json!({"current":current}));
    }
    let source = current
        .as_ref()
        .map_or(repo, |record| record.source.as_path());
    let records = ManagedWorktree::list(root, source)?;
    if action == "list" {
        return Ok(json!({"current":current,"worktrees":records}));
    }
    let mut record = records
        .into_iter()
        .find(|record| Some(record.id.as_str()) == id)
        .ok_or("Unknown managed worktree")?;
    match action {
        "diff" => Ok(json!(record.view()?)),
        "merge" => Ok(json!(record.merge(source)?)),
        "cleanup" => Ok(json!({"cleaned":record.cleanup_with_ignored(discard_ignored)?})),
        _ => Err("Unknown worktree action".into()),
    }
}
