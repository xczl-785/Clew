use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use clew::i18n::{LocaleSnapshot, messages};
use clew::mcp::oauth::github_device;
use clew::{
    AgentLimits, ConversationArchiveFilter, ConversationCatalog, ConversationCatalogError,
    JsonlThreadStore, RepositoryBinding, TokenContextPolicy,
};
use clew::{local_data_root::LocalDataRoot, logging};
#[cfg(test)]
mod skills_live_check;
use model_management::{DEBUG_OUTPUT_RESERVE_TOKENS, apply_debug_model};
use serde_json::json;
use tracing::Instrument;

mod access_diagnostics;
mod app_config;
mod app_server;
mod application_host;
mod config_store;
mod conversation_title;
mod credentials;
mod desktop_data;
mod desktop_extensions;
mod desktop_image_input;
mod eval_harness;
mod file_completion_ui;

#[cfg(test)]
mod live_reasoning_tests;
mod mcp_auth;
mod mcp_cli;
mod mcp_management;
mod model_budget;
mod model_capabilities;
mod model_catalog;
mod model_facts;
mod model_management;
mod model_memory;
mod model_metadata;
mod model_probe;
mod model_runtime;
mod models_dev;
mod peer_thread_desktop;
mod peer_thread_journal;
mod plugin_management;
mod plugin_portable;
// The binary shares the library’s file mechanics, but only imports atomic replacement.
mod peer_threads;
mod runtime_entry;
mod siwc_management;
#[allow(
    dead_code,
    reason = "binary uses a subset of shared state file helpers"
)]
mod state_files;
mod subagent_tools;
mod tui;
mod turn_model;

const MODEL_RETRY_ATTEMPTS: u8 = 3;
const MODEL_RETRY_INITIAL_BACKOFF: Duration = Duration::from_secs(1);
// Independent serialization/memory safety gate. Context compaction uses the
// token profile below rather than this canonical JSON byte scale.
const REQUEST_SIZE_SAFETY_LIMIT_BYTES: usize = 16 * 1024 * 1024;
const AUTO_COMPACT_THRESHOLD_BYTES: usize = REQUEST_SIZE_SAFETY_LIMIT_BYTES * 80 / 100;
#[cfg(test)]
const MODEL_CONTEXT_WINDOW_TOKENS: u64 = 1_000_000;
#[cfg(test)]
const MODEL_OUTPUT_RESERVE_TOKENS: u64 = 64 * 1024;
#[cfg(test)]
const AUTO_COMPACT_THRESHOLD_TOKENS: u64 = 800_000;
const DEBUG_CONTEXT_WINDOW_TOKENS: u64 = 64 * 1024;
const DEBUG_AUTO_COMPACT_THRESHOLD_TOKENS: u64 = 50 * 1024;

#[cfg(test)]
fn execution_limits(config: &app_config::AppConfig, debug_compact: bool) -> AgentLimits {
    let selected = app_config::AppConfig::parse(include_str!("../config.example.json"))
        .unwrap()
        .resolve_model(Some("strata"))
        .unwrap();
    execution_limits_for_model(config, debug_compact, &selected)
}

fn execution_limits_for_model(
    config: &app_config::AppConfig,
    debug_compact: bool,
    model: &app_config::ResolvedModel,
) -> AgentLimits {
    let (context_window, output_reserve, compact_threshold) = if debug_compact {
        (
            model.context_window_tokens.min(DEBUG_CONTEXT_WINDOW_TOKENS),
            model.output_reserve_tokens.min(DEBUG_OUTPUT_RESERVE_TOKENS),
            model
                .compact_threshold_tokens
                .min(DEBUG_AUTO_COMPACT_THRESHOLD_TOKENS),
        )
    } else {
        (
            model.context_window_tokens,
            model.output_reserve_tokens,
            model.compact_threshold_tokens,
        )
    };
    let token_policy = TokenContextPolicy::new(context_window, output_reserve, compact_threshold)
        .unwrap_or_else(|_| {
            // A discovered model may not advertise a budget yet. Invalid user
            // configurations are rejected when parsed; missing runtime evidence
            // must not crash session creation or the first sampling boundary.
            TokenContextPolicy::new(200_000, 32_000, 134_400)
                .expect("fixed conservative token policy")
        });
    AgentLimits::with_tool_parallel_limit(config.parallel_tools(), REQUEST_SIZE_SAFETY_LIMIT_BYTES)
        .expect("the CLI execution limits must be valid")
        .with_token_context(token_policy)
}

#[cfg(test)]
fn token_profile(debug_compact: bool) -> (u64, u64, u64) {
    if debug_compact {
        (
            DEBUG_CONTEXT_WINDOW_TOKENS,
            DEBUG_OUTPUT_RESERVE_TOKENS,
            DEBUG_AUTO_COMPACT_THRESHOLD_TOKENS,
        )
    } else {
        (
            MODEL_CONTEXT_WINDOW_TOKENS,
            MODEL_OUTPUT_RESERVE_TOKENS,
            AUTO_COMPACT_THRESHOLD_TOKENS,
        )
    }
}

#[cfg(test)]
fn resolve_model_selection(
    config: &app_config::AppConfig,
    arguments: &CliArguments,
) -> Result<app_config::ResolvedModel, String> {
    config.resolve_model(arguments.profile_name.as_deref())
}

fn main() -> ExitCode {
    runtime_entry::run(|| async {
        clew::network_policy::bind_host_runtime();
        let code = application_main().await;
        clew::network_policy::close().await;
        code
    })
}

