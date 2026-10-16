use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;
use std::time::{SystemTime, UNIX_EPOCH};

use codebase_agent::{
    Agent, AgentLimits, ConversationCatalog, FinalAnswer, JsonlThreadStore, ModelCompactor,
    ModelRetryPolicy, ProductionModel, RepositoryBinding, SessionIdentity, ThreadRecoveryEvent,
    TokenContextPolicy, ToolRegistry, TraceEvent, TraceRecord, TurnError,
};
use codebase_agent::{local_data_root::LocalDataRoot, logging};
use serde_json::{Value, json};
use tracing::Instrument;

mod access_diagnostics;
mod app_config;
mod config_store;
mod credentials;
#[cfg(test)]
mod live_reasoning_tests;
mod model_budget;
mod model_capabilities;
mod model_catalog;
mod model_management;
mod model_memory;
mod model_metadata;
mod model_probe;
mod model_runtime;
mod siwc_management;
mod tui;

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
const DEBUG_OUTPUT_RESERVE_TOKENS: u64 = 4 * 1024;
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

fn resolve_model_selection(
    config: &app_config::AppConfig,
    arguments: &CliArguments,
) -> Result<app_config::ResolvedModel, String> {
    config.resolve_model(arguments.profile_name.as_deref())
}

#[tokio::main]
async fn main() -> ExitCode {
    let mut raw_arguments = env::args().skip(1).collect::<Vec<_>>();
    // Logging options are a global prefix, never interpreted inside a question.
    let explicit_filter = if raw_arguments
        .first()
        .is_some_and(|value| value == "--log-filter")
    {
        raw_arguments.remove(0);
        if raw_arguments.is_empty() {
            eprintln!("--log-filter requires a filter");
            return ExitCode::FAILURE;
        }
        Some(raw_arguments.remove(0))
    } else {
        None
    };
    let filter = explicit_filter.or_else(|| env::var("CODEBASE_AGENT_LOG").ok());
    let data_root = LocalDataRoot::resolve().map_err(|error| error.to_string());
    // Read-only diagnostics must remain available when log writes have failed.
    if raw_arguments.as_slice() == ["logs"] {
        let Ok(root) = &data_root else {
            eprintln!("local data root unavailable");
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
    let roots = logging_repositories(&raw_arguments);
    let mut log = match (&data_root, &roots) {
        (Ok(root), Ok(roots)) => logging::initialize(&root.logs_dir(), roots, filter.as_deref()),
        (Err(_), _) => Err("log_root_unavailable"),
        (_, Err(_)) => Err("log_scope_unavailable"),
    };
    if let Err(reason) = &log {
        // An invalid command/binding has its own original CLI error. Skipping
        // logging before write authorization is known is not a storage fault.
        if !matches!(*reason, "log_scope_unavailable" | "repository_unavailable") {
            eprintln!("diagnostic logging unavailable: {reason}");
        }
    }
    let command = match raw_arguments.first().map(String::as_str) {
        Some("ask") => "ask",
        Some("trace") => "trace",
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
    let result = run(raw_arguments, data_root.as_ref().ok())
        .instrument(operation.clone())
        .await;
    if result.is_ok() {
        operation.in_scope(|| tracing::info!(target: "codebase_agent::application", event = "application_finished", result = "completed", elapsed_ms = started.elapsed().as_millis() as u64));
    } else {
        operation.in_scope(|| tracing::error!(target: "codebase_agent::application", event = "application_finished", result = "failed", elapsed_ms = started.elapsed().as_millis() as u64));
    }
    if let Ok(guard) = &mut log {
        guard.shutdown();
        let health = guard.health();
        if health.shutdown_timeout {
            eprintln!(
                "diagnostic logging shutdown timed out; final records and health summary may be unavailable"
            );
        }
        if health.dropped
            + health.write_failures
            + health.maintenance_failures
            + health.oversized
            + health.contention_dropped
            > 0
        {
            eprintln!(
                "diagnostic logging: dropped={}, write_failures={}, maintenance_failures={}, oversized={}, contention_dropped={}",
                health.dropped,
                health.write_failures,
                health.maintenance_failures,
                health.oversized,
                health.contention_dropped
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
    let parsed = CliArguments::parse(arguments.to_vec()).map_err(|_| "repository_unavailable")?;
    if let Some(root) = parsed.repository_root {
        return Ok(vec![PathBuf::from(root)]);
    }
    let state = parsed.resume_path.ok_or("repository_unavailable")?;
    Ok(vec![
        JsonlThreadStore::inspect(state)
            .map_err(|_| "repository_unavailable")?
            .repository()
            .root()
            .to_owned(),
    ])
}

async fn run(raw_arguments: Vec<String>, data_root: Option<&LocalDataRoot>) -> Result<(), String> {
    if raw_arguments.first().map(String::as_str) == Some("thread") {
        return run_thread_command(&raw_arguments[1..]);
    }
    if raw_arguments.first().map(String::as_str) == Some("config") {
        return run_config_command(&raw_arguments[1..], data_root);
    }
    let arguments = CliArguments::parse(raw_arguments)?;
    let config_path = arguments
        .config_path
        .clone()
        .map(PathBuf::from)
        .map(Ok)
        .unwrap_or_else(|| {
            data_root
                .map(LocalDataRoot::config_path)
                .ok_or_else(|| "local data root unavailable; select --config".to_owned())
        })?;
    let config_store = config_store::ConfigStore::new(
        config_path,
        arguments.repository_root.as_deref().map(Path::new),
    )?;
    let snapshot = match config_store.load() {
        Ok(snapshot) => snapshot,
        Err(error) if arguments.managed_tui => config_store::ConfigSnapshot::unreadable(error),
        Err(error) => return Err(error),
    };
    if arguments.managed_tui {
        let mut management = model_management::ModelManagement::new(config_store, snapshot);
        management.set_debug_compact(arguments.debug_compact);
        let selected = management
            .selection(arguments.profile_name.as_deref())?
            .map(|model| apply_debug_model(model, arguments.debug_compact));
        return run_managed_tui(arguments, management, selected, data_root).await;
    }
    let document = snapshot.document.map_err(|error| {
        format!(
            "invalid application config {}: {error}",
            config_store.path().display()
        )
    })?;
    let app_config = app_config::AppConfig::from_document(&document)?;
    let mut selected_model = resolve_model_selection(&app_config, &arguments)?
        .with_accounts_root(siwc_management::accounts_root(config_store.path()));
    if selected_model.backend() == app_config::ServiceBackend::ChatgptSiwc {
        if let Some(path) = &arguments.resume_path {
            let inspection = JsonlThreadStore::inspect(path)
                .map_err(|error| format!("thread recovery failed: {error:?}"))?;
            config_store::ConfigStore::new(
                config_store.path(),
                Some(inspection.repository().root()),
            )?
            .ensure_writable()
            .map_err(|error| error.to_string())?;
        } else {
            config_store
                .ensure_writable()
                .map_err(|error| error.to_string())?;
        }
    }
    selected_model = apply_debug_model(selected_model, arguments.debug_compact);
    let model_config = selected_model.model_config()?;

    let (repository, thread_store, thread_id, recovery_events, restored_history_entries) =
        if let Some(path) = &arguments.resume_path {
            let store = JsonlThreadStore::open(path)
                .map_err(|error| format!("thread recovery failed: {error:?}"))?;
            let repository = store.repository().clone();
            let thread_id = store.thread_id().to_owned();
            let recovery_events = store.recovery_events().to_vec();
            let history_entries = store.history_len();
            (
                repository,
                Some(store),
                thread_id,
                recovery_events,
                Some(history_entries),
            )
        } else {
            let repository = RepositoryBinding::new(
                arguments
                    .repository_root
                    .as_deref()
                    .expect("a non-resume command requires --repo"),
            )
            .map_err(|error| format!("repository binding failed: {error:?}"))?;
            (
                repository,
                None,
                new_runtime_id("ephemeral-thread"),
                Vec::new(),
                None,
            )
        };
    let repository_root = repository.root().display().to_string();
    let timing = selected_model.timing();
    let model = ProductionModel::new(model_config.clone());
    let compactor = ModelCompactor::new(ProductionModel::new(model_config));
    let tools = ToolRegistry::new(repository);
    let limits = execution_limits_for_model(&app_config, arguments.debug_compact, &selected_model);
    let session_id = new_runtime_id("session");
    let identity = SessionIdentity::new(thread_id.clone(), session_id.clone())
        .expect("the CLI lifecycle identity must be valid");
    let mut agent = Agent::with_tool_executor(model, tools, limits, identity)
        .with_tool_execution_runtime(app_config.execution_runtime())
        .with_auto_compactor(compactor, AUTO_COMPACT_THRESHOLD_BYTES)
        .expect("the fixed auto-compaction threshold must be valid")
        .with_model_request_timing(timing)
        .with_model_retry_policy(
            ModelRetryPolicy::new(MODEL_RETRY_ATTEMPTS, MODEL_RETRY_INITIAL_BACKOFF)
                .expect("fixed model retry policy must be valid"),
        )
        .expect("model retries require configured request timing");
    if let Some(store) = thread_store {
        agent = agent
            .with_thread_store(store)
            .map_err(|error| format!("thread recovery failed: {error:?}"))?;
    }
    let restored_session = restored_history_entries
        .is_some()
        .then(|| agent.restored_session_view());

    if arguments.view == "tui" {
        let (observer, receiver) = tui::observation_channel();
        agent = agent.with_run_observer(observer);
        return tui::run(
            agent,
            receiver,
            tui::TuiMetadata {
                access_context: access_diagnostics::AccessContext::from_model(&selected_model),
                thread_id,
                session_id,
                repository_root,
                model_identity: selected_model.identity(),
                model_presentation: Some(selected_model.presentation()),
                model_profiles: Vec::new(),
                restored_session,
                recovery_events,
                initial_question: None,
                initial_status: None,
            },
            None,
        )
        .await
        .map(|_| ());
    }

    let result = agent
        .run_turn(
            arguments
                .question
                .expect("ask and trace require a question"),
        )
        .await;

    match arguments.view.as_str() {
        "ask" => println!(
            "{}",
            project_ask_with_context(
                result,
                access_diagnostics::AccessContext::from_model(&selected_model)
            )?
        ),
        "trace" => {
            for line in project_trace(
                &thread_id,
                &recovery_events,
                agent.trace_records(),
                result.is_ok(),
            ) {
                println!("{line}");
            }
        }
        _ => unreachable!(),
    }
    Ok(())
}

async fn run_managed_tui(
    arguments: CliArguments,
    management: model_management::ModelManagement,
    selected_model: Option<app_config::ResolvedModel>,
    data_root: Option<&LocalDataRoot>,
) -> Result<(), String> {
    let startup_settings = management
        .config()
        .unwrap_or_else(|_| app_config::AppConfig::parse("{}").expect("default tool settings"));
    let repository = RepositoryBinding::new(
        arguments
            .repository_root
            .as_deref()
            .expect("managed workspace"),
    )
    .map_err(|error| format!("repository binding failed: {error:?}"))?;
    let repository_root = repository.root().display().to_string();
    let catalog = ConversationCatalog::with_data_root(
        data_root.ok_or("local data root unavailable")?,
        repository.clone(),
    )
    .map_err(|error| format!("conversation catalog failed: {error:?}"))?;
    let tool_runtime = startup_settings.execution_runtime();
    let factory = model_runtime::SessionFactory::new(
        repository,
        startup_settings,
        tool_runtime,
        arguments.debug_compact,
    );
    let management = std::sync::Arc::new(std::sync::Mutex::new(management));
    let mut runtime = model_runtime::ModelRuntime::new(selected_model);
    let mut initial_question = None;
    let mut initial_status = runtime
        .current()
        .is_none()
        .then(|| "未选择模型；F4选择，/configure配置接入".to_owned());
    let mut preferences = tui::TuiPreferences::default();

    let mut terminal = tui::TerminalHost::new()?;
    let result = async {
        loop {
            management.lock().unwrap().publish_current(
                runtime.current(),
                runtime.ready(),
                runtime.error.as_deref(),
            );
            let model_profiles = managed_model_items(&management.lock().unwrap());
            let model_identity = management
                .lock()
                .unwrap()
                .view()
                .current_identity
                .unwrap_or_else(|| "未选择模型".to_owned());
            let context = tui::ManagedTuiContext {
                catalog: catalog.clone(),
                current_path: runtime.thread_path.clone(),
                model_management: Some(management.clone()),
            };
            let outcome = if let Some(prepared) = runtime.take_prepared() {
                let restored_session = initial_question
                    .is_none()
                    .then(|| prepared.agent.restored_session_view());
                let (observer, receiver) = tui::observation_channel();
                terminal
                    .run_agent(
                        prepared.agent.with_run_observer(observer),
                        receiver,
                        tui::TuiMetadata {
                            access_context: runtime
                                .current()
                                .map(access_diagnostics::AccessContext::from_model)
                                .unwrap_or_default(),
                            thread_id: prepared.thread_id,
                            session_id: prepared.session_id,
                            repository_root: repository_root.clone(),
                            model_identity,
                            model_presentation: runtime.current().map(|model| model.presentation()),
                            model_profiles,
                            restored_session,
                            recovery_events: prepared.recovery_events,
                            initial_question: initial_question.take(),
                            initial_status: initial_status.take(),
                        },
                        Some(context),
                        &mut preferences,
                    )
                    .await?
            } else {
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
                            model_identity,
                            model_presentation: runtime.current().map(|model| model.presentation()),
                            model_profiles,
                            restored_session: None,
                            recovery_events: Vec::new(),
                            initial_question: None,
                            initial_status: initial_status.take().or_else(|| runtime.error.clone()),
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
                        Ok((true, warning)) => {
                            preferences.deleted_current_conversation();
                            initial_status = Some(warning.unwrap_or_else(|| {
                                "会话已删除；可继续删除，或按 Enter 打开候选会话".to_owned()
                            }));
                        }
                        Ok((false, warning)) => {
                            initial_status =
                                Some(warning.unwrap_or_else(|| "会话已删除".to_owned()))
                        }
                        Err(error) => initial_status = Some(error),
                    }
                }
                tui::TuiOutcome::StartConversation(question) => {
                    let admission = {
                        let mut management = management.lock().unwrap();
                        management.poll();
                        management.can_submit()
                    };
                    match admission.and_then(|_| runtime.start_question(&factory, &catalog)) {
                        Ok(()) => initial_question = Some(question),
                        Err(error) => {
                            preferences.restore_draft(question);
                            initial_status = Some(format!("问题尚未发送：{error}；F4管理模型"));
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
                            initial_status = Some("模型已切换".to_owned());
                        }
                        Err(error) => {
                            preferences.selection_failed(choice, error.clone());
                            initial_status = Some(error.to_string());
                        }
                    }
                }
                tui::TuiOutcome::SwitchModel(profile) => {
                    let candidate = {
                        let mut management = management.lock().unwrap();
                        management.poll();
                        management.resolve(&profile)
                    };
                    match runtime.choose(&factory, candidate) {
                        Ok(()) => {
                            initial_status = Some(format!(
                                "当前模型已切换：{}",
                                runtime.current().expect("committed selection").identity()
                            ))
                        }
                        Err(error) => initial_status = Some(error.to_string()),
                    }
                }
                tui::TuiOutcome::SwitchConversation(path) => {
                    if let Err(error) = runtime.switch_thread(&factory, path) {
                        initial_status = Some(error);
                    }
                }
            }
        }
    }
    .await;
    terminal.finish(result)
}

#[cfg(test)]
fn create_managed_conversation(
    catalog: &ConversationCatalog,
    model: Option<&app_config::ResolvedModel>,
) -> Result<JsonlThreadStore, String> {
    model
        .ok_or_else(|| "未选择模型；F4添加或选择模型".to_owned())?
        .model_config()?;
    catalog
        .create(&new_runtime_id("thread"))
        .map_err(|error| format!("thread creation failed: {error:?}"))
}

fn apply_debug_model(
    mut model: app_config::ResolvedModel,
    debug_compact: bool,
) -> app_config::ResolvedModel {
    if debug_compact {
        model.max_output_tokens = model.max_output_tokens.min(DEBUG_OUTPUT_RESERVE_TOKENS);
    }
    model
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

fn run_thread_command(arguments: &[String]) -> Result<(), String> {
    let usage = "usage: codebase-agent thread <create|show|compact> --state <thread.jsonl> [--repo <repository-root> | --summary-file <summary.md>]";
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
            value => return Err(format!("unknown thread option: {value}")),
        }
    }
    let state = state.ok_or_else(|| usage.to_owned())?;
    match action {
        "create" => {
            if summary_file.is_some() {
                return Err("--summary-file is only valid with thread compact".to_owned());
            }
            let repository_root = repository_root.ok_or_else(|| usage.to_owned())?;
            let repository = RepositoryBinding::new(repository_root)
                .map_err(|error| format!("repository binding failed: {error:?}"))?;
            let thread_id = new_runtime_id("thread");
            let store = JsonlThreadStore::create(&state, &thread_id, &repository)
                .map_err(|error| format!("thread creation failed: {error:?}"))?;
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
                return Err("--repo and --summary-file are not valid with thread show".to_owned());
            }
            let inspection = JsonlThreadStore::inspect(&state)
                .map_err(|error| format!("thread inspect failed: {error:?}"))?;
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
                return Err("--repo is only valid with thread create".to_owned());
            }
            let summary_file = summary_file.ok_or_else(|| usage.to_owned())?;
            let summary = fs::read_to_string(&summary_file)
                .map_err(|error| format!("failed to read compaction summary: {error}"))?;
            let mut store = JsonlThreadStore::open(&state)
                .map_err(|error| format!("thread recovery failed: {error:?}"))?;
            let receipt = store
                .compact(summary)
                .map_err(|error| format!("thread compaction failed: {error:?}"))?;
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
        _ => return Err("thread command must be create, show, or compact".to_owned()),
    }
    Ok(())
}

fn new_runtime_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!("{prefix}-{}-{nanos}", std::process::id())
}

#[cfg(test)]
fn project_ask(result: Result<FinalAnswer, TurnError>) -> Result<String, String> {
    project_ask_with_context(result, access_diagnostics::AccessContext::Generic)
}

fn project_ask_with_context(
    result: Result<FinalAnswer, TurnError>,
    context: access_diagnostics::AccessContext,
) -> Result<String, String> {
    result
        .map(|answer| answer.content().to_owned())
        .map_err(|error| user_error_with_context(error, context))
}

#[cfg(test)]
#[test]
fn ask_diagnostic_matches_live_generation_and_ignores_raw_error_text() {
    let error = codebase_agent::ModelError::new(
        codebase_agent::ModelErrorKind::Authentication,
        "fake-secret-and-prompt",
    )
    .with_facts(codebase_agent::ModelFailureFacts::HttpStatus(401));
    let text = project_ask_with_context(
        Err(error.into()),
        access_diagnostics::AccessContext::MimoTokenPlan,
    )
    .unwrap_err();
    assert!(text.contains("模型请求失败"));
    assert!(text.contains("HTTP 401"));
    assert!(text.contains("配对"));
    assert!(!text.contains("fake-secret"));
}

fn project_trace(
    thread_id: &str,
    recovery_events: &[ThreadRecoveryEvent],
    records: &[TraceRecord],
    succeeded: bool,
) -> Vec<String> {
    recovery_events
        .iter()
        .map(|event| recovery_trace_json(thread_id, event).to_string())
        .chain(records.iter().map(|record| trace_json(record).to_string()))
        .chain(std::iter::once(
            json!({ "status": if succeeded { "completed" } else { "failed" } }).to_string(),
        ))
        .collect()
}

fn recovery_trace_json(thread_id: &str, event: &ThreadRecoveryEvent) -> Value {
    match event {
        ThreadRecoveryEvent::TailBytesDiscarded { bytes } => json!({
            "event": "recovery_tail_bytes_discarded",
            "thread_id": thread_id,
            "bytes": bytes
        }),
        ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
            interrupted_session_id,
            interrupted_turn_id,
            call_id,
        } => json!({
            "event": "recovery_call_outcome_unknown_recorded",
            "thread_id": thread_id,
            "interrupted_session_id": interrupted_session_id,
            "interrupted_turn_id": interrupted_turn_id,
            "call_id": call_id
        }),
        ThreadRecoveryEvent::InterruptedRecorded {
            interrupted_session_id,
            interrupted_turn_id,
        } => json!({
            "event": "recovery_interrupted_recorded",
            "thread_id": thread_id,
            "interrupted_session_id": interrupted_session_id,
            "interrupted_turn_id": interrupted_turn_id
        }),
    }
}

