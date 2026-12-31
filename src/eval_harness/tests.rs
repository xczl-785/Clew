use super::*;
use clew::ToolExecutor;

#[test]
fn invocation_is_offline_and_live_requires_both_switch_and_profile() {
    assert!(!Options::parse(&[]).unwrap().live);
    assert!(Options::parse(&["--profile".into(), "personal".into()]).is_err());
    assert!(Options::parse(&["--live".into()]).is_err());
    assert!(Options::parse(&["--case".into(), "missing".into()]).is_err());
    assert!(Options::parse(&["--max-samples".into(), "0".into()]).is_err());
    let settings = Options::parse(&[
        "--timeout-secs".into(),
        "7200".into(),
        "--max-samples".into(),
        "2000".into(),
    ])
    .unwrap();
    assert_eq!((settings.timeout_secs, settings.max_samples), (7200, 2000));
}
fn empty_report() -> Report {
    Report {
        schema_version: 1,
        suite: report::SUITE.into(),
        mode: "dry-run".into(),
        model: None,
        platform: "test".into(),
        budgets: json!({}),
        cases: vec![],
        summary: json!({}),
        diff: None,
    }
}
fn scored(id: &str, passed: bool) -> CaseReport {
    CaseReport {
        case: id.into(),
        passed,
        failure: None,
        checks: vec![],
        metrics: Metrics::default(),
    }
}
#[test]
fn diff_pairs_cases_reports_regression_and_missing_usage_stays_null() {
    let mut baseline = empty_report();
    baseline.cases = vec![scored("single-file", true), scored("cross-file", true)];
    let mut current = empty_report();
    current.cases = vec![scored("single-file", false), scored("command-debug", true)];
    current.refresh();
    let diff = current.compare(&baseline).unwrap();
    assert_eq!(diff["cases"][0]["regression"], true);
    assert_eq!(diff["cases"][0]["input_tokens_delta"], Value::Null);
    assert_eq!(diff["cases"][1]["change"], "added");
    assert_eq!(diff["removed_cases"], json!(["cross-file"]));
    assert_eq!(current.summary["pass_rate"], 0.5);
    baseline.suite = "other".into();
    assert!(current.compare(&baseline).is_err());
}
#[test]
fn nonzero_command_is_failed_tool_not_failed_batch() {
    assert!(!report::successful_output(r#"{"exit_code":1}"#, false));
    assert!(report::successful_output(r#"{"exit_code":0}"#, false));
    assert!(!report::successful_output(r#"{"exit_code":0}"#, true));
}
#[tokio::test]
#[ignore = "Explicit offline eval self-regression; executes platform sandbox and rustc, never a provider"]
async fn offline_pipeline_and_negative_verifiers() {
    let root = tempfile::tempdir().unwrap();
    let first = root.path().join("first");
    let second = root.path().join("second");
    assert!(
        run_checked(&["--output".into(), first.to_string_lossy().into_owned()])
            .await
            .unwrap()
    );
    assert!(
        run_checked(&[
            "--output".into(),
            second.to_string_lossy().into_owned(),
            "--baseline".into(),
            first.join("report.json").to_string_lossy().into_owned()
        ])
        .await
        .unwrap()
    );
    let report: Report =
        serde_json::from_slice(&fs::read(second.join("report.json")).unwrap()).unwrap();
    assert_eq!(report.cases.len(), 4);
    assert!(
        report.diff.unwrap()["cases"]
            .as_array()
            .unwrap()
            .iter()
            .all(|case| case["regression"] == false)
    );
    let options = Options::parse(&[
        "--output".into(),
        root.path().to_string_lossy().into_owned(),
    ])
    .unwrap();
    let mut cases = cases::cases(120);
    // Merely claiming success cannot pass any coding validator; untouched buggy sources fail.
    for case in cases.iter_mut().skip(1) {
        case.script = vec![ModelResponse::final_text("Fixed!")];
        let result = run_case(case, &options, None).await;
        assert!(
            !result.passed,
            "{} must reject an unmodified solution",
            case.id
        );
    }
    let correct_claim = cases[0].script.last().unwrap().clone();
    let saved = std::mem::replace(&mut cases[0].script, vec![correct_claim]);
    assert!(
        !run_case(&cases[0], &options, None).await.passed,
        "a correct claim without reading evidence must fail"
    );
    cases[0].script = saved;
    // One failed case does not prevent a later case from executing.
    assert!(run_case(&cases[0], &options, None).await.passed);
    let mut limited = Options::parse(&[
        "--output".into(),
        root.path().to_string_lossy().into_owned(),
        "--max-samples".into(),
        "1".into(),
    ])
    .unwrap();
    assert_eq!(
        run_case(&cases[0], &limited, None).await.failure.as_deref(),
        Some("sample_budget_exhausted")
    );
    limited.max_samples = 200;
    assert!(run_case(&cases[0], &limited, None).await.passed);
}

struct IdentityProbe {
    expected_thread: String,
    samples: usize,
}
impl clew::Model for IdentityProbe {
    async fn sample(
        &mut self,
        request: clew::ModelRequest,
    ) -> Result<ModelResponse, clew::ModelError> {
        // Assert the actual Agent request fields used by provider cache affinity
        // and conversation routing, not just the generated identifier strings.
        assert_eq!(
            request.cache_root_thread_id(),
            Some(self.expected_thread.as_str())
        );
        assert_eq!(
            request.conversation_thread_id(),
            Some(self.expected_thread.as_str())
        );
        self.samples += 1;
        Ok(if self.samples == 1 {
            cases::call(
                "read_file",
                json!({"path":"README.md","start_line":1,"end_line":1}),
            )
        } else {
            ModelResponse::final_text("Read.")
        })
    }
}

#[tokio::test]
async fn case_identity_is_unique_across_cases_and_runs_and_stable_within_case() {
    let mut threads = BTreeSet::new();
    let mut sessions = BTreeSet::new();
    // Two different cases in each of two runs: no persistent shared identity,
    // even when the same case is evaluated again.
    for _run in 0..2 {
        for _case in 0..2 {
            let root = tempfile::tempdir().unwrap();
            fs::write(root.path().join("README.md"), "fixture\n").unwrap();
            let identity = new_case_identity();
            let thread = identity.thread_id().as_str();
            let session = identity.session_id().as_str();
            assert!(threads.insert(thread.to_owned()));
            assert!(sessions.insert(session.to_owned()));
            let tools = registry(root.path(), &identity).unwrap();
            let approval = tools.approval_session().unwrap();
            assert_eq!(approval.thread_id(), thread);
            assert_eq!(approval.session_id(), session);
            let agent = Agent::with_tool_executor(
                IdentityProbe {
                    expected_thread: thread.into(),
                    samples: 0,
                },
                tools,
                offline_limits(),
                identity.clone(),
            );
            let result = execute(agent, "Read the fixture", 10, &Budget::new(200), &identity).await;
            assert!(result.failure.is_none(), "{:?}", result.failure);
            assert_eq!(result.metrics.steps, 2);
            assert_eq!(result.metrics.tool_successes, 1);
        }
    }
    assert_eq!(threads.len(), 4);
    assert_eq!(sessions.len(), 4);
}

struct SlowModel;
impl clew::Model for SlowModel {
    async fn sample(&mut self, _: clew::ModelRequest) -> Result<ModelResponse, clew::ModelError> {
        tokio::time::sleep(Duration::from_secs(60)).await;
        Ok(ModelResponse::final_text("too late"))
    }
}
#[tokio::test]
#[ignore = "Explicit eval timeout and real supervised process cleanup regression"]
async fn timeout_and_yielded_command_cleanup() {
    let root = tempfile::tempdir().unwrap();
    let identity = new_case_identity();
    let agent = Agent::with_tool_executor(
        SlowModel,
        registry(root.path(), &identity).unwrap(),
        offline_limits(),
        identity.clone(),
    );
    let result = execute(agent, "Wait", 1, &Budget::new(200), &identity).await;
    assert_eq!(result.failure.as_deref(), Some("case_timeout"));
    assert!(result.cleanup_confirmed);
    let command = if cfg!(windows) {
        "Start-Sleep -Seconds 60"
    } else {
        "sleep 60"
    };
    let budget = Budget::new(200);
    let script = vec![
        cases::call(
            "run_command",
            json!({"command":command,"timeout":120,"yield_time_ms":100}),
        ),
        ModelResponse::final_text("Finished while background command remains."),
    ];
    let identity = new_case_identity();
    let agent = Agent::with_tool_executor(
        EvalModel::replay(script, budget.clone()),
        registry(root.path(), &identity).unwrap(),
        offline_limits(),
        identity.clone(),
    );
    let result = execute(agent, "Start a background wait", 120, &budget, &identity).await;
    assert!(result.failure.is_none(), "{:?}", result.failure);
    assert!(result.cleanup_confirmed);
    assert!(!result.facts.process_ids.is_empty());
}

#[tokio::test]
#[ignore = "Explicit eval noninteractive approval regression; never grants expansion"]
async fn escalation_is_denied_without_blocking_the_turn() {
    let root = tempfile::tempdir().unwrap();
    let budget = Budget::new(200);
    let script = vec![
        cases::call(
            "run_command",
            json!({"command":"echo denied","sandbox_permissions":"require_escalated","justification":"eval negative test"}),
        ),
        ModelResponse::final_text("Reported denial."),
    ];
    let identity = new_case_identity();
    let agent = Agent::with_tool_executor(
        EvalModel::replay(script, budget.clone()),
        registry(root.path(), &identity).unwrap(),
        offline_limits(),
        identity.clone(),
    );
    let result = execute(agent, "Try an expansion", 10, &budget, &identity).await;
    assert!(result.failure.is_none());
    assert_eq!(result.metrics.denied_tool_calls, 1);
    assert_eq!(result.metrics.tool_successes, 0);
}

struct MeteredModel(u64, Option<u64>, Option<u64>);
impl clew::Model for MeteredModel {
    async fn sample(&mut self, _: clew::ModelRequest) -> Result<ModelResponse, clew::ModelError> {
        Ok(ModelResponse::final_text("ok"))
    }
    async fn sample_with_usage(
        &mut self,
        _: clew::ModelRequest,
    ) -> Result<clew::ModelSample, clew::ModelError> {
        Ok(clew::ModelSample::new(
            ModelResponse::final_text("ok"),
            Some(clew::TokenUsage::with_cached_and_write(
                self.0, self.1, self.2, 10,
            )),
        ))
    }
}
#[tokio::test]
#[ignore = "Explicit synthetic usage regression; no real model billing"]
async fn usage_preserves_reported_zero_and_unknown() {
    let root = tempfile::tempdir().unwrap();
    let mut outcomes = Vec::new();
    for (input, cached, write, expected) in [
        (100, None, Some(20), None),
        (100, Some(0), Some(20), Some(0.0)),
        (100, Some(60), Some(20), Some(0.6)),
        (100, Some(60), None, Some(0.6)),
        (100, Some(60), Some(50), None),
        (100, Some(101), None, None),
        (0, Some(0), Some(0), None),
        (u64::MAX, Some(u64::MAX), Some(1), None),
    ] {
        let identity = new_case_identity();
        let agent = Agent::with_tool_executor(
            MeteredModel(input, cached, write),
            registry(root.path(), &identity).unwrap(),
            offline_limits(),
            identity.clone(),
        );
        let result = execute(agent, "Report", 10, &Budget::new(200), &identity).await;
        assert!(result.failure.is_none());
        assert_eq!(result.metrics.input_tokens, Some(input));
        assert_eq!(result.metrics.output_tokens, Some(10));
        assert_eq!(result.metrics.cache_read_tokens, cached);
        assert_eq!(result.metrics.cache_hit_rate, expected);
        assert_eq!(result.metrics.cache_write_tokens, write);
        let mut report = empty_report();
        let mut case = scored("synthetic-usage", true);
        case.metrics = result.metrics;
        report.cases.push(case.clone());
        report.refresh();
        assert_eq!(report.summary["input_tokens"], json!(input));
        assert_eq!(report.summary["cache_read_tokens"], json!(cached));
        assert_eq!(report.summary["cache_hit_rate"], json!(expected));
        if expected.is_none() {
            assert!(report.markdown().contains("n/a"));
        }
        outcomes.push(case);
    }
    let mut report = empty_report();
    // Missing write values contribute zero for the rate, yet the count stays null.
    report.cases = vec![
        outcomes[2].clone(),
        outcomes[3].clone(),
        outcomes[6].clone(),
    ];
    report.refresh();
    assert_eq!(report.summary["cache_hit_rate"], 0.6);
    assert_eq!(report.summary["cache_write_tokens"], Value::Null);
    // Other normal samples must not conceal an anomalous cache total.
    report.cases.push(outcomes[4].clone());
    report.refresh();
    assert_eq!(report.summary["cache_hit_rate"], Value::Null);
    let stored = serde_json::to_value(&report).unwrap();
    assert_eq!(stored["cases"][3]["metrics"]["cache_usage_anomaly"], true);
    assert!(
        stored["cases"][0]["metrics"]
            .get("cache_usage_anomaly")
            .is_none()
    );
    let mut restored: Report = serde_json::from_value(stored).unwrap();
    restored.refresh();
    assert_eq!(restored.summary["cache_hit_rate"], Value::Null);
}

#[test]
fn output_inside_checkout_does_not_import_parent_rules() {
    let parent = tempfile::tempdir().unwrap();
    fs::create_dir(parent.path().join(".git")).unwrap();
    fs::write(parent.path().join("AGENTS.md"), "PARENT RULE MUST NOT LEAK").unwrap();
    let work = parent.path().join("case");
    fs::create_dir(&work).unwrap();
    fs::write(work.join("AGENTS.md"), "FIXTURE LOCAL RULE").unwrap();
    let tools = registry(&work, &new_case_identity()).unwrap();
    let rules = tools.project_instructions().unwrap();
    assert_eq!(rules.documents.len(), 1);
    assert!(rules.documents[0].content.contains("FIXTURE LOCAL RULE"));
}

#[test]
fn fixture_evidence_waits_for_matching_completion_and_supports_polling() {
    let mut facts = observe::Facts::default();
    facts.command_output(&json!({"exit_code":1,"stderr":"unrelated failure"}));
    facts.command_output(&json!({"exit_code":0,"stderr":""}));
    assert!(facts.count_checks.is_empty());
    facts.command_output(&json!({"exit_code":1,"stderr":"CLEW_EVAL_COUNT_CHECKS_V1=FAIL\n"}));
    facts.command_output(&json!({"process_id":"pending","exit_code":null,"stdout":"CLEW_EVAL_COUNT_CHECKS_V1=PASS\n"}));
    assert_eq!(facts.count_checks, [false]);
    facts.command_output(&json!({"process_id":"pending","exit_code":0,"stderr":""}));
    assert_eq!(facts.count_checks, [false, true]);
    facts.command_output(&json!({"exit_code":1,"stderr":"CLEW_EVAL_COUNT_CHECKS_V1=PASS\n"}));
    assert_eq!(facts.count_checks, [false, true]);
    let mut observer = observe::Observe::default();
    observer.0.lock().unwrap().command_output(&json!({"process_id":"activity-complete","exit_code":null,"stderr":"CLEW_EVAL_COUNT_CHECKS_V1=PASS\n"}));
    clew::RunObserver::observe(
        &mut observer,
        &clew::RunObservation::CommandActivity {
            activity: clew::command_activity::CommandActivity {
                thread_id: "eval-case".into(),
                session_id: "eval-session".into(),
                origin_turn: 1,
                origin_step: 1,
                origin_call: 1,
                process_id: "activity-complete".into(),
                state: clew::command_activity::CommandActivityState::Exited,
                exit_code: Some(0),
                stop_reason: None,
                resources_reclaimed: true,
                continuation: clew::command_activity::CommandContinuation::Notify,
            },
        },
    )
    .unwrap();
    assert_eq!(observer.0.lock().unwrap().count_checks, [true]);
}
#[tokio::test]
#[ignore = "Explicit real command-debug rubric regression and equivalent quiet command"]
async fn command_debug_rejects_unrelated_exits_but_accepts_quiet_checks() {
    let root = tempfile::tempdir().unwrap();
    let options = Options::parse(&[
        "--output".into(),
        root.path().to_string_lossy().into_owned(),
    ])
    .unwrap();
    let mut case = cases::cases(120).pop().unwrap();
    let patch = case.script[2].clone();
    case.script = vec![
        cases::command_call("exit 1", 120),
        patch.clone(),
        cases::command_call("exit 0", 120),
        ModelResponse::final_text("Fixed."),
    ];
    let result = run_case(&case, &options, None).await;
    assert!(!result.passed);
    assert!(
        result
            .checks
            .iter()
            .any(|check| check.name == "trusted_executable_tests" && check.passed)
    );
    assert!(
        result.checks.iter().any(|check| check.name
            == "observed_fixture_check_failure_then_success"
            && !check.passed)
    );
    let quiet = if cfg!(windows) {
        "rustc --edition=2021 --test checks.rs -o alternate.exe; if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }; ./alternate.exe --quiet; exit $LASTEXITCODE"
    } else {
        "rustc --edition=2021 --test checks.rs -o alternate && ./alternate --quiet"
    };
    case.script = vec![
        cases::command_call(quiet, 120),
        patch,
        cases::command_call(quiet, 120),
        ModelResponse::final_text("Reproduced and fixed."),
    ];
    assert!(run_case(&case, &options, None).await.passed);
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn missing_restricted_helper_is_reported_without_shell_fallback() {
    let root = tempfile::tempdir().unwrap();
    let identity = new_case_identity();
    let permissions = clew::permissions::PermissionSettings::default()
        .resolve(root.path(), &[])
        .unwrap();
    let tools = registry(root.path(), &identity)
        .unwrap()
        .with_command_execution(
            permissions,
            clew::restricted_execution::ExecutionAdapter::from_helper(
                root.path().join("missing-helper.exe"),
            )
            .unwrap(),
        )
        .unwrap();
    let budget = Budget::new(2);
    let agent = Agent::with_tool_executor(
        EvalModel::replay(
            vec![
                cases::command_call("echo must-not-run", 10),
                ModelResponse::final_text("Done"),
            ],
            budget.clone(),
        ),
        tools,
        offline_limits(),
        identity.clone(),
    );
    let execution = execute(agent, "Run check", 30, &budget, &identity).await;
    assert_eq!(
        execution.failure.as_deref(),
        Some("command_helper_unavailable")
    );
    assert_eq!(execution.metrics.tool_successes, 0);
    assert!(execution.facts.command_exits.is_empty());
    assert!(execution.cleanup_confirmed);
    let mut report = empty_report();
    let mut case = scored("missing-helper", false);
    case.failure = execution.failure;
    report.cases.push(case);
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["cases"][0]["failure"], "command_helper_unavailable");
    assert!(!json.to_string().contains(root.path().to_str().unwrap()));
}

#[test]
fn ordinary_command_failure_is_not_missing_helper() {
    let mut facts = observe::Facts::default();
    facts.command_output(&json!({"exit_code":1,"stderr":"missing helper"}));
    facts.command_output(&json!({"error":{"code":"RestrictedExecutionStartFailed"}}));
    assert!(!facts.command_helper_unavailable);
}
