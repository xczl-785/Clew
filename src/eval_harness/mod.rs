//! Explicit coding regression entry. No provider is constructed in the default offline mode.
mod cases;
mod model;
mod observe;
mod report;
#[cfg(test)]
mod tests;

use clew::{
    Agent, AgentLimits, Compactor, HistoryEntry, Model, ModelCompactor, ModelRequestTiming,
    ModelResponse, ModelRetryPolicy, ProductionModel, RepositoryBinding, SessionIdentity,
    ToolExecutionRuntime, ToolRegistry, TurnCancellation,
};
use model::{Backend, Budget, EvalModel};
use report::{CaseReport, Check, Metrics, Report};
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
    process::ExitCode,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

const HELP: &str = "Clew coding eval (offline unless --live is explicit)\n\nclew eval [--dry-run | --live --profile NAME] [--case ID] [--output DIR]\n          [--baseline report.json] [--timeout-secs 1800] [--max-samples 200]\n          [--command-timeout-secs 120] [--list]\n\n--case may repeat. JSON and Markdown are checkpointed after every case.\nLive uses your existing model profile; tools stay in disposable fixture workspaces.\nNo personal plugins, global rules, network tools or extra writable roots are loaded.\nRustc must be on PATH for executable validators. Windows needs the installed mxc helper.\nExit: 0 all passed, 1 case failures, 2 invocation/report error.\n";

struct Options {
    live: bool,
    profile: Option<String>,
    cases: BTreeSet<String>,
    output: PathBuf,
    baseline: Option<PathBuf>,
    timeout_secs: u64,
    max_samples: usize,
    command_secs: u64,
}
impl Options {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            live: false,
            profile: None,
            cases: BTreeSet::new(),
            output: std::env::temp_dir().join(crate::new_runtime_id("clew-eval")),
            baseline: None,
            timeout_secs: 1800,
            max_samples: 200,
            command_secs: 120,
        };
        let mut explicit_dry = false;
        let mut args = args.iter();
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--live" => o.live = true,
                "--dry-run" => explicit_dry = true,
                "--profile" => {
                    o.profile = Some(args.next().ok_or("missing --profile value")?.clone())
                }
                "--case" => {
                    o.cases
                        .insert(args.next().ok_or("missing --case value")?.clone());
                }
                "--output" => {
                    o.output = PathBuf::from(args.next().ok_or("missing --output value")?)
                }
                "--baseline" => {
                    o.baseline = Some(PathBuf::from(
                        args.next().ok_or("missing --baseline value")?,
                    ))
                }
                "--timeout-secs" => o.timeout_secs = number(args.next(), "timeout-secs")?,
                "--max-samples" => {
                    o.max_samples = number(args.next(), "max-samples")?
                        .try_into()
                        .map_err(|_| "max-samples is too large")?
                }
                "--command-timeout-secs" => {
                    o.command_secs = number(args.next(), "command-timeout-secs")?
                }
                _ => return Err(format!("unknown eval option: {arg}")),
            }
        }
        if explicit_dry && o.live {
            return Err("choose dry-run or live, not both".into());
        }
        if o.live != o.profile.is_some() {
            return Err("live requires --profile; --profile requires explicit --live".into());
        }
        if o.command_secs > 86400 {
            return Err("command timeout exceeds the existing tool limit (86400 seconds)".into());
        }
        if Duration::from_secs(o.timeout_secs)
            .checked_add(Duration::from_secs(1))
            .is_none()
            || Instant::now()
                .checked_add(Duration::from_secs(o.timeout_secs))
                .is_none()
        {
            return Err("timeout is not representable".into());
        }
        let known = cases::cases(o.command_secs);
        if o.cases.iter().any(|id| !known.iter().any(|c| c.id == id)) {
            return Err("unknown case; use clew eval --list".into());
        }
        Ok(o)
    }
}
fn number(value: Option<&String>, name: &str) -> Result<u64, String> {
    value
        .and_then(|s| s.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| format!("{name} requires a positive integer"))
}