/// The failure category is independent of the text printed for human users.
pub(crate) enum ApplicationFailure {
    ResumeWriterActive(String),
    Other(String),
}
impl From<String> for ApplicationFailure {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

// Private contract with the bundled Desktop sidecar. A regular stdio v1
// client never opts in, and neither its framing nor its exit status changes.
const DESKTOP_STARTUP_STATUS_ENV: &str = "CLEW_DESKTOP_STARTUP_STATUS";
const DESKTOP_RESUME_WRITER_ACTIVE: u8 = 45;

fn policy_cli(arguments: &[String]) -> ExitCode {
    let Some(separator) = arguments.iter().position(|a| a == "--") else {
        eprintln!("Usage: clew policy check --rules PATH [--rules PATH] -- COMMAND [ARG...]");
        return ExitCode::from(2);
    };
    if arguments.first().map(String::as_str) != Some("check") || separator + 1 >= arguments.len() {
        eprintln!("policy check requires a command after --");
        return ExitCode::from(2);
    }
    let mut paths = Vec::new();
    let mut i = 1;
    while i < separator {
        if arguments[i] != "--rules" || i + 1 >= separator {
            eprintln!("expected --rules PATH");
            return ExitCode::from(2);
        }
        paths.push(PathBuf::from(&arguments[i + 1]));
        i += 2;
    }
    if paths.is_empty() {
        eprintln!("at least one --rules path is required");
        return ExitCode::from(2);
    }
    let store =
        clew::execpolicy::PolicyStore::new(paths[0].parent().unwrap_or(std::path::Path::new(".")));
    let snapshot = store.load_paths(&paths, Vec::new());
    let evaluation = snapshot.evaluate(
        &arguments[separator + 1..],
        clew::execpolicy::Decision::Prompt,
    );
    println!("{}", serde_json::to_string_pretty(&json!({"decision":evaluation.decision,"matched_rules":evaluation.matched_rules,"diagnostics":snapshot.diagnostics,"executed":false})).unwrap());
    ExitCode::SUCCESS
}

async fn application_main() -> ExitCode {
    let mut raw_arguments = env::args().skip(1).collect::<Vec<_>>();
    if raw_arguments.first().is_some_and(|arg| arg == "policy") {
        return policy_cli(&raw_arguments[1..]);
    }
    if raw_arguments.first().is_some_and(|arg| arg == "eval") {
        return eval_harness::run(&raw_arguments[1..]).await;
    }
    let data_root = LocalDataRoot::resolve().map_err(|error| error.to_string());
    if raw_arguments.as_slice() == ["desktop-data"] {
        return desktop_data::run(data_root.as_ref().ok()).await;
    }
    if raw_arguments.as_slice() == ["desktop-data", "--prepare-image"] {
        return desktop_image_input::run();
    }
    if raw_arguments.as_slice() == ["desktop-data", "--mcp-probe"] {
        return desktop_data::run_mcp_probe(data_root.as_ref().ok()).await;
    }
    if raw_arguments.as_slice() == ["desktop-data", "--mcp-login"] {
        return desktop_data::run_mcp_login(data_root.as_ref().ok()).await;
    }

    if raw_arguments.as_slice() == ["desktop-data", "--chatgpt-login"] {
        return desktop_data::run_chatgpt_login(data_root.as_ref().ok()).await;
    }

    let environment_language = env::var("CLEW_LANG").ok();
    let system_languages = clew::application_settings::system_language::detect();
    let fallback = clew::application_settings::LanguageController::new(
        data_root.as_ref().ok(),
        None,
        environment_language.as_deref(),
        &system_languages,
    )
    .expect("implicit language resolution always has English fallback");
    let global = match clew::application_settings::startup::parse_prefix(&mut raw_arguments) {
        Ok(global) => global,
        Err(error) => {
            eprintln!("{}", fallback.selection.locale.format(&error));
            return ExitCode::FAILURE;
        }
    };
    let controller = match clew::application_settings::LanguageController::new(
        data_root.as_ref().ok(),
        global.language.as_deref(),
        environment_language.as_deref(),
        &system_languages,
    ) {
        Ok(controller) => controller,
        Err(error) => {
            eprintln!("{}", fallback.selection.locale.format(&error));
            return ExitCode::FAILURE;
        }
    };
    for warning in &controller.selection.warnings {
        eprintln!("{}", controller.selection.locale.format(warning));
    }
    let locale = controller.selection.locale.clone();
    let language = std::sync::Arc::new(std::sync::Mutex::new(controller));
    let filter = global.log_filter.or_else(|| env::var("CLEW_LOG").ok());
    // Read-only diagnostics must remain available when log writes have failed.
    if raw_arguments.as_slice() == ["logs"] {
        let Ok(root) = &data_root else {
            eprintln!("{}", locale.format(&messages::cli_data_unavailable()));
            return ExitCode::FAILURE;
        };
        let directory = root.logs_dir();
        let mut report =
            json!({"directory": directory, "filter": filter.as_deref().unwrap_or("clew=info")});
        match logging::completed_runs(&directory) {
            Ok(completed) => {
                report["completed_runs"] = json!(completed);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                report["completed_runs"] = json!([]);
            }
            Err(_) => {
                report["completed_runs_unavailable"] = json!(true);
            }
        }
        println!("{report}");
        return ExitCode::SUCCESS;
    }
    let local_stdio = raw_arguments
        .first()
        .is_some_and(|command| command == "app-server");
    if local_stdio {
        if raw_arguments.get(1).map(String::as_str) != Some("--stdio") {
            eprintln!("Usage: app-server --stdio [--repo PATH | --resume ID]");
            return ExitCode::FAILURE;
        }
        raw_arguments.drain(..2);
    }
    let startup = if !local_stdio
        && raw_arguments
            .first()
            .is_some_and(|value| matches!(value.as_str(), "thread" | "config" | "mcp"))
    {
        None
    } else {
        Some(
            CliArguments::parse_with_stdio_options(raw_arguments.clone(), &locale, local_stdio)
                .and_then(|arguments| arguments.resolve(data_root.as_ref().ok(), &locale)),
        )
    };
    let roots = match startup.as_ref() {
        Some(Ok(target)) => Ok(vec![target.repository.root().to_owned()]),
        Some(Err(_)) => Err("repository_unavailable"),
        None => logging_repositories(&raw_arguments),
    };
    let mut log = match (&data_root, &roots) {
        (Ok(root), Ok(roots)) => logging::initialize(&root.logs_dir(), roots, filter.as_deref()),
        (Err(_), _) => Err("log_root_unavailable"),
        (_, Err(_)) => Err("log_scope_unavailable"),
    };
    if let Err(reason) = &log {
        // An invalid command/binding has its own original CLI error. Skipping
        // logging before write authorization is known is not a storage fault.
        if !matches!(*reason, "log_scope_unavailable" | "repository_unavailable") {
            let message = if *reason == "log_path_inside_repository" {
                messages::cli_logging_inside_workspace()
            } else {
                messages::cli_logging_unavailable(*reason)
            };
            eprintln!("{}", locale.format(&message));
        }
    }
    let command = if local_stdio {
        "app_server_stdio"
    } else {
        match raw_arguments.first().map(String::as_str) {
            Some("thread") => "thread",
            Some("config") => "config",
            Some("mcp") => "mcp",
            Some("logs") => "logs",
            _ => "tui_or_invalid",
        }
    };
    let operation_id = logging::new_operation_id();
    let operation = tracing::info_span!(target: "clew::application", "command", operation_id = operation_id.as_str(), command);
    operation
        .in_scope(|| tracing::info!(target: "clew::application", event = "application_started"));
    let started = std::time::Instant::now();
    // Keep the dispatch future out of the outer application's state and its
    // debug-build construction/move temporaries.
    let result = Box::pin(
        run(
            raw_arguments,
            local_stdio,
            startup,
            data_root.as_ref().ok(),
            language.clone(),
        )
        .instrument(operation.clone()),
    )
    .await;
    if result.is_ok() {
        operation.in_scope(|| tracing::info!(target: "clew::application", event = "application_finished", result = "completed", elapsed_ms = started.elapsed().as_millis() as u64));
    } else {
        operation.in_scope(|| tracing::error!(target: "clew::application", event = "application_finished", result = "failed", elapsed_ms = started.elapsed().as_millis() as u64));
    }
    let locale = language.lock().unwrap().selection.locale.clone();
    if let Ok(guard) = &mut log {
        guard.shutdown();
        let health = guard.health();
        if health.shutdown_timeout {
            eprintln!("{}", locale.format(&messages::cli_logging_timeout()));
        }
        if health.dropped
            + health.write_failures
            + health.maintenance_failures
            + health.oversized
            + health.contention_dropped
            > 0
        {
            eprintln!(
                "{}",
                locale.format(&messages::cli_logging_health(
                    health.contention_dropped,
                    health.dropped,
                    health.maintenance_failures,
                    health.oversized,
                    health.write_failures,
                ))
            );
        }
    }
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(ApplicationFailure::ResumeWriterActive(message)) => {
            eprintln!("{message}");
            if local_stdio
                && env::var_os(DESKTOP_STARTUP_STATUS_ENV).as_deref()
                    == Some(std::ffi::OsStr::new("1"))
            {
                ExitCode::from(DESKTOP_RESUME_WRITER_ACTIVE)
            } else {
                ExitCode::FAILURE
            }
        }
        Err(ApplicationFailure::Other(message)) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn logging_repositories(arguments: &[String]) -> Result<Vec<PathBuf>, &'static str> {
    if arguments.first().is_some_and(|value| value == "logs") {
        return Ok(Vec::new());
    }
    if arguments.first().is_some_and(|value| value == "mcp") {
        return mcp_cli::logging_repositories(&arguments[1..]);
    }
    if arguments
        .first()
        .is_some_and(|value| value == "thread" || value == "config")
    {
        let mut roots = Vec::new();
        for pair in arguments.windows(2) {
            if pair[0] == "--repo" {
                roots.push(PathBuf::from(&pair[1]));
            }
            if pair[0] == "--state" && !arguments.iter().any(|arg| arg == "--repo") {
                roots.push(
                    JsonlThreadStore::inspect(&pair[1])
                        .map_err(|_| "repository_unavailable")?
                        .repository()
                        .root()
                        .to_owned(),
                );
            }
        }
        return Ok(roots);
    }
    Err("repository_unavailable")
}

async fn run(
    raw_arguments: Vec<String>,
    local_stdio: bool,
    startup: Option<Result<StartupTarget, String>>,
    data_root: Option<&LocalDataRoot>,
    language: clew::application_settings::SharedLanguage,
) -> Result<(), ApplicationFailure> {
    let locale = language.lock().unwrap().selection.locale.clone();
    if !local_stdio && raw_arguments.first().map(String::as_str) == Some("thread") {
        return run_thread_command(&raw_arguments[1..], data_root, &locale).map_err(Into::into);
    }
    if !local_stdio && raw_arguments.first().map(String::as_str) == Some("config") {
        return run_config_command(&raw_arguments[1..], data_root, &locale).map_err(Into::into);
    }
    if !local_stdio && raw_arguments.first().map(String::as_str) == Some("mcp") {
        return mcp_cli::run(&raw_arguments[1..], data_root, &locale)
            .await
            .map_err(Into::into);
    }
    let target = startup.expect("interactive startup was resolved")?;
    let arguments = &target.arguments;
    let config_path = arguments
        .config_path
        .clone()
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| {
            data_root
                .map(LocalDataRoot::config_path)
                .ok_or_else(|| locale.format(&messages::cli_config_required()))
        })?;
    let config_store =
        config_store::ConfigStore::new(&config_path, Some(target.repository.root()))?;
    let snapshot = config_store
        .load_for_startup(&config_path)
        .unwrap_or_else(config_store::ConfigSnapshot::unreadable);
    let mut management = model_management::ModelManagement::new(config_store, snapshot);
    management.set_debug_compact(arguments.debug_compact);
    let selection = management.selection(arguments.profile_name.as_deref());
    let selected = match selection {
        // A bad global default must not prevent opening a thread with its
        // own valid selection. Explicit overrides are still validated.
        Err(_) if arguments.resume_id.is_some() && arguments.profile_name.is_none() => None,
        result => result.map_err(|error| locale.text(&error))?,
    }
    .map(|model| apply_debug_model(model, arguments.debug_compact));
    if local_stdio {
        return Box::pin(app_server::run(
            target, management, selected, data_root, &locale,
        ))
        .await;
    }
    Box::pin(run_managed_tui(
        target, management, selected, data_root, language,
    ))
    .await
}

