use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::i18n::{LocaleSnapshot, messages};
use codebase_agent::project_instructions::GlobalInstructionSource;
use codebase_agent::{
    AgentLimits, ConversationCatalog, JsonlThreadStore, RepositoryBinding, TokenContextPolicy,
};
use codebase_agent::{local_data_root::LocalDataRoot, logging};
#[cfg(test)]
mod skills_live_check;
use model_management::{DEBUG_OUTPUT_RESERVE_TOKENS, apply_debug_model};
use serde_json::json;
use tracing::Instrument;

mod access_diagnostics;
mod app_config;
mod config_store;
mod conversation_title;
mod credentials;
#[cfg(test)]
mod live_reasoning_tests;
mod model_budget;
mod model_capabilities;
mod model_catalog;
mod model_facts;
mod model_management;
mod model_memory;
mod model_metadata;
mod model_probe;
mod model_runtime;
mod runtime_entry;
mod siwc_management;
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
        .expect("the configured token context policy must be valid");
    AgentLimits::new(config.parallel_tools(), REQUEST_SIZE_SAFETY_LIMIT_BYTES)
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
    runtime_entry::run(application_main)
}

async fn application_main() -> ExitCode {
    let mut raw_arguments = env::args().skip(1).collect::<Vec<_>>();
    let data_root = LocalDataRoot::resolve().map_err(|error| error.to_string());
    let environment_language = env::var("CODEBASE_AGENT_LANG").ok();
    let system_languages = codebase_agent::application_settings::system_language::detect();
    let fallback = codebase_agent::application_settings::LanguageController::new(
        data_root.as_ref().ok(),
        None,
        environment_language.as_deref(),
        &system_languages,
    )
    .expect("implicit language resolution always has English fallback");
    let global =
        match codebase_agent::application_settings::startup::parse_prefix(&mut raw_arguments) {
            Ok(global) => global,
            Err(error) => {
                eprintln!("{}", fallback.selection.locale.format(&error));
                return ExitCode::FAILURE;
            }
        };
    let controller = match codebase_agent::application_settings::LanguageController::new(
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
    let filter = global
        .log_filter
        .or_else(|| env::var("CODEBASE_AGENT_LOG").ok());
    // Read-only diagnostics must remain available when log writes have failed.
    if raw_arguments.as_slice() == ["logs"] {
        let Ok(root) = &data_root else {
            eprintln!("{}", locale.format(&messages::cli_data_unavailable()));
            return ExitCode::FAILURE;
        };
        let directory = root.logs_dir();
        let mut report = json!({"directory": directory, "filter": filter.as_deref().unwrap_or("codebase_agent=info")});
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
    let startup = if raw_arguments
        .first()
        .is_some_and(|value| matches!(value.as_str(), "thread" | "config"))
    {
        None
    } else {
        Some(
            CliArguments::parse_localized(raw_arguments.clone(), &locale)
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
    let command = match raw_arguments.first().map(String::as_str) {
        Some("thread") => "thread",
        Some("config") => "config",
        Some("logs") => "logs",
        _ => "tui_or_invalid",
    };
    let operation_id = logging::new_operation_id();
    let operation = tracing::info_span!(target: "codebase_agent::application", "command", operation_id = operation_id.as_str(), command);
    operation.in_scope(
        || tracing::info!(target: "codebase_agent::application", event = "application_started"),
    );
    let started = std::time::Instant::now();
    // Keep the dispatch future out of the outer application's state and its
    // debug-build construction/move temporaries.
    let result = Box::pin(
        run(
            raw_arguments,
            startup,
            data_root.as_ref().ok(),
            language.clone(),
        )
        .instrument(operation.clone()),
    )
    .await;
    if result.is_ok() {
        operation.in_scope(|| tracing::info!(target: "codebase_agent::application", event = "application_finished", result = "completed", elapsed_ms = started.elapsed().as_millis() as u64));
    } else {
        operation.in_scope(|| tracing::error!(target: "codebase_agent::application", event = "application_finished", result = "failed", elapsed_ms = started.elapsed().as_millis() as u64));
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
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn logging_repositories(arguments: &[String]) -> Result<Vec<PathBuf>, &'static str> {
    if arguments.first().is_some_and(|value| value == "logs") {
        return Ok(Vec::new());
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
    startup: Option<Result<StartupTarget, String>>,
    data_root: Option<&LocalDataRoot>,
    language: codebase_agent::application_settings::SharedLanguage,
) -> Result<(), String> {
    let locale = language.lock().unwrap().selection.locale.clone();
    if raw_arguments.first().map(String::as_str) == Some("thread") {
        return run_thread_command(&raw_arguments[1..], &locale);
    }
    if raw_arguments.first().map(String::as_str) == Some("config") {
        return run_config_command(&raw_arguments[1..], data_root, &locale);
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
    let config_store = config_store::ConfigStore::new(config_path, Some(target.repository.root()))?;
    let snapshot = config_store
        .load()
        .unwrap_or_else(config_store::ConfigSnapshot::unreadable);
    let mut management = model_management::ModelManagement::new(config_store, snapshot);
    management.set_debug_compact(arguments.debug_compact);
    let selected = management
        .selection(arguments.profile_name.as_deref())
        .map_err(|error| locale.text(&error))?
        .map(|model| apply_debug_model(model, arguments.debug_compact));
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
    language: codebase_agent::application_settings::SharedLanguage,
) -> Result<(), String> {
    let locale = language.lock().unwrap().selection.locale.clone();
    let StartupTarget {
        arguments,
        repository,
        resume_path,
    } = target;
    let startup_settings = management
        .config()
        .unwrap_or_else(|_| app_config::AppConfig::parse("{}").expect("default tool settings"));
    let repository_root = repository.root().display().to_string();
    let application_root =
        data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
    let catalog = ConversationCatalog::with_data_root(application_root, repository.clone())
        .map_err(|error| {
            if error == codebase_agent::ConversationCatalogError::StateInsideRepository {
                locale.format(&messages::cli_workspace_contains_data())
            } else {
                locale.format(&messages::cli_catalog_failed(format!("{error:?}")))
            }
        })?;
    let tool_runtime = startup_settings.execution_runtime();
    let skill_environment = skill_environment(data_root, &management.view().path)?;
    let factory = model_runtime::SessionFactory::new(
        repository,
        startup_settings.clone(),
        tool_runtime.clone(),
        arguments.debug_compact,
    )
    .with_global_instruction_source(GlobalInstructionSource::Directory(
        application_root.path().to_owned(),
    ))
    .with_skill_environment(skill_environment);
    let management = std::sync::Arc::new(std::sync::Mutex::new(management));
    let mut runtime = model_runtime::ModelRuntime::new(selected_model);
    if let Some(path) = resume_path {
        runtime
            .switch_thread(&factory, path)
            .map_err(|error| locale.text(&error))?;
        if runtime.thread_id.as_deref() != arguments.resume_id.as_deref() {
            return Err(locale.format(&messages::cli_thread_recovery("thread identity changed")));
        }
    }
    let mut initial_question = None;
    let mut preferences = tui::TuiPreferences::default();
    let mut collaboration = subagent_tools::CollaborationOwner::default();

    let mut terminal = tui::TerminalHost::new(language.clone())?;
    let result = async {
        loop {
            collaboration
                .retain_parent(runtime.thread_id.as_deref())
                .await;
            management.lock().unwrap().publish_current(
                runtime.current(),
                runtime.ready(),
                runtime.error.as_ref(),
            );
            let model_profiles = managed_model_items(&management.lock().unwrap());
            let mut context = tui::ManagedTuiContext {
                catalog: catalog.clone(),
                current_path: runtime.thread_path.clone(),
                model_management: Some(management.clone()),
                collaboration: runtime
                    .thread_id
                    .as_deref()
                    .and_then(|parent| collaboration.view(parent)),
            };
            if runtime.thread_path.is_none() {
                match factory.workspace_skills() {
                    Ok(session) => {
                        preferences.set_workspace_skills(session, factory.tool_runtime())
                    }
                    Err(error) => {
                        preferences.set_workspace_skills(None, factory.tool_runtime());
                        preferences.workspace_skills_failed(error);
                    }
                }
            }
            let outcome = if let Some(mut prepared) = runtime.take_prepared() {
                preferences.set_file_search(
                    prepared
                        .permissions
                        .clone()
                        .and_then(|permissions| factory.file_search_source(permissions).ok()),
                    factory.tool_runtime(),
                );
                collaboration
                    .retain_permissions(prepared.permissions.as_ref())
                    .await;
                if let Some(broker) = collaboration.approval_broker(&prepared.thread_id) {
                    prepared = factory
                        .reuse_approval_broker(
                            prepared,
                            broker,
                            &runtime.snapshot().expect("prepared model").config,
                        )
                        .map_err(|error| {
                            language
                                .lock()
                                .unwrap()
                                .selection
                                .locale
                                .text(&error.message())
                        })?;
                }
                let turn_model = prepared.turn_model.clone();
                let child_factory = factory
                    .clone()
                    .with_parent_permissions(prepared.permissions.clone())
                    .with_parent_instruction_discovery(prepared.instruction_discovery.clone())
                    .with_parent_approval_broker(prepared.agent.approval_broker())
                    .with_cache_root_thread_id(prepared.thread_id.clone())
                    .with_global_instruction_source(GlobalInstructionSource::Inherited(
                        prepared.global_instructions.clone(),
                    ));
                let session = collaboration.attach(&prepared.thread_id, &child_factory, &catalog);
                context.collaboration = collaboration.view(&prepared.thread_id);
                let inbox = session.inbox();
                let (settings, accounts_root) = {
                    let management = management.lock().unwrap();
                    (
                        management
                            .config()
                            .unwrap_or_else(|_| startup_settings.clone()),
                        management.accounts_root(),
                    )
                };
                let snapshot = runtime
                    .snapshot()
                    .expect("prepared session has a frozen model")
                    .clone();
                terminal.titles.model = Some(snapshot.config.clone());
                terminal.titles.turn_model = Some(turn_model.clone());
                let agent = prepared
                    .agent
                    .map_tool_executor(|tools| {
                        subagent_tools::SubagentTools::new(
                            tools,
                            session,
                            snapshot,
                            settings,
                            accounts_root,
                        )
                    })
                    .with_collaboration_inbox(inbox);
                let restored_session = initial_question
                    .is_none()
                    .then(|| agent.restored_session_view());
                let (observer, receiver) = tui::observation_channel();
                let outcome = terminal
                    .run_agent(
                        agent.with_run_observer(observer),
                        receiver,
                        tui::TuiMetadata {
                            access_context: runtime
                                .current()
                                .map(access_diagnostics::AccessContext::from_model)
                                .unwrap_or_default(),
                            thread_id: prepared.thread_id,
                            session_id: prepared.session_id,
                            repository_root: repository_root.clone(),
                            model_presentation: runtime.current().map(|model| model.presentation()),
                            model_profiles,
                            restored_session,
                            recovery_events: prepared.recovery_events,
                            instruction_notice: prepared.instruction_notice,
                            initial_question: initial_question.take(),
                        },
                        Some(context),
                        &mut preferences,
                    )
                    .await?;
                runtime.adopt_turn_model(turn_model.snapshot.lock().unwrap().clone());
                outcome
            } else {
                // Preview completion uses the same configuration and protected
                // application-data roots as a newly assembled session.
                let source = factory
                    .session_permissions(&application_root.threads_dir().join("preview"))
                    .ok()
                    .and_then(|permissions| factory.file_search_source(permissions).ok());
                preferences.set_file_search(source, factory.tool_runtime());
                terminal
                    .run_blank(
                        tui::TuiMetadata {
                            access_context: runtime
                                .current()
                                .map(access_diagnostics::AccessContext::from_model)
                                .unwrap_or_default(),
                            thread_id: runtime.thread_id.clone().unwrap_or_else(|| {
                                if runtime.thread_path.is_some() {
                                    "unrecovered".to_owned()
                                } else {
                                    "new".to_owned()
                                }
                            }),
                            session_id: "not-started".to_owned(),
                            repository_root: repository_root.clone(),
                            model_presentation: runtime.current().map(|model| model.presentation()),
                            model_profiles,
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
                tui::TuiOutcome::NewConversation => runtime.new_conversation(),
                tui::TuiOutcome::DeleteConversation(path) => {
                    match runtime.delete_conversation(&factory, &catalog, &path) {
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
                        let mut management = management.lock().unwrap();
                        management.poll();
                        management.can_submit()
                    };
                    let initial_factory = factory
                        .clone()
                        .with_initial_approval_mode(preferences.initial_permission_mode());
                    match admission.and_then(|_| runtime.start_question(&initial_factory, &catalog))
                    {
                        Ok(()) => initial_question = Some(question),
                        Err(error) => {
                            preferences.submission_failed(question, error);
                        }
                    }
                }
                tui::TuiOutcome::SelectModel(choice) => {
                    let candidate = management.lock().unwrap().resolve_choice(&choice);
                    let result = if choice.new_thread {
                        runtime.choose_new_conversation(candidate)
                    } else {
                        runtime.choose(&factory, candidate)
                    };
                    match result {
                        Ok(()) => {
                            if let Some(snapshot) = runtime.snapshot() {
                                management.lock().unwrap().remember_selection(snapshot);
                            }
                            if choice.new_thread {
                                preferences.new_selection_conversation();
                            }
                        }
                        Err(error) => {
                            preferences.selection_failed(choice, error.clone());
                        }
                    }
                }
                tui::TuiOutcome::SwitchModel(profile) => {
                    let candidate = {
                        let mut management = management.lock().unwrap();
                        management.poll();
                        management.resolve(&profile)
                    };
                    if let Err(error) = runtime.choose(&factory, candidate) {
                        preferences.model_selection_failed(error.message().into());
                    }
                }
                tui::TuiOutcome::SwitchConversation(path) => {
                    match runtime.switch_thread(&factory, path) {
                        Ok(()) => preferences.conversation_switched(),
                        Err(error) => preferences.session_operation_failed(error),
                    }
                }
            }
        }
    }
    .await;
    tool_runtime.request_shutdown();
    collaboration.shutdown().await;
    if !tool_runtime.shutdown_and_wait(Duration::from_secs(5)).await {
        tracing::warn!(
            event = "tool_shutdown_unconfirmed",
            count = tool_runtime.snapshot().running
        );
    }
    terminal.finish(result)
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

fn skill_environment(
    data_root: Option<&LocalDataRoot>,
    config_path: &Path,
) -> Result<model_runtime::SkillEnvironment, String> {
    #[cfg(windows)]
    let home = std::env::var_os("USERPROFILE");
    #[cfg(not(windows))]
    let home = std::env::var_os("HOME");
    Ok(model_runtime::SkillEnvironment {
        application: data_root
            .cloned()
            .ok_or_else(|| "application data directory unavailable".to_owned())?,
        home: home
            .map(PathBuf::from)
            .ok_or_else(|| "user home directory unavailable".to_owned())?,
        discovery_directory: std::env::current_dir().map_err(|error| error.to_string())?,
        config_path: config_path.to_owned(),
    })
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

fn run_thread_command(arguments: &[String], locale: &LocaleSnapshot) -> Result<(), String> {
    let usage = locale.format(&messages::cli_thread_usage());
    let Some(action) = arguments.first().map(String::as_str) else {
        return Err(usage.to_owned());
    };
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
            let mut store = JsonlThreadStore::open(&state).map_err(|error| {
                locale.format(&messages::cli_thread_recovery(format!("{error:?}")))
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
    profile_name: Option<String>,
    repository_root: Option<String>,
    resume_id: Option<String>,
    debug_compact: bool,
    config_path: Option<String>,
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
        let (repository, resume_path) = if let Some(id) = &self.resume_id {
            let root = data_root.ok_or_else(|| locale.format(&messages::cli_data_unavailable()))?;
            let inspection =
                ConversationCatalog::find_thread(root, id).map_err(|error| match error {
                    codebase_agent::ConversationCatalogError::InvalidConversationId => {
                        locale.format(&messages::cli_resume_invalid())
                    }
                    codebase_agent::ConversationCatalogError::ThreadNotFound => {
                        locale.format(&messages::cli_resume_not_found(id))
                    }
                    codebase_agent::ConversationCatalogError::AmbiguousThreadId => {
                        locale.format(&messages::cli_resume_ambiguous(id))
                    }
                    error => locale.format(&messages::cli_thread_recovery(format!("{error:?}"))),
                })?;
            let path = fs::canonicalize(inspection.path()).map_err(|error| {
                locale.format(&messages::cli_thread_recovery(format!("{error:?}")))
            })?;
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

    fn parse_localized(arguments: Vec<String>, locale: &LocaleSnapshot) -> Result<Self, String> {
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
        let mut profile_name = None;
        let mut repository_root = None;
        let mut resume_id = None;
        let mut debug_compact = false;
        let mut config_path = None;
        let mut index = usize::from(explicit_tui);
        while index < arguments.len() {
            match arguments[index].as_str() {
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
                value if value.starts_with("--") => {
                    return Err(locale.format(&messages::cli_option_unknown(value)));
                }
                _ => break,
            }
        }

        if repository_root.is_some() && resume_id.is_some() {
            return Err(locale.format(&messages::cli_binding_exclusive()));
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
            profile_name,
            repository_root,
            resume_id,
            debug_compact,
            config_path,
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

    use codebase_agent::{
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
            let locale = codebase_agent::i18n::LocaleSnapshot::new(id).unwrap();
            let error = CliArguments::parse_localized(vec!["--provider".into()], &locale)
                .err()
                .unwrap();
            assert_eq!(error, expected);
            let usage = super::run_thread_command(&[], &locale).unwrap_err();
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
        let repository = codebase_agent::RepositoryBinding::new(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/repositories/rust-sample"),
        )
        .unwrap();
        let directory = std::env::temp_dir().join(super::new_runtime_id("model-switch"));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("thread.jsonl");
        let initial_store =
            codebase_agent::JsonlThreadStore::create(&path, "same-thread", &repository).unwrap();
        drop(initial_store);
        for (index, name) in ["strata", "deepseek", "strata"].into_iter().enumerate() {
            let selected = config.resolve_model(Some(name)).unwrap();
            let store = codebase_agent::JsonlThreadStore::open(&path).unwrap();
            assert_eq!(store.thread_id(), "same-thread");
            assert_eq!(store.history_len(), index * 4 + usize::from(index > 0));
            assert_eq!(
                store
                    .restored_history()
                    .entries()
                    .iter()
                    .filter(|entry| matches!(entry, codebase_agent::HistoryEntry::WorldState(_)))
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
                codebase_agent::ToolRegistry::new(repository.clone()),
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
        let store = codebase_agent::JsonlThreadStore::open(&path).unwrap();
        assert_eq!(store.history_len(), 13);
        assert_eq!(
            store
                .restored_history()
                .entries()
                .iter()
                .filter(|entry| matches!(entry, codebase_agent::HistoryEntry::WorldState(_)))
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
        use codebase_agent::{AgentLimits, HistoryEntry, JsonlThreadStore};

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
        let data = codebase_agent::local_data_root::LocalDataRoot::new(directory.join("data"));
        let locale = codebase_agent::i18n::LocaleSnapshot::new("en").unwrap();
        let startup = CliArguments::parse(vec!["--repo".into(), workspace.display().to_string()])
            .unwrap()
            .resolve(Some(&data), &locale)
            .unwrap();
        assert!(startup.resume_path.is_none());
        assert!(!data.path().exists());

        let catalog =
            codebase_agent::ConversationCatalog::with_data_root(&data, startup.repository.clone())
                .unwrap();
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
        let repository = codebase_agent::RepositoryBinding::new(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/repositories/rust-sample"),
        )
        .unwrap();
        let root = codebase_agent::local_data_root::LocalDataRoot::new(directory.clone());
        let catalog =
            codebase_agent::ConversationCatalog::with_data_root(&root, repository.clone()).unwrap();
        let store = catalog.create("resume-scope").unwrap();
        let expected_path = std::fs::canonicalize(store.path()).unwrap();
        drop(store);
        for prefix in [vec![], vec!["tui"]] {
            let mut arguments = prefix;
            arguments.extend(["--resume", "resume-scope"]);
            let target = CliArguments::parse(arguments.into_iter().map(str::to_owned).collect())
                .unwrap()
                .resolve(
                    Some(&root),
                    &codebase_agent::i18n::LocaleSnapshot::new("en").unwrap(),
                )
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
                    codebase_agent::TraceEvent::ToolQueued {
                        parallel_limit,
                        execution_capacity,
                        ..
                    } => Some((*parallel_limit, *execution_capacity)),
                    _ => None,
                })
                .collect();
            assert_eq!(queued, vec![(3, 4); 3]);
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
        ("strata", codebase_agent::ModelProtocol::ChatCompletions),
        ("strata-responses", codebase_agent::ModelProtocol::Responses),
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
    let variable = format!("CODEBASE_AGENT_ABSENT_TEST_KEY_{stamp}");
    let text = include_str!("../config.example.json").replace("DEEPSEEK_API_KEY", &variable);
    let model = app_config::AppConfig::parse(&text)
        .unwrap()
        .resolve_model(Some("deepseek"))
        .unwrap();
    assert!(create_managed_conversation(&catalog, Some(&model)).is_err());
    assert!(catalog.list().unwrap().is_empty());
    fs::remove_dir_all(fixture).unwrap();
}