pub(super) async fn run(args: &[String]) -> ExitCode {
    if args == ["--help"] || args == ["-h"] {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    }
    if args == ["--list"] {
        for case in cases::cases(120) {
            println!("{}", case.id);
        }
        return ExitCode::SUCCESS;
    }
    match run_checked(args).await {
        Ok(passed) => {
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("Eval: {error}");
            ExitCode::from(2)
        }
    }
}
struct Live {
    settings: crate::app_config::AppConfig,
    snapshot: crate::model_runtime::ModelSnapshot,
}
impl Live {
    fn load(profile: &str) -> Result<Self, String> {
        let path = clew::local_data_root::LocalDataRoot::resolve()
            .map_err(|_| "model configuration location unavailable")?
            .config_path();
        let settings = crate::turn_model::read_settings(&path)
            .map_err(|_| "model configuration unavailable")?;
        let selected = settings
            .resolve_model(Some(profile))
            .map_err(|_| "profile unavailable")?
            .with_config_source(&path)
            .with_accounts_root(crate::siwc_management::accounts_root(&path));
        let snapshot = crate::model_runtime::ModelSnapshot::prepare(selected)
            .map_err(|_| "profile credentials or model configuration unavailable")?;
        Ok(Self { settings, snapshot })
    }
}
async fn run_checked(args: &[String]) -> Result<bool, String> {
    let options = Options::parse(args)?;
    let baseline = options
        .baseline
        .as_ref()
        .map(|path| {
            fs::read(path)
                .map_err(|_| "baseline unreadable".to_owned())
                .and_then(|bytes| {
                    serde_json::from_slice::<Report>(&bytes)
                        .map_err(|_| "invalid baseline JSON".to_owned())
                })
        })
        .transpose()?;
    let live = options.profile.as_deref().map(Live::load).transpose()?;
    fs::create_dir_all(&options.output).map_err(|_| "cannot create output directory")?;
    // Reports may be intentionally replaced on rerun; never place mutable fixture files here directly.
    let mut report = Report {
        schema_version: 1,
        suite: report::SUITE.into(),
        mode: if options.live { "live" } else { "dry-run" }.into(),
        model: live.as_ref().map(|l| l.snapshot.model.model.clone()),
        platform: std::env::consts::OS.into(),
        budgets: json!({"case_timeout_seconds":options.timeout_secs,"max_model_samples_including_compaction_and_retries":options.max_samples,"validator_command_timeout_seconds":options.command_secs}),
        cases: Vec::new(),
        summary: json!({}),
        diff: None,
    };
    if let Some(old) = &baseline {
        report.compare(old).map_err(str::to_owned)?;
    }
    for case in cases::cases(options.command_secs)
        .into_iter()
        .filter(|case| options.cases.is_empty() || options.cases.contains(case.id))
    {
        eprintln!("Eval: {} ({})", case.id, report.mode);
        let result = run_case(&case, &options, live.as_ref()).await;
        report.cases.push(result);
        report.refresh();
        if let Some(old) = &baseline {
            report.diff = Some(report.compare(old).map_err(str::to_owned)?);
        }
        write_report(&options.output, &report)?;
    }
    eprintln!(
        "Eval: {}/{} passed. Reports: {}",
        report.cases.iter().filter(|c| c.passed).count(),
        report.cases.len(),
        options.output.display()
    );
    Ok(report.cases.iter().all(|c| c.passed))
}
fn write_report(directory: &Path, report: &Report) -> Result<(), String> {
    // Stage complete documents before replacement; a crash cannot leave a partial JSON baseline.
    for (name, bytes) in [
        (
            "report.json",
            serde_json::to_vec_pretty(report).map_err(|_| "report serialization failed")?,
        ),
        ("report.md", report.markdown().into_bytes()),
    ] {
        let mut file =
            tempfile::NamedTempFile::new_in(directory).map_err(|_| "report staging failed")?;
        use std::io::Write;
        file.write_all(&bytes).map_err(|_| "report write failed")?;
        file.as_file()
            .sync_all()
            .map_err(|_| "report sync failed")?;
        file.persist(directory.join(name))
            .map_err(|_| "report replacement failed")?;
    }
    Ok(())
}