async fn run_managed_tui(
    target: StartupTarget,
    management: model_management::ModelManagement,
    selected_model: Option<app_config::ResolvedModel>,
    data_root: Option<&LocalDataRoot>,
    language: clew::application_settings::SharedLanguage,
) -> Result<(), ApplicationFailure> {
    let locale = language.lock().unwrap().selection.locale.clone();
    let StartupTarget {
        arguments,
        repository,
        resume_path,
    } = target;
    let mut app = application_host::StartupSession::open(
        repository,
        resume_path,
        arguments.resume_id.as_deref(),
        arguments.profile_name.is_some(),
        arguments.debug_compact,
        management,
        selected_model,
        data_root,
        &locale,
    )?;
    let mut initial_question = None;
    let mut preferences = tui::TuiPreferences::default();
    let mut collaboration = subagent_tools::CollaborationOwner::default();

    let mut terminal = tui::TerminalHost::new(language.clone())?;
    let result = async {
        loop {
            collaboration
                .retain_parent(app.runtime.thread_id.as_deref())
                .await;
            app.management.lock().unwrap().publish_current(
                app.runtime.current(),
                app.runtime.ready(),
                app.runtime.error.as_ref(),
            );
            let model_profiles = managed_model_items(&app.management.lock().unwrap());
            let mut context = tui::ManagedTuiContext {
                policy_store: Some(clew::execpolicy::PolicyStore::new(
                    app.application_root.path().join("rules"),
                )),
                catalog: app.catalog.clone(),
                current_path: app.runtime.thread_path.clone(),
                model_management: Some(app.management.clone()),
                collaboration: app
                    .runtime
                    .thread_id
                    .as_deref()
                    .and_then(|parent| collaboration.view(parent)),
            };
            if app.runtime.thread_path.is_none() {
                match app.factory.workspace_skills() {
                    Ok(session) => {
                        preferences.set_workspace_skills(session, app.factory.tool_runtime())
                    }
                    Err(error) => {
                        preferences.set_workspace_skills(None, app.factory.tool_runtime());
                        preferences.workspace_skills_failed(error);
                    }
                }
            }
            let outcome = if let Some(prepared) = app.runtime.take_prepared() {
                preferences.set_file_search(
                    prepared
                        .permissions
                        .clone()
                        .and_then(|permissions| app.factory.file_search_source(permissions).ok()),
                    app.factory.tool_runtime(),
                );
                let locale = language.lock().unwrap().selection.locale.clone();
                let application_host::PresentedSession {
                    agent,
                    title_config,
                    turn_model,
                    thread_id,
                    session_id,
                    recovery_events,
                    instruction_notice,
                } = app.attach(prepared, &mut collaboration, &locale).await?;
                context.collaboration = collaboration.view(&thread_id);
                terminal.titles.model = Some(title_config);
                terminal.titles.turn_model = Some(turn_model.clone());
                let mut session = application_host::SessionPort::new(agent);
                let restored_session = initial_question
                    .is_none()
                    .then(|| session.take_initial_view())
                    .flatten();
                let close_tool_catalog = session.shutdown_tool_catalog();
                let outcome = terminal
                    .run_agent(
                        session,
                        tui::TuiMetadata {
                            access_context: app
                                .runtime
                                .current()
                                .map(access_diagnostics::AccessContext::from_model)
                                .unwrap_or_default(),
                            thread_id,
                            session_id,
                            repository_root: app.repository_root.clone(),
                            model_presentation: app
                                .runtime
                                .current()
                                .map(|model| model.presentation()),
                            model_profiles,
                            user_images_supported: None,
                            restored_session,
                            recovery_events,
                            instruction_notice,
                            initial_question: initial_question.take(),
                        },
                        Some(context),
                        &mut preferences,
                    )
                    .await;
                if let Some(shutdown) = close_tool_catalog {
                    shutdown.await;
                }
                let outcome = outcome?;
                app.runtime
                    .adopt_turn_model(turn_model.snapshot.lock().unwrap().clone());
                outcome
            } else {
                // Preview completion uses the same configuration and protected
                // application-data roots as a newly assembled session.
                let source = app
                    .factory
                    .session_permissions(&app.application_root.threads_dir().join("preview"))
                    .ok()
                    .and_then(|permissions| app.factory.file_search_source(permissions).ok());
                preferences.set_file_search(source, app.factory.tool_runtime());
                terminal
                    .run_blank(
                        tui::TuiMetadata {
                            access_context: app
                                .runtime
                                .current()
                                .map(access_diagnostics::AccessContext::from_model)
                                .unwrap_or_default(),
                            thread_id: app.runtime.thread_id.clone().unwrap_or_else(|| {
                                if app.runtime.thread_path.is_some() {
                                    "unrecovered".to_owned()
                                } else {
                                    "new".to_owned()
                                }
                            }),
                            session_id: "not-started".to_owned(),
                            repository_root: app.repository_root.clone(),
                            model_presentation: app
                                .runtime
                                .current()
                                .map(|model| model.presentation()),
                            model_profiles,
                            user_images_supported: app
                                .runtime
                                .snapshot()
                                .map(|model| model.config.supports_user_images()),
                            restored_session: None,
                            recovery_events: Vec::new(),
                            instruction_notice: None,
                            initial_question: None,
                        },
                        context,
                        &mut preferences,
                    )
                    .await?
            };

            match outcome {
                tui::TuiOutcome::Exit => return Ok(()),
                tui::TuiOutcome::NewConversation => {
                    let default = app
                        .management
                        .lock()
                        .unwrap()
                        .selection(None)
                        .ok()
                        .flatten()
                        .map(|model| apply_debug_model(model, arguments.debug_compact));
                    app.runtime.new_conversation_with_default(default);
                }
                tui::TuiOutcome::DeleteConversation(path) => {
                    match app
                        .runtime
                        .delete_conversation(&app.factory, &app.catalog, &path)
                    {
                        Ok((current, warning)) => {
                            if current {
                                preferences.deleted_current_conversation();
                            }
                            preferences.session_operation_finished(warning);
                        }
                        Err(error) => preferences.session_operation_failed(error),
                    }
                }
                tui::TuiOutcome::StartConversation(question) => {
                    let admission = {
                        let mut management = app.management.lock().unwrap();
                        management.poll();
                        management.can_submit()
                    };
                    let initial_factory = app
                        .factory
                        .clone()
                        .with_initial_approval_mode(preferences.initial_permission_mode());
                    match admission
                        .and_then(|_| app.runtime.start_question(&initial_factory, &app.catalog))
                    {
                        Ok(()) => initial_question = Some(question),
                        Err(error) => {
                            preferences.submission_failed(question, error);
                        }
                    }
                }
                tui::TuiOutcome::SelectModel(choice) => match app.apply_model_choice(&choice) {
                    Ok(()) => {
                        if choice.new_thread {
                            preferences.new_selection_conversation();
                        }
                    }
                    Err(error) => {
                        preferences.selection_failed(choice, error.clone());
                    }
                },
                tui::TuiOutcome::SwitchModel(profile) => {
                    let candidate = {
                        let mut management = app.management.lock().unwrap();
                        management.poll();
                        management.resolve(&profile)
                    };
                    if let Err(error) = app.choose_model_candidate(candidate, false) {
                        preferences.model_selection_failed(error.message().into());
                    }
                }
                tui::TuiOutcome::SwitchConversation(path) => {
                    match app.runtime.switch_thread(&app.factory, path) {
                        Ok(()) => preferences.conversation_switched(),
                        Err(error) => preferences.session_operation_failed(error),
                    }
                }
            }
        }
    }
    .await;
    application_host::shutdown(&app.tool_runtime, &mut collaboration).await;
    terminal.finish(result).map_err(Into::into)
}