struct CliArguments {
    view: String,
    profile_name: Option<String>,
    repository_root: Option<String>,
    resume_path: Option<String>,
    question: Option<String>,
    managed_tui: bool,
    debug_compact: bool,
    config_path: Option<String>,
}

impl CliArguments {
    fn parse(arguments: Vec<String>) -> Result<Self, String> {
        let usage = "usage: codebase-agent <ask|trace|tui> [--config <file>] [--profile <name>] [--debug-compact] (--repo <repository-root> | --resume <thread.jsonl>) [question]";
        if arguments
            .first()
            .is_some_and(|argument| argument.starts_with("--"))
        {
            if arguments.iter().any(|argument| argument == "--resume") {
                return Err(
                    "managed TUI does not accept --resume; use --repo and select the conversation with /sessions"
                        .to_owned(),
                );
            }
            let has_repository = arguments.iter().any(|argument| argument == "--repo");
            let mut explicit_tui = vec!["tui".to_owned()];
            explicit_tui.extend(arguments);
            if !has_repository {
                explicit_tui.extend(["--repo".to_owned(), ".".to_owned()]);
            }
            let mut parsed = Self::parse(explicit_tui)?;
            parsed.managed_tui = true;
            return Ok(parsed);
        }
        let Some(view) = arguments.first().cloned() else {
            return Ok(Self {
                view: "tui".to_owned(),
                profile_name: None,
                repository_root: Some(".".to_owned()),
                resume_path: None,
                question: None,
                managed_tui: true,
                debug_compact: false,
                config_path: None,
            });
        };
        if !matches!(view.as_str(), "ask" | "trace" | "tui") {
            return Err("command must be ask, trace, or tui".to_owned());
        }

        let mut profile_name = None;
        let mut repository_root = None;
        let mut resume_path = None;
        let mut debug_compact = false;
        let mut config_path = None;
        let mut index = 1;
        while index < arguments.len() {
            match arguments[index].as_str() {
                "--config" => {
                    index += 1;
                    config_path = Some(
                        arguments
                            .get(index)
                            .filter(|value| !value.trim().is_empty() && !value.starts_with("--"))
                            .cloned()
                            .ok_or("--config requires a file path")?,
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
                            .ok_or_else(|| "--profile requires a value".to_owned())?,
                    );
                    index += 1;
                }
                "--repo" => {
                    index += 1;
                    repository_root = Some(
                        arguments
                            .get(index)
                            .cloned()
                            .ok_or_else(|| "--repo requires a repository root".to_owned())?,
                    );
                    index += 1;
                }
                "--resume" => {
                    index += 1;
                    resume_path = Some(
                        arguments
                            .get(index)
                            .cloned()
                            .ok_or_else(|| "--resume requires a thread state path".to_owned())?,
                    );
                    index += 1;
                }
                "--debug-compact" => {
                    debug_compact = true;
                    index += 1;
                }
                value if value.starts_with("--") => {
                    return Err(format!("unknown option: {value}"));
                }
                _ => break,
            }
        }

        if repository_root.is_some() == resume_path.is_some() {
            return Err(usage.to_owned());
        }
        let question = arguments[index..].join(" ");
        let question = if view == "tui" {
            if !question.trim().is_empty() {
                return Err(
                    "tui accepts questions interactively; remove the trailing question".to_owned(),
                );
            }
            None
        } else if question.trim().is_empty() {
            return Err(usage.to_owned());
        } else {
            Some(question)
        };
        Ok(Self {
            view,
            profile_name,
            repository_root,
            resume_path,
            question,
            managed_tui: false,
            debug_compact,
            config_path,
        })
    }
}