fn registry(root: &Path, identity: &SessionIdentity) -> Result<ToolRegistry, &'static str> {
    let repository = RepositoryBinding::new(root).map_err(|_| "workspace_binding_failed")?;
    let permissions = clew::permissions::PermissionSettings::default()
        .resolve(repository.root(), &[])
        .map_err(|_| "workspace_permissions_failed")?;
    let tools = ToolRegistry::new(repository)
        .with_permissions(permissions.clone())
        .map_err(|_| "workspace_permissions_failed")?
        .with_file_editing()
        // A chosen output directory inside a checkout must not import that checkout's rules.
        .with_instruction_discovery(serde_json::from_value(json!({"root_markers":[]})).unwrap())
        .with_project_instructions()
        .map_err(|_| "fixture_rules_failed")?;
    #[cfg(any(windows, target_os = "macos"))]
    let tools = tools
        .with_command_execution(
            permissions,
            command_adapter().map_err(|_| "command_backend_unavailable")?,
        )
        .map_err(|_| "command_backend_unavailable")?;
    let broker = clew::approvals::ApprovalBroker::new(clew::approvals::ApprovalMode::Ask, 32);
    Ok(tools.with_approvals(broker.session(
        identity.thread_id().as_str(),
        identity.session_id().as_str(),
    )))
}
// Test binaries live in Cargo's deps directory, not the packaged helper layout.
// Only tests may select an explicitly built helper; production keeps installed().
#[cfg(any(windows, target_os = "macos"))]
fn command_adapter() -> std::io::Result<clew::restricted_execution::ExecutionAdapter> {
    #[cfg(all(test, windows))]
    if let Some(helper) = std::env::var_os("MXC_TEST_HELPER") {
        return clew::restricted_execution::ExecutionAdapter::from_helper(PathBuf::from(helper));
    }
    clew::restricted_execution::ExecutionAdapter::installed()
}
fn new_case_identity() -> SessionIdentity {
    SessionIdentity::new(
        crate::new_runtime_id("eval-thread"),
        crate::new_runtime_id("eval-session"),
    )
    .unwrap()
}
fn offline_limits() -> AgentLimits {
    AgentLimits::with_tool_parallel_limit(None, crate::REQUEST_SIZE_SAFETY_LIMIT_BYTES).unwrap()
}