#[cfg(test)]
fn create_managed_conversation(
    catalog: &ConversationCatalog,
    model: Option<&app_config::ResolvedModel>,
) -> Result<JsonlThreadStore, String> {
    model
        .ok_or_else(|| "未选择模型；使用 /models 选择模型，或用 /configure 配置连接".to_owned())?
        .model_config()?;
    catalog
        .create(&new_runtime_id("thread"))
        .map_err(|error| format!("thread creation failed: {error:?}"))
}

fn managed_model_items(management: &model_management::ModelManagement) -> Vec<tui::ModelListItem> {
    management
        .view()
        .rows
        .into_iter()
        .map(|row| tui::ModelListItem {
            profile_name: row.id,
            model_identity: row.identity,
            current: row.current,
            unavailable_reason: row.unavailable,
        })
        .collect()
}

fn run_thread_command(
    arguments: &[String],
    data_root: Option<&LocalDataRoot>,
    locale: &LocaleSnapshot,
) -> Result<(), String> {
    let usage = locale.format(&messages::cli_thread_usage());
    let Some(action) = arguments.first().map(String::as_str) else {
        return Err(usage.to_owned());
    };
    if matches!(action, "archive" | "restore" | "list") {
        return run_managed_thread_command(action, &arguments[1..], data_root, locale, &usage);
    }
    let mut state = None;
    let mut repository_root = None;
    let mut summary_file = None;
    let mut index = 1;
    while index < arguments.len() {
        match arguments[index].as_str() {
            "--state" => {
                index += 1;
                state = arguments.get(index).cloned();
                index += 1;
            }
            "--repo" => {
                index += 1;
                repository_root = arguments.get(index).cloned();
                index += 1;
            }
            "--summary-file" => {
                index += 1;
                summary_file = arguments.get(index).cloned();
                index += 1;
            }
            value => return Err(locale.format(&messages::cli_thread_option(value))),
        }
    }
    let state = state.ok_or_else(|| usage.to_owned())?;
    match action {
        "create" => {
            if summary_file.is_some() {
                return Err(locale.format(&messages::cli_summary_compact_only()));
            }
            let repository_root = repository_root.ok_or_else(|| usage.to_owned())?;
            let repository = RepositoryBinding::new(repository_root).map_err(|error| {
                locale.format(&messages::cli_repository_binding(format!("{error:?}")))
            })?;
            let thread_id = new_runtime_id("thread");
            let store =
                JsonlThreadStore::create(&state, &thread_id, &repository).map_err(|error| {
                    locale.format(&messages::cli_thread_create(format!("{error:?}")))
                })?;
            println!(
                "{}",
                json!({
                    "thread_id": store.thread_id(),
                    "repository_root": store.repository().root(),
                    "state": store.path()
                })
            );
        }
        "show" => {
            if repository_root.is_some() || summary_file.is_some() {
                return Err(locale.format(&messages::cli_thread_show_options()));
            }
            let inspection = JsonlThreadStore::inspect(&state).map_err(|error| {
                locale.format(&messages::cli_thread_inspect(format!("{error:?}")))
            })?;
            println!(
                "{}",
                json!({
                    "thread_id": inspection.thread_id(),
                    "repository_root": inspection.repository().root(),
                    "history_entries": inspection.history_len(),
                    "recovery_required": inspection.recovery_required(),
                    "state": inspection.path()
                })
            );
        }
        "compact" => {
            if repository_root.is_some() {
                return Err(locale.format(&messages::cli_repo_create_only()));
            }
            let summary_file = summary_file.ok_or_else(|| usage.to_owned())?;
            let summary = fs::read_to_string(&summary_file)
                .map_err(|error| locale.format(&messages::cli_summary_read(error.to_string())))?;
            let mut store = JsonlThreadStore::open(&state).map_err(|error| match error {
                clew::ThreadStoreError::ThreadArchived => {
                    locale.format(&messages::cli_thread_archived())
                }
                other => locale.format(&messages::cli_thread_recovery(format!("{other:?}"))),
            })?;
            let receipt = store.compact(summary).map_err(|error| {
                locale.format(&messages::cli_thread_compact(format!("{error:?}")))
            })?;
            println!(
                "{}",
                json!({
                    "thread_id": store.thread_id(),
                    "state": store.path(),
                    "checkpoint_sequence": receipt.checkpoint_sequence(),
                    "compacted_through_sequence": receipt.compacted_through_sequence(),
                    "summary_bytes": receipt.summary_bytes()
                })
            );
        }
        _ => return Err(locale.format(&messages::cli_thread_action())),
    }
    Ok(())
}

fn run_managed_thread_command(
    action: &str,
    arguments: &[String],
    data_root: Option<&LocalDataRoot>,
    locale: &LocaleSnapshot,
    usage: &str,
) -> Result<(), String> {
    // A managed lifecycle transition takes an exact ID, never a path. Keep
    // it separate from the existing low-level --state maintenance commands.
    let root = data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
    let valid_value = |value: &str| !value.trim().is_empty() && !value.starts_with("--");
    let catalog_error = |error: ConversationCatalogError| {
        locale.format(&messages::cli_catalog_failed(format!("{error:?}")))
    };

    match (action, arguments) {
        ("list", arguments) => {
            let (repo, archived) = match arguments {
                [flag, repo] if flag == "--repo" && valid_value(repo) => (repo, false),
                [flag, repo, option]
                    if flag == "--repo" && option == "--archived" && valid_value(repo) =>
                {
                    (repo, true)
                }
                [option, flag, repo]
                    if flag == "--repo" && option == "--archived" && valid_value(repo) =>
                {
                    (repo, true)
                }
                _ => return Err(usage.to_owned()),
            };
            let repository = RepositoryBinding::new(repo).map_err(|error| {
                locale.format(&messages::cli_repository_binding(format!("{error:?}")))
            })?;
            let catalog = ConversationCatalog::open_existing(root, repository.clone())
                .map_err(catalog_error)?;
            let filter = if archived {
                ConversationArchiveFilter::Archived
            } else {
                ConversationArchiveFilter::Active
            };
            let rows = match catalog {
                Some(catalog) => catalog.list_with_filter(filter).map_err(catalog_error)?,
                None => Vec::new(),
            };
            let threads: Vec<_> = rows
                .iter()
                .map(|entry| {
                    json!({
                        "thread_id": entry.thread_id(),
                        "title": entry.custom_title(),
                        "inspectable": entry.inspect_error().is_none(),
                    })
                })
                .collect();
            println!(
                "{}",
                json!({
                    "repository_root": repository.root(),
                    "archived": archived,
                    "threads": threads,
                })
            );
        }
        ("archive" | "restore", [flag, id]) if flag == "--id" && valid_value(id) => {
            let found = ConversationCatalog::find_thread_any(root, id).map_err(|error| {
                if error == ConversationCatalogError::InvalidConversationId {
                    locale.format(&messages::cli_thread_managed_id())
                } else {
                    resume_error(locale, id, error)
                }
            })?;
            let catalog = ConversationCatalog::open_existing(root, found.repository().clone())
                .map_err(catalog_error)?
                .ok_or_else(|| locale.format(&messages::cli_resume_not_found(id)))?;
            let archived = action == "archive";
            if archived {
                catalog.archive(found.path())
            } else {
                catalog.restore(found.path())
            }
            .map_err(|error| match error {
                ConversationCatalogError::ThreadAlreadyActive => {
                    locale.format(&messages::cli_archive_active())
                }
                other => catalog_error(other),
            })?;
            println!(
                "{}",
                json!({
                    "thread_id": found.thread_id(),
                    "repository_root": found.repository().root(),
                    "archived": archived,
                })
            );
        }
        _ => return Err(usage.to_owned()),
    }
    Ok(())
}