fn run_config_command(
    arguments: &[String],
    data_root: Option<&LocalDataRoot>,
) -> Result<(), String> {
    let usage =
        "usage: codebase-agent config <path|restore> [--config <file>] [--repo <read-only-root>]";
    let action = arguments.first().map(String::as_str).ok_or(usage)?;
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
            .ok_or(usage)?;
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
            .ok_or_else(|| "local data root unavailable; select --config".to_owned())
    })?;
    let store = config_store::ConfigStore::new(path, repository.as_deref())?;
    if action == "path" {
        println!("{}", store.path().display());
        return Ok(());
    }
    store
        .restore(&store.load()?)
        .map_err(|error| error.to_string())?;
    println!(
        "application configuration restored: {}",
        store.path().display()
    );
    Ok(())
}

fn user_error_with_context(error: TurnError, context: access_diagnostics::AccessContext) -> String {
    match error {
        TurnError::Cancelled => "turn cancelled".to_owned(),
        TurnError::Model { kind, facts, .. } => access_diagnostics::format_failure(
            kind,
            facts,
            context,
            access_diagnostics::Operation::Generation,
        ),
        TurnError::History(_) => "internal history consistency failure".to_owned(),
        TurnError::ContextLimitExceeded {
            limit_bytes,
            actual_bytes,
        } => format!(
            "model request context limit exceeded: {actual_bytes} bytes exceeds {limit_bytes}"
        ),
        TurnError::ContextTokenLimitExceeded {
            limit_tokens,
            actual_tokens,
        } => format!(
            "model request context limit exceeded: {actual_tokens} tokens exceeds {limit_tokens}"
        ),
        TurnError::CompactionFailed { .. } => "automatic context compaction failed".to_owned(),
        TurnError::IneffectiveCompaction { .. } => {
            "automatic context compaction did not reduce the request".to_owned()
        }
        TurnError::ContextLimitExceededAfterCompaction { .. } => {
            "model request still exceeds the context limit after automatic compaction".to_owned()
        }
        TurnError::ContextTokenLimitExceededAfterCompaction { .. } => {
            "model request still exceeds the token context limit after automatic compaction"
                .to_owned()
        }
        TurnError::ThreadStore(_) => "thread persistence failure".to_owned(),
        TurnError::SessionUnavailableAfterPersistenceFailure => {
            "session unavailable after thread persistence failure".to_owned()
        }
    }
}