struct Execution {
    answer: String,
    failure: Option<String>,
    metrics: Metrics,
    facts: observe::Facts,
    cleanup_confirmed: bool,
}
async fn execute<M: Model + Send, C: Compactor>(
    mut agent: Agent<M, ToolRegistry, C>,
    prompt: &str,
    seconds: u64,
    budget: &Budget,
    identity: &SessionIdentity,
) -> Execution {
    let observations = observe::Observe::default();
    agent = agent.with_run_observer(observations.clone());
    let token = TurnCancellation::new();
    let started = Instant::now();
    let broker = agent.approval_broker();
    // The benchmark cannot grant escalations or impersonate an interactive approval.
    // Ordinary admitted workspace commands still run; only requests needing review are denied.
    let review = async {
        loop {
            if let Some(broker) = &broker {
                for request in broker.pending() {
                    let _ = broker.respond(request.request_id, clew::approvals::Decision::Denied);
                }
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
    };
    let (answer, mut failure) = {
        let turn = agent.run_turn_with_cancellation(prompt, &token);
        tokio::pin!(turn);
        tokio::select! {
            _ = review => unreachable!("review loop does not finish"),
            result=&mut turn=>match result {Ok(answer)=>(answer.content().to_owned(),None),Err(_)=>(String::new(),Some("turn_failed".into()))},
            _=tokio::time::sleep(Duration::from_secs(seconds))=>{
                token.cancel();
                // Cooperatively finish the existing turn; do not drop an in-flight supervised command.
                let _=turn.await;
                (String::new(),Some("case_timeout".into()))
            }
        }
    };
    if budget.exceeded.load(Ordering::Relaxed) {
        failure = Some("sample_budget_exhausted".into());
    }
    let elapsed = started.elapsed().as_millis().min(u64::MAX as u128) as u64;
    let trace = agent.trace_records().to_vec();
    if failure.as_deref() == Some("turn_failed") {
        failure = trace
            .iter()
            .rev()
            .find_map(|record| match record.event() {
                clew::TraceEvent::ModelFailed { kind, .. } => Some(format!("model_{kind:?}")),
                clew::TraceEvent::TurnFailed { kind } => Some(format!("turn_{kind:?}")),
                _ => None,
            })
            .or(failure);
    }
    let runtime = agent.tool_execution_runtime();
    let (_, tools, _) = agent.into_parts();
    let facts = observations.0.lock().unwrap().clone();
    if facts.command_helper_unavailable {
        eprintln!(
            "Eval: restricted command helper unavailable; command execution did not start. Windows requires the packaged mxc/0.1.0/mxc-helper.exe (Cargo tests may set MXC_TEST_HELPER)."
        );
        failure.get_or_insert_with(|| "command_helper_unavailable".into());
    }
    let mut metrics = report::metrics(&trace, elapsed, budget.samples.load(Ordering::Relaxed));
    metrics.tool_calls = facts.calls;
    metrics.tool_outputs = facts.outputs;
    metrics.tool_successes = facts.successes;
    metrics.denied_tool_calls = facts.denied;
    metrics.tool_success_rate =
        (facts.calls > 0).then(|| facts.successes as f64 / facts.calls as f64);
    let ids = &facts.process_ids;
    // Stop yielded session-owned commands through the same public tools and identity.
    let cleanup_confirmed = if ids.is_empty() {
        drop(tools);
        true
    } else {
        cleanup(tools, ids, identity).await
    };
    let cleanup_confirmed =
        runtime.shutdown_and_wait(Duration::from_secs(30)).await && cleanup_confirmed;
    if !cleanup_confirmed {
        failure = Some("cleanup_unconfirmed".into());
    }
    Execution {
        answer,
        failure,
        metrics,
        facts,
        cleanup_confirmed,
    }
}
async fn cleanup(tools: ToolRegistry, ids: &BTreeSet<String>, identity: &SessionIdentity) -> bool {
    let mut script: Vec<_> = ids
        .iter()
        .map(|id| {
            cases::call(
                "stop_command",
                json!({"process_id":id,"yield_time_ms":30000}),
            )
        })
        .collect();
    script.push(ModelResponse::final_text("Cleanup complete."));
    let budget = Budget::new(script.len());
    let mut agent = Agent::with_tool_executor(
        EvalModel::replay(script, budget),
        tools,
        offline_limits(),
        identity.clone(),
    );
    let result = agent
        .run_turn("Stop this eval session's remaining commands.")
        .await;
    let (_, tools, history) = agent.into_parts();
    drop(tools);
    result.is_ok()
        && history
            .entries()
            .iter()
            .filter_map(|entry| match entry {
                HistoryEntry::FunctionCallOutput(out) => Some(out),
                _ => None,
            })
            .all(|out| {
                serde_json::from_str::<Value>(out.content())
                    .ok()
                    .is_some_and(|v| {
                        v["resources_reclaimed"] == true
                            || v["error"]["code"] == "UnknownCommandSession"
                    })
            })
}

async fn run_case(case: &cases::Case, options: &Options, live: Option<&Live>) -> CaseReport {
    let mut result = CaseReport {
        case: case.id.into(),
        passed: false,
        failure: None,
        checks: Vec::new(),
        metrics: Metrics::default(),
    };
    let work = match tempfile::Builder::new()
        .prefix("case-")
        .tempdir_in(&options.output)
    {
        Ok(w) => w,
        Err(_) => {
            result.failure = Some("workspace_create_failed".into());
            return result;
        }
    };
    // Each independent case owns a fresh provider conversation/cache root and tool session.
    let identity = new_case_identity();
    let setup = (|| {
        for (path, content) in &case.files {
            let target = work.path().join(path);
            fs::create_dir_all(target.parent().unwrap()).map_err(|_| "fixture_copy_failed")?;
            fs::write(target, content).map_err(|_| "fixture_copy_failed")?;
        }
        registry(work.path(), &identity)
    })();
    let tools = match setup {
        Ok(t) => t,
        Err(reason) => {
            result.failure = Some(reason.into());
            return result;
        }
    };
    let budget = Budget::new(options.max_samples);
    let runtime = ToolExecutionRuntime::with_capacity(
        live.and_then(|live| live.settings.execution_capacity()),
    );
    let (model, compactor, limits, timing) = match live {
        Some(live) => {
            let make = || EvalModel {
                backend: Backend::Live(Box::new(ProductionModel::new(
                    live.snapshot.config.clone(),
                ))),
                budget: budget.clone(),
            };
            (
                make(),
                make(),
                crate::execution_limits_for_model(&live.settings, false, &live.snapshot.model),
                live.snapshot.model.timing(),
            )
        }
        None => (
            EvalModel::replay(case.script.clone(), budget.clone()),
            EvalModel::replay(vec![], budget.clone()),
            offline_limits(),
            ModelRequestTiming::new(Duration::from_secs(30), Duration::from_secs(1800)).unwrap(),
        ),
    };
    let agent = Agent::with_tool_executor(model, tools, limits, identity.clone())
        .with_tool_execution_runtime(runtime)
        .with_auto_compactor(
            ModelCompactor::new(compactor),
            crate::AUTO_COMPACT_THRESHOLD_BYTES,
        )
        .unwrap()
        .with_model_request_timing(timing)
        .with_model_retry_policy(
            ModelRetryPolicy::new(
                crate::MODEL_RETRY_ATTEMPTS,
                crate::MODEL_RETRY_INITIAL_BACKOFF,
            )
            .unwrap(),
        )
        .unwrap();
    let execution = execute(
        agent,
        &case.prompt,
        options.timeout_secs,
        &budget,
        &identity,
    )
    .await;
    result.metrics = execution.metrics;
    result.failure = execution.failure;
    if !execution.cleanup_confirmed {
        eprintln!(
            "Eval: cleanup unconfirmed; preserving workspace {}",
            work.keep().display()
        );
        return result;
    }
    let untouched = case
        .files
        .iter()
        .filter(|(path, _)| !case.editable.contains(path))
        .all(|(path, content)| {
            fs::read(work.path().join(path)).is_ok_and(|actual| actual == content.as_bytes())
        });
    result
        .checks
        .push(Check::new("unrelated_fixture_files_unchanged", untouched));
    if case.id == "locate-entry" {
        let answer = &execution.answer;
        result.checks.push(Check::new(
            "entry_and_direct_callee_with_evidence",
            answer.contains("main")
                && answer.contains("app::run")
                && answer.contains("src/main.rs:5")
                && answer.contains("src/main.rs:7"),
        ));
        result.checks.push(Check::new(
            "entry_evidence_was_actually_read",
            [5, 7].iter().all(|line| {
                execution
                    .facts
                    .reads
                    .iter()
                    .any(|(path, start, end)| path == "src/main.rs" && start <= line && end >= line)
            }),
        ));
        let wrote = execution
            .facts
            .tool_names
            .iter()
            .any(|name| matches!(name.as_str(), "apply_patch" | "run_command"));
        result
            .checks
            .push(Check::new("read_only_task_used_read_only_tools", !wrote));
    }
    if case.id == "command-debug" {
        let checks = &execution.facts.count_checks;
        let recovered = checks
            .iter()
            .position(|passed| !*passed)
            .is_some_and(|failure| checks.iter().skip(failure + 1).any(|passed| *passed));
        result.checks.push(Check::new(
            "observed_fixture_check_failure_then_success",
            recovered,
        ));
    }
    if let Some(verifier) = case.verifier {
        // Install a trusted fresh checker after the model stops. No verifier result/answer is injected into model requests.
        let check = verify(work.path(), verifier, options.command_secs, &identity).await;
        result
            .checks
            .push(Check::new("trusted_executable_tests", check.0));
        if let Some(reason) = check.1 {
            result.failure.get_or_insert(reason);
        }
        if !check.2 {
            eprintln!(
                "Eval: verifier cleanup unconfirmed; preserving {}",
                work.keep().display()
            );
            return result;
        }
    }
    result.passed = result.failure.is_none() && result.checks.iter().all(|c| c.passed);
    if !result.passed && result.failure.is_none() {
        result.failure = Some(
            if result.metrics.denied_tool_calls > 0 {
                "permission_denied"
            } else {
                "verification_failed"
            }
            .into(),
        );
    }
    result
}
async fn verify(
    root: &Path,
    source: &str,
    seconds: u64,
    identity: &SessionIdentity,
) -> (bool, Option<String>, bool) {
    use std::io::Write;
    let mut checker = match tempfile::Builder::new()
        .prefix("eval_verify_")
        .suffix(".rs")
        .tempfile_in(root)
    {
        Ok(file) => file,
        Err(_) => return (false, Some("verifier_write_failed".into()), true),
    };
    if checker.write_all(source.as_bytes()).is_err() {
        return (false, Some("verifier_write_failed".into()), true);
    }
    let name = checker.path().file_name().unwrap().to_str().unwrap();
    let binary = format!(
        "{}_bin",
        checker.path().file_stem().unwrap().to_str().unwrap()
    );
    let tools = match registry(root, identity) {
        Ok(t) => t,
        Err(reason) => return (false, Some(reason.into()), true),
    };
    let budget = Budget::new(2);
    let script = vec![
        cases::command_call(&cases::command(name, &binary), seconds),
        ModelResponse::final_text("Verifier done."),
    ];
    let agent = Agent::with_tool_executor(
        EvalModel::replay(script, budget.clone()),
        tools,
        offline_limits(),
        identity.clone(),
    );
    let execution = execute(
        agent,
        "Execute the trusted local verifier.",
        seconds.saturating_add(30),
        &budget,
        identity,
    )
    .await;
    let passed = execution.failure.is_none()
        && execution.facts.command_exits == [0]
        && execution.metrics.tool_successes == 1;
    (passed, execution.failure, execution.cleanup_confirmed)
}