fn resume_error(locale: &LocaleSnapshot, id: &str, error: ConversationCatalogError) -> String {
    match error {
        ConversationCatalogError::InvalidConversationId => {
            locale.format(&messages::cli_resume_invalid())
        }
        ConversationCatalogError::ThreadNotFound => {
            locale.format(&messages::cli_resume_not_found(id))
        }
        ConversationCatalogError::AmbiguousThreadId => {
            locale.format(&messages::cli_resume_ambiguous(id))
        }
        ConversationCatalogError::ThreadArchived => locale.format(&messages::cli_thread_archived()),
        error => locale.format(&messages::cli_thread_recovery(format!("{error:?}"))),
    }
}

fn new_runtime_id(prefix: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let sequence = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{prefix}-{}-{nanos}-{sequence}", std::process::id())
}

#[test]
fn runtime_ids_are_unique_across_rapid_calls() {
    let workers: Vec<_> = (0..8)
        .map(|_| {
            std::thread::spawn(|| {
                (0..10_000)
                    .map(|_| new_runtime_id("identity-test"))
                    .collect::<Vec<_>>()
            })
        })
        .collect();
    let ids: std::collections::HashSet<_> = workers
        .into_iter()
        .flat_map(|worker| worker.join().unwrap())
        .collect();
    assert_eq!(ids.len(), 80_000);
}

struct CliArguments {
    worktree: bool,
    profile_name: Option<String>,
    repository_root: Option<String>,
    resume_id: Option<String>,
    debug_compact: bool,
    config_path: Option<String>,
    initial_permission_mode: Option<clew::approvals::ApprovalMode>,
}

struct StartupTarget {
    arguments: CliArguments,
    repository: RepositoryBinding,
    resume_path: Option<PathBuf>,
}

impl CliArguments {
    fn resolve(
        self,
        data_root: Option<&LocalDataRoot>,
        locale: &LocaleSnapshot,
    ) -> Result<StartupTarget, String> {
        let (mut repository, mut resume_path) = if let Some(id) = &self.resume_id {
            let root = data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
            let inspection = ConversationCatalog::find_thread(root, id)
                .map_err(|error| resume_error(locale, id, error))?;
            let path = fs::canonicalize(inspection.path()).map_err(|error| {
                locale.format(&messages::cli_thread_recovery(format!("{error:?}")))
            })?;
            if let Some(mut worktree) =
                clew::worktrees::ManagedWorktree::for_path(inspection.repository().root())?
            {
                worktree.ensure_checkout()?;
            }
            (inspection.repository().clone(), Some(path))
        } else {
            let repository = RepositoryBinding::new(
                self.repository_root.as_deref().expect("ordinary workspace"),
            )
            .map_err(|error| {
                locale.format(&messages::cli_repository_binding(format!("{error:?}")))
            })?;
            (repository, None)
        };
        if self.worktree {
            let data = data_root.ok_or("application data unavailable")?;
            let owner = crate::new_runtime_id("fork");
            let worktree =
                clew::worktrees::ManagedWorktree::create(data, repository.root(), &owner)?;
            let isolated = RepositoryBinding::new(&worktree.path)
                .map_err(|e| format!("worktree binding: {e:?}"))?;
            if let Some(source) = &self.resume_id {
                let catalog = ConversationCatalog::with_data_root(data, repository.clone())
                    .map_err(|e| format!("{e:?}"))?;
                let destination = ConversationCatalog::with_data_root(data, isolated.clone())
                    .map_err(|e| format!("{e:?}"))?;
                catalog
                    .fork_conversation_into(&destination, source, &owner, None, None)
                    .map_err(|e| e.code().to_owned())?;
                resume_path = Some(destination.workspace_dir().join(format!("{owner}.jsonl")));
            }
            repository = isolated;
        }
        Ok(StartupTarget {
            arguments: self,
            repository,
            resume_path,
        })
    }

    #[cfg(test)]
    fn parse(arguments: Vec<String>) -> Result<Self, String> {
        Self::parse_localized(
            arguments,
            &LocaleSnapshot::new("en").expect("fallback locale"),
        )
    }

    #[cfg(test)]
    fn parse_localized(arguments: Vec<String>, locale: &LocaleSnapshot) -> Result<Self, String> {
        Self::parse_with_stdio_options(arguments, locale, false)
    }

    fn parse_with_stdio_options(
        arguments: Vec<String>,
        locale: &LocaleSnapshot,
        local_stdio: bool,
    ) -> Result<Self, String> {
        let explicit_tui = arguments.first().is_some_and(|value| value == "tui");
        if let Some(command) = arguments
            .first()
            .filter(|value| !value.starts_with("--") && !explicit_tui)
        {
            return Err(if matches!(command.as_str(), "ask" | "trace") {
                locale.format(&messages::cli_command_retired(command))
            } else {
                locale.format(&messages::cli_command_unknown())
            });
        }
        let mut worktree = false;
        let mut profile_name = None;
        let mut repository_root = None;
        let mut resume_id = None;
        let mut debug_compact = false;
        let mut config_path = None;
        let mut initial_permission_mode = None;
        let mut index = usize::from(explicit_tui);
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--worktree" => {
                    worktree = true;
                    index += 1;
                }
                "--config" => {
                    index += 1;
                    config_path = Some(
                        arguments
                            .get(index)
                            .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
                            .cloned()
                            .ok_or_else(|| locale.format(&messages::cli_config_value()))?,
                    );
                    index += 1;
                }
                "--profile" => {
                    index += 1;
                    profile_name = Some(
                        arguments
                            .get(index)
                            .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
                            .cloned()
                            .ok_or_else(|| locale.format(&messages::cli_profile_value()))?,
                    );
                    index += 1;
                }
                "--repo" => {
                    if repository_root.is_some() {
                        return Err(locale.format(&messages::cli_target_repeated("--repo")));
                    }
                    index += 1;
                    repository_root = Some(
                        arguments
                            .get(index)
                            .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
                            .cloned()
                            .ok_or_else(|| locale.format(&messages::cli_repo_value()))?,
                    );
                    index += 1;
                }
                "--resume" => {
                    if resume_id.is_some() {
                        return Err(locale.format(&messages::cli_target_repeated("--resume")));
                    }
                    index += 1;
                    resume_id = Some(
                        arguments
                            .get(index)
                            .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
                            .cloned()
                            .ok_or_else(|| locale.format(&messages::cli_resume_value()))?,
                    );
                    index += 1;
                }
                "--debug-compact" => {
                    debug_compact = true;
                    index += 1;
                }
                "--permission-mode" if local_stdio => {
                    use clew::approvals::ApprovalMode;
                    if initial_permission_mode.is_some() {
                        return Err("duplicate_initial_permission_mode".into());
                    }
                    initial_permission_mode =
                        Some(match arguments.get(index + 1).map(String::as_str) {
                            Some("ask") => ApprovalMode::Ask,
                            Some("auto") => ApprovalMode::Auto,
                            Some("full_access") => ApprovalMode::FullAccess,
                            _ => return Err("invalid_initial_permission_mode".into()),
                        });
                    index += 2;
                }
                value if value.starts_with("--") => {
                    return Err(locale.format(&messages::cli_option_unknown(value)));
                }
                _ => break,
            }
        }

        if repository_root.is_some() && resume_id.is_some() {
            return Err(locale.format(&messages::cli_binding_exclusive()));
        }
        if resume_id.is_some() && initial_permission_mode.is_some() {
            return Err("initial_permission_mode_requires_new_thread".into());
        }
        if index < arguments.len() {
            return Err(locale.format(&messages::cli_interactive_question()));
        }
        if let Some(id) = &resume_id {
            if id.is_empty()
                || !id
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
            {
                return Err(locale.format(&messages::cli_resume_invalid()));
            }
        }
        if resume_id.is_none() && repository_root.is_none() {
            repository_root = Some(".".to_owned());
        }
        Ok(Self {
            worktree,
            profile_name,
            repository_root,
            resume_id,
            debug_compact,
            config_path,
            initial_permission_mode,
        })
    }
}