fn trace_json(record: &TraceRecord) -> Value {
    let mut value = match record.event() {
        TraceEvent::TurnStarted => json!({ "event": "turn_started" }),
        TraceEvent::ModelRequested { history_len } => {
            json!({ "event": "model_requested", "history_len": history_len })
        }
        TraceEvent::ModelWaitThresholdReached { threshold_millis } => json!({
            "event": "model_wait_threshold_reached",
            "threshold_millis": threshold_millis
        }),
        TraceEvent::ModelRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => json!({
            "event": "model_retry_scheduled",
            "failed_attempt": failed_attempt,
            "kind": format!("{kind:?}"),
            "delay_millis": delay_millis
        }),
        TraceEvent::ModelRetryStarted { attempt } => json!({
            "event": "model_retry_started",
            "attempt": attempt
        }),
        TraceEvent::CompactionWaitThresholdReached { threshold_millis } => json!({
            "event": "compaction_wait_threshold_reached",
            "threshold_millis": threshold_millis
        }),
        TraceEvent::CompactionRetryScheduled {
            failed_attempt,
            kind,
            delay_millis,
        } => json!({
            "event": "compaction_retry_scheduled",
            "failed_attempt": failed_attempt,
            "kind": format!("{kind:?}"),
            "delay_millis": delay_millis
        }),
        TraceEvent::CompactionRetryStarted { attempt } => json!({
            "event": "compaction_retry_started",
            "attempt": attempt
        }),
        TraceEvent::ModelReturnedToolCalls { count } => {
            json!({ "event": "model_returned_tool_calls", "count": count })
        }
        TraceEvent::ModelReturnedFinalAnswer => {
            json!({ "event": "model_returned_final_answer" })
        }
        TraceEvent::ModelFailed { kind, reason } => {
            let mut value = json!({
                "event": "model_failed",
                "kind": format!("{kind:?}")
            });
            if let Some(reason) = reason {
                value
                    .as_object_mut()
                    .expect("model failure JSON must be an object")
                    .insert("reason".to_owned(), json!(format!("{reason:?}")));
            }
            value
        }
        TraceEvent::ContextTokensMeasured {
            tokens,
            input_capacity_tokens,
            threshold_tokens,
            source,
        } => json!({
            "event": "context_tokens_measured",
            "tokens": tokens,
            "input_capacity_tokens": input_capacity_tokens,
            "threshold_tokens": threshold_tokens,
            "source": format!("{source:?}").to_lowercase()
        }),
        TraceEvent::ContextLimitReached {
            limit_bytes,
            actual_bytes,
        } => json!({
            "event": "context_limit_reached",
            "limit_bytes": limit_bytes,
            "actual_bytes": actual_bytes
        }),
        TraceEvent::ContextTokenLimitReached {
            limit_tokens,
            actual_tokens,
        } => json!({
            "event": "context_token_limit_reached",
            "limit_tokens": limit_tokens,
            "actual_tokens": actual_tokens
        }),
        TraceEvent::CompactionStarted {
            history_entries,
            before_tokens,
            before_bytes,
        } => json!({
            "event": "compaction_started",
            "history_entries": history_entries,
            "before_tokens": before_tokens,
            "before_bytes": before_bytes
        }),
        TraceEvent::CompactionSucceeded {
            history_entries_before,
            history_entries_after,
            before_tokens,
            after_tokens,
            before_bytes,
            after_bytes,
            checkpoint_sequence,
        } => json!({
            "event": "compaction_succeeded",
            "history_entries_before": history_entries_before,
            "history_entries_after": history_entries_after,
            "before_tokens": before_tokens,
            "after_tokens": after_tokens,
            "before_bytes": before_bytes,
            "after_bytes": after_bytes,
            "checkpoint_sequence": checkpoint_sequence
        }),
        TraceEvent::CompactionFailed {
            reason,
            before_tokens,
            after_tokens,
            before_bytes,
            after_bytes,
        } => json!({
            "event": "compaction_failed",
            "reason": format!("{reason:?}").to_lowercase(),
            "before_tokens": before_tokens,
            "after_tokens": after_tokens,
            "before_bytes": before_bytes,
            "after_bytes": after_bytes
        }),
        TraceEvent::CallIdAllocated {
            call_id,
            provider_call_id,
        } => json!({
            "event": "call_id_allocated",
            "call_id": call_id.value(),
            "provider_call_id": provider_call_id.as_str()
        }),
        TraceEvent::CallRecorded { call_id } => {
            json!({ "event": "call_recorded", "call_id": call_id.value() })
        }
        TraceEvent::ToolQueued {
            call_id,
            batch_position,
            concurrency,
            parallel_limit,
            execution_capacity,
        } => json!({
            "event": "tool_queued",
            "call_id": call_id.value(),
            "batch_position": batch_position,
            "concurrency": format!("{concurrency:?}").to_lowercase(),
            "parallel_limit": parallel_limit,
            "execution_capacity": execution_capacity
        }),
        TraceEvent::ToolAdmitted {
            call_id,
            batch_in_flight,
        } => json!({
            "event": "tool_admitted",
            "call_id": call_id.value(),
            "batch_in_flight": batch_in_flight
        }),
        TraceEvent::ToolStarted { call_id, tool_name } => json!({
            "event": "tool_started",
            "call_id": call_id.value(),
            "tool_name": tool_name
        }),
        TraceEvent::ToolFinished { call_id, outcome } => json!({
            "event": "tool_finished",
            "call_id": call_id.value(),
            "outcome": format!("{outcome:?}").to_lowercase()
        }),
        TraceEvent::OutputRecorded { call_id } => {
            json!({ "event": "output_recorded", "call_id": call_id.value() })
        }
        TraceEvent::ToolSkipped { call_id } => {
            json!({ "event": "tool_skipped", "call_id": call_id.value(), "reason": "cancelled" })
        }
        TraceEvent::ToolAborted { call_id } => {
            json!({ "event": "tool_aborted", "call_id": call_id.value(), "reason": "result_unconfirmed" })
        }
        TraceEvent::ToolRejected { call_id } => {
            json!({ "event": "tool_rejected", "call_id": call_id.value(), "reason": "execution_unavailable" })
        }
        TraceEvent::HistoryRejected { operation, error } => json!({
            "event": "history_rejected",
            "operation": format!("{operation:?}"),
            "error": format!("{error:?}")
        }),
        TraceEvent::TurnCompleted => json!({ "event": "turn_completed" }),
        TraceEvent::TurnCancelled => json!({ "event": "turn_cancelled" }),
        TraceEvent::TurnFailed { kind } => {
            json!({ "event": "turn_failed", "kind": format!("{kind:?}") })
        }
    };
    let object = value
        .as_object_mut()
        .expect("trace event JSON must be an object");
    object.insert(
        "event_sequence".to_owned(),
        json!(record.event_sequence().value()),
    );
    object.insert("thread_id".to_owned(), json!(record.thread_id().as_str()));
    object.insert("session_id".to_owned(), json!(record.session_id().as_str()));
    object.insert("turn_id".to_owned(), json!(record.turn_id().value()));
    object.insert(
        "step_id".to_owned(),
        record
            .step_id()
            .map(|step_id| json!(step_id.value()))
            .unwrap_or(Value::Null),
    );
    value
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use codebase_agent::{
        Agent, AgentLimits, Model, ModelError, ModelErrorKind, ModelErrorReason, ModelRequest,
        ModelResponse, ProviderCallId, ScriptedTool, SessionIdentity, ThreadRecoveryEvent,
        ToolCallIntent, ToolResult,
    };
    use serde_json::Value;

    use super::{CliArguments, project_ask, project_trace, token_profile, trace_json};

    struct DeterministicModel(VecDeque<Result<ModelResponse, ModelError>>);

    impl DeterministicModel {
        fn from_responses(responses: impl IntoIterator<Item = ModelResponse>) -> Self {
            Self(responses.into_iter().map(Ok).collect())
        }

        fn fail_with(error: ModelError) -> Self {
            Self(VecDeque::from([Err(error)]))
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
            assert_eq!(store.history_len(), index * 4);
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
        assert_eq!(store.history_len(), 12);
        drop(store);
        let log = std::fs::read_to_string(&path).unwrap();
        for index in 0..3 {
            assert!(log.contains(&format!("model-session-{index}")));
        }
        std::fs::remove_file(path).unwrap();
        std::fs::remove_file(directory.join("thread.jsonl.lock")).unwrap();
        std::fs::remove_dir(directory).unwrap();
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
            let arguments = CliArguments::parse(vec![
                "trace".into(),
                source.into(),
                "fixture".into(),
                "question".into(),
            ])
            .unwrap();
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
                .map(super::trace_json)
                .filter(|record| record["event"] == "tool_queued")
                .collect();
            assert_eq!(queued.len(), 3);
            for record in queued {
                assert_eq!(record["parallel_limit"], 3);
                assert_eq!(record["execution_capacity"], 4);
            }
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

        assert_eq!(arguments.view, "tui");
        assert_eq!(arguments.repository_root.as_deref(), Some("fixture"));
        assert_eq!(arguments.question, None);
    }

    #[test]
    fn no_arguments_selects_managed_tui_for_the_current_directory() {
        let arguments = CliArguments::parse(Vec::new()).unwrap();

        assert_eq!(arguments.view, "tui");
        assert_eq!(arguments.repository_root.as_deref(), Some("."));
        assert!(arguments.managed_tui);
        assert_eq!(arguments.resume_path, None);
        assert_eq!(arguments.question, None);
    }

    #[test]
    fn repository_option_without_a_subcommand_selects_managed_tui() {
        let arguments = CliArguments::parse(vec![
            "--repo".to_owned(),
            "D:\\target-repository".to_owned(),
        ])
        .unwrap();

        assert_eq!(arguments.view, "tui");
        assert_eq!(
            arguments.repository_root.as_deref(),
            Some("D:\\target-repository")
        );
        assert!(arguments.managed_tui);
        assert_eq!(arguments.resume_path, None);
        assert_eq!(arguments.question, None);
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

        assert!(arguments.managed_tui);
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
            "ask".to_owned(),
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

        assert_eq!(error, "unknown option: --provider");
    }

    #[tokio::test]
    async fn ask_projection_contains_only_the_successful_answer() {
        let expected_answer = "private final answer";
        let model =
            DeterministicModel::from_responses([ModelResponse::final_text(expected_answer)]);
        let identity = SessionIdentity::new("ask-thread", "ask-session").unwrap();
        let mut agent = Agent::new(model, AgentLimits::new(1, 1024 * 1024).unwrap(), identity);

        let output = project_ask(agent.run_turn("private question").await).unwrap();

        assert_eq!(output, expected_answer);
        assert!(!output.contains("turn_started"));
        assert!(!output.contains("model_returned_final_answer"));
    }

    #[tokio::test]
    async fn trace_projection_keeps_success_events_and_scope_without_private_content() {
        let private_question = "private question body";
        let private_arguments = r#"{"path":"private-source.rs"}"#;
        let private_output = "private tool output";
        let private_answer = "private final answer";
        let model = DeterministicModel::from_responses([
            ModelResponse::tool_call(ToolCallIntent::new(
                ProviderCallId::new("provider-call-1"),
                "read_file",
                private_arguments,
            )),
            ModelResponse::final_text(private_answer),
        ]);
        let tool = ScriptedTool::respond_with(ToolResult::success(private_output));
        let identity = SessionIdentity::new("trace-thread", "trace-session").unwrap();
        let mut agent = Agent::with_tool_executor(
            model,
            tool,
            AgentLimits::new(1, 1024 * 1024).unwrap(),
            identity,
        );

        let result = agent.run_turn(private_question).await;
        let lines = project_trace("trace-thread", &[], agent.trace_records(), result.is_ok());
        let output = lines.join("\n");

        assert!(output.contains(r#""event":"tool_started""#));
        assert!(output.contains(r#""event":"output_recorded""#));
        assert_eq!(lines.last().unwrap(), r#"{"status":"completed"}"#);
        assert!(!output.contains(private_question));
        assert!(!output.contains(private_arguments));
        assert!(!output.contains(private_output));
        assert!(!output.contains(private_answer));

        let records = lines
            .iter()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();
        let queued = records
            .iter()
            .find(|record| record["event"] == "tool_queued")
            .unwrap();
        assert_eq!(queued["batch_position"], 1);
        assert_eq!(queued["concurrency"], "shared");
        assert_eq!(queued["parallel_limit"], 1);
        assert_eq!(queued["execution_capacity"], 2);
        assert_eq!(queued["step_id"], 1);
        let admitted = records
            .iter()
            .find(|record| record["event"] == "tool_admitted")
            .unwrap();
        assert_eq!(admitted["call_id"], queued["call_id"]);
        assert_eq!(admitted["batch_in_flight"], 1);
        assert_eq!(records[0]["event_sequence"], 1);
        assert_eq!(records[0]["thread_id"], "trace-thread");
        assert_eq!(records[0]["session_id"], "trace-session");
        assert_eq!(records[0]["turn_id"], 1);
        assert_eq!(records[0]["step_id"], Value::Null);
        assert_eq!(records[1]["step_id"], 1);
    }

    #[tokio::test]
    async fn trace_exposes_a_safe_model_reason_without_the_raw_diagnostic() {
        let model = DeterministicModel::fail_with(ModelError::with_reason(
            ModelErrorKind::InvalidResponse,
            ModelErrorReason::DuplicateToolCallId,
            "provider returned 2 calls with private payload details",
        ));
        let identity = SessionIdentity::new("trace-thread", "trace-session").unwrap();
        let mut agent = Agent::new(model, AgentLimits::new(1, 1024 * 1024).unwrap(), identity);

        let _ = agent.run_turn("private question").await;
        let model_failure = agent
            .trace_records()
            .iter()
            .find(|record| {
                matches!(
                    record.event(),
                    codebase_agent::TraceEvent::ModelFailed { .. }
                )
            })
            .map(trace_json)
            .unwrap();

        assert_eq!(model_failure["kind"], "InvalidResponse");
        assert_eq!(model_failure["reason"], "DuplicateToolCallId");
        assert_eq!(model_failure["thread_id"], "trace-thread");
        assert_eq!(model_failure["session_id"], "trace-session");
        assert_eq!(model_failure["turn_id"], 1);
        assert_eq!(model_failure["step_id"], 1);
        assert!(!model_failure.to_string().contains("private"));
        assert!(!model_failure.to_string().contains("provider returned"));
    }

    #[test]
    fn trace_projects_recovery_events_before_the_run_status() {
        let recovery_events = vec![
            ThreadRecoveryEvent::TailBytesDiscarded { bytes: 17 },
            ThreadRecoveryEvent::CallOutcomeUnknownRecorded {
                interrupted_session_id: "old-session".to_owned(),
                interrupted_turn_id: 3,
                call_id: 8,
            },
            ThreadRecoveryEvent::InterruptedRecorded {
                interrupted_session_id: "old-session".to_owned(),
                interrupted_turn_id: 3,
            },
        ];

        let lines = project_trace("recovery-thread", &recovery_events, &[], true);
        let records = lines
            .iter()
            .map(|line| serde_json::from_str::<Value>(line).unwrap())
            .collect::<Vec<_>>();

        assert_eq!(records[0]["event"], "recovery_tail_bytes_discarded");
        assert_eq!(records[0]["thread_id"], "recovery-thread");
        assert_eq!(records[0]["bytes"], 17);
        assert_eq!(
            records[1]["event"],
            "recovery_call_outcome_unknown_recorded"
        );
        assert_eq!(records[1]["interrupted_session_id"], "old-session");
        assert_eq!(records[1]["interrupted_turn_id"], 3);
        assert_eq!(records[1]["call_id"], 8);
        assert_eq!(records[2]["event"], "recovery_interrupted_recorded");
        assert_eq!(records[3]["status"], "completed");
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
        for view in ["ask", "trace", "tui"] {
            for binding in ["--repo", "--resume"] {
                let mut args = vec![
                    view.into(),
                    "--profile".into(),
                    profile.into(),
                    binding.into(),
                    "fixture".into(),
                ];
                if view != "tui" {
                    args.push("question".into());
                }
                let parsed = CliArguments::parse(args).unwrap();
                let selected = config
                    .resolve_model(parsed.profile_name.as_deref())
                    .unwrap();
                assert_eq!(selected.context_window_tokens, 262144);
                assert_eq!(selected.model_config().unwrap().protocol(), protocol);
                let _limits = execution_limits_for_model(&config, parsed.debug_compact, &selected);
            }
        }
        let managed = CliArguments::parse(vec!["--profile".into(), profile.into()]).unwrap();
        assert!(managed.managed_tui);
        assert_eq!(managed.profile_name.as_deref(), Some(profile));
        let selected = resolve_model_selection(&config, &managed).unwrap();
        assert_eq!(selected.model_config().unwrap().protocol(), protocol);
    }
    assert!(
        CliArguments::parse(vec![
            "ask".into(),
            "--profile".into(),
            "--repo".into(),
            "fixture".into(),
            "q".into()
        ])
        .is_err()
    );
    assert!(
        CliArguments::parse(vec![
            "ask".into(),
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