fn run_config_command(
    arguments: &[String],
    data_root: Option<&LocalDataRoot>,
    locale: &LocaleSnapshot,
) -> Result<(), String> {
    let usage = locale.format(&messages::cli_config_usage());
    let action = arguments
        .first()
        .map(String::as_str)
        .ok_or_else(|| usage.clone())?;
    if !matches!(action, "path" | "restore") {
        return Err(usage.to_owned());
    }
    let mut selected = None;
    let mut repository = None;
    let mut index = 1;
    while index < arguments.len() {
        let value = arguments
            .get(index + 1)
            .filter(|value| !value.starts_with("--"))
            .ok_or_else(|| usage.clone())?;
        match arguments[index].as_str() {
            "--config" => selected = Some(PathBuf::from(value)),
            "--repo" => repository = Some(PathBuf::from(value)),
            _ => return Err(usage.to_owned()),
        }
        index += 2;
    }
    let path = selected.map(Ok).unwrap_or_else(|| {
        data_root
            .map(LocalDataRoot::config_path)
            .ok_or_else(|| locale.format(&messages::cli_config_required()))
    })?;
    let store = config_store::ConfigStore::new(path, repository.as_deref())?;
    if action == "path" {
        println!("{}", store.path().display());
        return Ok(());
    }
    store
        .restore(&store.load().map_err(|error| locale.text(&error))?)
        .map_err(|error| locale.format(&error.message()))?;
    println!(
        "{}",
        locale.format(&messages::cli_config_restored(
            store.path().display().to_string()
        ))
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use clew::{
        Agent, Model, ModelError, ModelRequest, ModelResponse, ProviderCallId, ScriptedTool,
        SessionIdentity, ToolCallIntent, ToolResult,
    };

    use super::{CliArguments, token_profile};

    #[test]
    fn command_errors_follow_the_explicit_locale_and_keep_raw_option_names() {
        for (id, expected) in [
            ("en", "Unknown option: --provider"),
            ("zh-Hans", "未知选项：--provider"),
            ("zh-Hant", "未知選項：--provider"),
        ] {
            let locale = clew::i18n::LocaleSnapshot::new(id).unwrap();
            let error = CliArguments::parse_localized(vec!["--provider".into()], &locale)
                .err()
                .unwrap();
            assert_eq!(error, expected);
            let usage = super::run_thread_command(&[], None, &locale).unwrap_err();
            assert!(usage.contains("thread <create|show|compact>"));
            assert!(usage.starts_with(if id == "en" { "Usage:" } else { "用法：" }));
            let usage = super::run_config_command(&[], None, &locale).unwrap_err();
            assert!(usage.contains("config <path|restore>"));
        }
    }

    struct DeterministicModel(VecDeque<Result<ModelResponse, ModelError>>);

    impl DeterministicModel {
        fn from_responses(responses: impl IntoIterator<Item = ModelResponse>) -> Self {
            Self(responses.into_iter().map(Ok).collect())
        }
    }

    impl Model for DeterministicModel {
        async fn sample(&mut self, _request: ModelRequest) -> Result<ModelResponse, ModelError> {
            self.0
                .pop_front()
                .expect("the deterministic test model has a response")
        }
    }

    #[tokio::test]
    async fn model_switch_sessions_preserve_thread_and_shared_execution_runtime() {
        let config =
            super::app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
        let runtime = config.execution_runtime();
        let repository = clew::RepositoryBinding::new(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/repositories/rust-sample"),
        )
        .unwrap();
        let directory = std::env::temp_dir().join(super::new_runtime_id("model-switch"));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("thread.jsonl");
        let initial_store =
            clew::JsonlThreadStore::create(&path, "same-thread", &repository).unwrap();
        drop(initial_store);
        for (index, name) in ["strata", "deepseek", "strata"].into_iter().enumerate() {
            let selected = config.resolve_model(Some(name)).unwrap();
            let store = clew::JsonlThreadStore::open(&path).unwrap();
            assert_eq!(store.thread_id(), "same-thread");
            assert_eq!(store.history_len(), index * 4 + usize::from(index > 0));
            assert_eq!(
                store
                    .restored_history()
                    .entries()
                    .iter()
                    .filter(|entry| matches!(entry, clew::HistoryEntry::WorldState(_)))
                    .count(),
                usize::from(index > 0)
            );
            let model = DeterministicModel::from_responses([
                ModelResponse::tool_call(ToolCallIntent::new(
                    ProviderCallId::new("read"),
                    "read_file",
                    r#"{"path":"src/main.rs"}"#,
                )),
                ModelResponse::final_text(format!("answer {name}")),
            ]);
            let identity =
                SessionIdentity::new("same-thread", format!("model-session-{index}")).unwrap();
            let mut agent = Agent::with_tool_executor(
                model,
                clew::ToolRegistry::new(repository.clone()),
                super::execution_limits_for_model(&config, false, &selected),
                identity,
            )
            .with_tool_execution_runtime(runtime.clone())
            .with_thread_store(store)
            .unwrap();
            agent.run_turn(format!("question {name}")).await.unwrap();
            assert!(
                agent
                    .trace_records()
                    .iter()
                    .all(|record| record.thread_id().as_str() == "same-thread"
                        && record.session_id().as_str() == format!("model-session-{index}"))
            );
            assert_eq!(runtime.snapshot().completed, (index + 1) as u64);
            assert_eq!(runtime.snapshot().running, 0);
            drop(agent);
        }
        let store = clew::JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.history_len(), 13);
        assert_eq!(
            store
                .restored_history()
                .entries()
                .iter()
                .filter(|entry| matches!(entry, clew::HistoryEntry::WorldState(_)))
                .count(),
            1
        );
        drop(store);
        let log = std::fs::read_to_string(&path).unwrap();
        for index in 0..3 {
            assert!(log.contains(&format!("model-session-{index}")));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(directory.join("thread.jsonl.lock")).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[tokio::test]
    async fn managed_cli_target_preserves_two_turns_through_full_id_recovery() {
        use clew::{AgentLimits, HistoryEntry, JsonlThreadStore};

        let directory = std::env::temp_dir().join(super::new_runtime_id("cli-lifecycle"));
        std::fs::create_dir(&directory).unwrap();
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let _cleanup = Cleanup(directory.clone());
        let workspace = directory.join("workspace");
        std::fs::create_dir(&workspace).unwrap();
        let data = clew::local_data_root::LocalDataRoot::new(directory.join("data"));
        let locale = clew::i18n::LocaleSnapshot::new("en").unwrap();
        let startup = CliArguments::parse(vec!["--repo".into(), workspace.display().to_string()])
            .unwrap()
            .resolve(Some(&data), &locale)
            .unwrap();
        assert!(startup.resume_path.is_none());
        assert!(!data.path().exists());

        let catalog =
            clew::ConversationCatalog::with_data_root(&data, startup.repository.clone()).unwrap();
        let id = "thread-Lifecycle_01";
        let store = catalog.create(id).unwrap();
        let original_path = std::fs::canonicalize(store.path()).unwrap();
        let mut agent = Agent::new(
            DeterministicModel::from_responses([
                ModelResponse::final_text("first answer"),
                ModelResponse::final_text("second answer"),
            ]),
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            SessionIdentity::new(id, "original").unwrap(),
        )
        .with_thread_store(store)
        .unwrap();
        agent.run_turn("first question").await.unwrap();
        agent.run_turn("second question").await.unwrap();
        drop(agent);

        let bytes = std::fs::read(&original_path).unwrap();
        for mut args in [vec![], vec!["tui".to_owned()]] {
            args.extend(["--resume".to_owned(), id.to_owned()]);
            let resumed = CliArguments::parse(args)
                .unwrap()
                .resolve(Some(&data), &locale)
                .unwrap();
            assert_eq!(
                resumed.repository.root(),
                std::fs::canonicalize(&workspace).unwrap()
            );
            assert_eq!(
                resumed.resume_path.as_deref(),
                Some(original_path.as_path())
            );
            let store = JsonlThreadStore::open(resumed.resume_path.unwrap()).unwrap();
            let history = store.restored_history();
            let messages = history
                .entries()
                .iter()
                .filter_map(|entry| match entry {
                    HistoryEntry::UserMessage(content)
                    | HistoryEntry::AssistantMessage(content) => Some(content.as_str()),
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                messages,
                [
                    "first question",
                    "first answer",
                    "second question",
                    "second answer"
                ]
            );
            assert_eq!(std::fs::read(&original_path).unwrap(), bytes);
        }
    }

    #[test]
    fn retired_commands_are_rejected_and_tui_is_a_managed_alias() {
        for command in ["ask", "trace"] {
            let error = CliArguments::parse(vec![
                command.into(),
                "--repo".into(),
                ".".into(),
                "question".into(),
            ])
            .err()
            .unwrap();
            assert!(error.contains("retired"));
        }
        for args in [
            vec!["tui".into()],
            vec!["tui".into(), "--repo".into(), ".".into()],
        ] {
            let parsed = CliArguments::parse(args).unwrap();

            assert_eq!(parsed.repository_root.as_deref(), Some("."));
        }
    }

    #[test]
    fn id_resume_keeps_workspace_unset_and_rejects_conflicting_or_missing_targets() {
        let parsed =
            CliArguments::parse(vec!["tui".into(), "--resume".into(), "saved-thread".into()])
                .unwrap();
        assert_eq!(parsed.repository_root, None);
        assert_eq!(parsed.resume_id.as_deref(), Some("saved-thread"));
        for args in [
            vec!["tui", "--repo", ".", "--resume", "saved.jsonl"],
            vec!["tui", "--repo", "--debug-compact"],
            vec!["tui", "--resume", "--debug-compact"],
            vec!["tui", "question"],
        ] {
            assert!(CliArguments::parse(args.into_iter().map(str::to_owned).collect()).is_err());
        }
    }

    #[test]
    fn resume_rejects_paths_instead_of_treating_them_as_ids() {
        for id in [
            "saved.jsonl",
            "./saved.jsonl",
            "../saved",
            "C:\\saved.jsonl",
            "a/b",
            "a\\b",
        ] {
            assert!(
                CliArguments::parse(vec!["--resume".into(), id.into()]).is_err(),
                "{id}"
            );
        }
    }

    #[test]
    fn resume_is_a_managed_startup_target_for_both_cli_spellings() {
        for prefix in [vec![], vec!["tui"]] {
            let mut arguments = prefix;
            arguments.extend(["--resume", "saved-thread"]);
            let parsed = CliArguments::parse(arguments.into_iter().map(str::to_owned).collect())
                .expect("file recovery uses the ordinary managed startup");

            assert_eq!(parsed.repository_root, None);
            assert_eq!(parsed.resume_id.as_deref(), Some("saved-thread"));
        }
    }

    #[test]
    fn startup_targets_are_exclusive_and_cannot_be_overwritten() {
        for arguments in [
            vec!["--repo", ".", "--resume", "saved-thread"],
            vec!["--resume", "saved-thread", "--repo", "."],
            vec!["--repo", ".", "--repo", "."],
            vec!["--resume", "saved-thread", "--resume", "other-thread"],
        ] {
            assert!(
                CliArguments::parse(arguments.into_iter().map(str::to_owned).collect()).is_err()
            );
        }
    }

    #[test]
    fn resumed_logging_scope_uses_persisted_repository() {
        let directory = std::env::temp_dir().join(super::new_runtime_id("resume-scope"));
        std::fs::create_dir(&directory).unwrap();
        let repository = clew::RepositoryBinding::new(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/repositories/rust-sample"),
        )
        .unwrap();
        let root = clew::local_data_root::LocalDataRoot::new(directory.clone());
        let catalog = clew::ConversationCatalog::with_data_root(&root, repository.clone()).unwrap();
        let store = catalog.create("resume-scope").unwrap();
        let expected_path = std::fs::canonicalize(store.path()).unwrap();
        drop(store);
        for prefix in [vec![], vec!["tui"]] {
            let mut arguments = prefix;
            arguments.extend(["--resume", "resume-scope"]);
            let target = CliArguments::parse(arguments.into_iter().map(str::to_owned).collect())
                .unwrap()
                .resolve(Some(&root), &clew::i18n::LocaleSnapshot::new("en").unwrap())
                .unwrap();
            assert_eq!(target.repository.root(), repository.root());
            assert_eq!(target.resume_path.as_deref(), Some(expected_path.as_path()));
            assert_eq!(target.arguments.resume_id.as_deref(), Some("resume-scope"));
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn scheduling_settings_are_not_command_line_options() {
        for flag in ["--parallel-tools", "--tool-execution-capacity"] {
            assert!(CliArguments::parse(vec![flag.into(), "2".into()]).is_err());
        }
    }

    #[tokio::test]
    async fn configured_parallel_limits_reach_runtime_and_trace() {
        for source in ["--repo", "--resume"] {
            let arguments =
                CliArguments::parse(vec!["tui".into(), source.into(), "fixture".into()]).unwrap();
            let app_config = super::app_config::AppConfig::parse(
                r#"{"tools":{"parallel_limit":3,"execution_capacity":4}}"#,
            )
            .unwrap();
            let runtime = app_config.execution_runtime();
            let model = DeterministicModel::from_responses([
                ModelResponse::tool_calls(
                    ["A", "B", "C"]
                        .map(|name| ToolCallIntent::new(ProviderCallId::new(name), name, "{}")),
                )
                .unwrap(),
                ModelResponse::final_text("done"),
            ]);
            let mut agent = Agent::with_tool_executor(
                model,
                ScriptedTool::from_results(["A", "B", "C"].map(ToolResult::success)),
                super::execution_limits(&app_config, arguments.debug_compact),
                SessionIdentity::new("config", "config").unwrap(),
            )
            .with_tool_execution_runtime(runtime.clone());
            agent.run_turn("question").await.unwrap();
            let queued: Vec<_> = agent
                .trace_records()
                .iter()
                .filter_map(|record| match record.event() {
                    clew::TraceEvent::ToolQueued {
                        parallel_limit,
                        execution_capacity,
                        ..
                    } => Some((*parallel_limit, *execution_capacity)),
                    _ => None,
                })
                .collect();
            assert_eq!(queued, vec![(Some(3), Some(4)); 3]);
            assert_eq!(runtime.snapshot().completed, 3);
            assert_eq!(runtime.snapshot().running, 0);
        }
    }

    #[test]
    fn tui_accepts_a_repository_without_an_initial_question() {
        let arguments = CliArguments::parse(vec![
            "tui".to_owned(),
            "--repo".to_owned(),
            "fixture".to_owned(),
        ])
        .unwrap();

        assert_eq!(arguments.repository_root.as_deref(), Some("fixture"));
    }

    #[test]
    fn no_arguments_selects_managed_tui_for_the_current_directory() {
        let arguments = CliArguments::parse(Vec::new()).unwrap();

        assert_eq!(arguments.repository_root.as_deref(), Some("."));

        assert_eq!(arguments.resume_id, None);
    }

    #[test]
    fn repository_option_without_a_subcommand_selects_managed_tui() {
        let arguments = CliArguments::parse(vec![
            "--repo".to_owned(),
            "D:\\target-repository".to_owned(),
        ])
        .unwrap();

        assert_eq!(
            arguments.repository_root.as_deref(),
            Some("D:\\target-repository")
        );

        assert_eq!(arguments.resume_id, None);
        assert!(!arguments.debug_compact);
    }

    #[test]
    fn debug_compaction_profile_is_explicit_and_works_with_managed_tui() {
        let arguments = CliArguments::parse(vec![
            "--repo".to_owned(),
            "D:\\target-repository".to_owned(),
            "--debug-compact".to_owned(),
        ])
        .unwrap();

        assert!(arguments.debug_compact);
        assert_eq!(
            arguments.repository_root.as_deref(),
            Some("D:\\target-repository")
        );
        assert_eq!(token_profile(true), (64 * 1024, 4 * 1024, 50 * 1024));
        assert_eq!(token_profile(false), (1_000_000, 64 * 1024, 800_000));
    }

    #[test]
    fn rejects_scripted_as_a_cli_provider() {
        let result = CliArguments::parse(vec![
            "tui".to_owned(),
            "--provider".to_owned(),
            "scripted".to_owned(),
            "--repo".to_owned(),
            "fixture".to_owned(),
            "question".to_owned(),
        ]);
        let error = match result {
            Ok(_) => panic!("scripted must not be accepted as a CLI provider"),
            Err(error) => error,
        };

        assert_eq!(error, "Unknown option: --provider");
    }
}
#[cfg(test)]
#[test]
fn model_profile_selection_reaches_each_cli_entry() {
    let config = app_config::AppConfig::parse(include_str!("../config.example.json")).unwrap();
    for (profile, protocol) in [
        ("strata", clew::ModelProtocol::ChatCompletions),
        ("strata-responses", clew::ModelProtocol::Responses),
    ] {
        for binding in ["--repo", "--resume"] {
            let args = vec![
                "tui".into(),
                "--profile".into(),
                profile.into(),
                binding.into(),
                "fixture".into(),
            ];
            let parsed = CliArguments::parse(args).unwrap();
            let selected = config
                .resolve_model(parsed.profile_name.as_deref())
                .unwrap();
            assert_eq!(selected.context_window_tokens, 262144);
            assert_eq!(selected.model_config().unwrap().protocol(), protocol);
            let _limits = execution_limits_for_model(&config, parsed.debug_compact, &selected);
        }
        let managed = CliArguments::parse(vec!["--profile".into(), profile.into()]).unwrap();

        assert_eq!(managed.profile_name.as_deref(), Some(profile));
        let selected = resolve_model_selection(&config, &managed).unwrap();
        assert_eq!(selected.model_config().unwrap().protocol(), protocol);
    }
    assert!(
        CliArguments::parse(vec![
            "tui".into(),
            "--profile".into(),
            "--repo".into(),
            "fixture".into(),
            "q".into()
        ])
        .is_err()
    );
    assert!(
        CliArguments::parse(vec![
            "tui".into(),
            "--provider".into(),
            "deepseek".into(),
            "--profile".into(),
            "strata".into(),
            "--repo".into(),
            "fixture".into(),
            "q".into()
        ])
        .is_err()
    );
}

#[cfg(test)]
#[test]
fn missing_model_or_credentials_never_create_a_managed_thread() {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let fixture = env::temp_dir().join(format!("managed-preflight-{}-{stamp}", std::process::id()));
    fs::create_dir(&fixture).unwrap();
    let repository_path = fixture.join("repository");
    fs::create_dir(&repository_path).unwrap();
    let repository = RepositoryBinding::new(repository_path).unwrap();
    let catalog = ConversationCatalog::at(fixture.join("app-data"), repository).unwrap();
    assert!(create_managed_conversation(&catalog, None).is_err());
    assert!(catalog.list().unwrap().is_empty());
    let variable = format!("CLEW_ABSENT_TEST_KEY_{stamp}");
    let text = include_str!("../config.example.json").replace("DEEPSEEK_API_KEY", &variable);
    let model = app_config::AppConfig::parse(&text)
        .unwrap()
        .resolve_model(Some("deepseek"))
        .unwrap();
    assert!(create_managed_conversation(&catalog, Some(&model)).is_err());
    assert!(catalog.list().unwrap().is_empty());
    fs::remove_dir_all(fixture).unwrap();
}

#[tokio::test]
async fn worktree_cli_default_is_shared_and_explicit_creation_preserves_dirty_source() {
    let root = tempfile::tempdir().unwrap();
    let repo = root.path().join("repo");
    fs::create_dir(&repo).unwrap();
    for args in [
        &["init"][..],
        &["config", "user.name", "fixture"],
        &["config", "user.email", "fixture@localhost"],
    ] {
        assert!(
            std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    fs::write(repo.join("a"), "base").unwrap();
    for args in [&["add", "."][..], &["commit", "-m", "fixture"]] {
        assert!(
            std::process::Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    }
    fs::write(repo.join("a"), "dirty").unwrap();
    let data = LocalDataRoot::new(root.path().join("state"));
    let locale = LocaleSnapshot::new("en").unwrap();
    let args = vec!["--repo".into(), repo.to_string_lossy().into_owned()];
    let ordinary = CliArguments::parse(args.clone())
        .unwrap()
        .resolve(Some(&data), &locale)
        .unwrap();
    assert_eq!(ordinary.repository, RepositoryBinding::new(&repo).unwrap());
    assert!(
        clew::worktrees::ManagedWorktree::list(&data, &repo)
            .unwrap()
            .is_empty()
    );
    let mut isolated = args;
    isolated.push("--worktree".into());
    let target = CliArguments::parse(isolated)
        .unwrap()
        .resolve(Some(&data), &locale)
        .unwrap();
    assert_ne!(target.repository, ordinary.repository);
    assert_eq!(
        fs::read(target.repository.root().join("a")).unwrap(),
        b"dirty"
    );
    assert_eq!(fs::read(repo.join("a")).unwrap(), b"dirty");
    let catalog = ConversationCatalog::with_data_root(&data, ordinary.repository.clone()).unwrap();
    let source = catalog.create("source-thread").unwrap();
    let source_path = source.path().to_owned();
    struct WorktreeFixtureModel;
    impl clew::Model for WorktreeFixtureModel {
        async fn sample(
            &mut self,
            _: clew::ModelRequest,
        ) -> Result<clew::ModelResponse, clew::ModelError> {
            Ok(clew::ModelResponse::final_text("saved result"))
        }
    }
    let mut agent = clew::Agent::new(
        WorktreeFixtureModel,
        clew::AgentLimits::new(1, 1024 * 1024).unwrap(),
        clew::SessionIdentity::new("source-thread", "session").unwrap(),
    )
    .with_thread_store(source)
    .unwrap();
    agent.run_turn("saved goal").await.unwrap();
    drop(agent);
    let before = fs::read(&source_path).unwrap();
    let fork = CliArguments::parse(vec![
        "--resume".into(),
        "source-thread".into(),
        "--worktree".into(),
    ])
    .unwrap()
    .resolve(Some(&data), &locale)
    .unwrap();
    let fork_path = fork.resume_path.unwrap();
    assert_ne!(fork_path, source_path);
    assert_eq!(
        JsonlThreadStore::inspect(&fork_path).unwrap().repository(),
        &fork.repository
    );
    assert!(
        fs::read_to_string(fork_path)
            .unwrap()
            .contains("saved goal")
    );
    assert_eq!(fs::read(source_path).unwrap(), before);
}
