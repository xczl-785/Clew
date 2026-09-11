use permission_sandbox_lab::{ScenarioRunner, config};

#[test]
fn lost_result_preserves_effects_and_returns_unknown_without_replay() {
    let text = r#"
version = 1
approval_policy = "on_request"
[profile]
write = ["/workspace"]
[policy]
default = "allow"
[commands.work]
operations = [{op="append",path="/workspace/log",content="once"},{op="write",path="/workspace/later",content="later"}]
[[turns]]
calls = [{command="work",fault={kind="lost_result",operation=1},internal_retry={requested={write=["/archive"]},reason="retry"}}]
"#;
    let scenario = config::parse(text)
        .expect("lost result fault must be configurable")
        .scenario;
    let r = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(format!("{:?}", r.calls[0].outcome), "ExecutionUnknown");
    assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0].attempts.len(), 1);
    assert_eq!(r.final_files["/workspace/log"], b"once");
    assert!(!r.final_files.contains_key("/workspace/later"));
    assert!(!r.trace().contains("ApprovalRequested"));
    assert!(!r.trace().contains("InternalRetryRequested"));
    assert!(
        !r.events
            .iter()
            .any(|e| matches!(e.kind, EventKind::OperationCompleted { index: 0, .. }))
    );
    assert!(config::parse(&text.replace("operation=1", "operation=0")).is_err());
    assert!(config::parse(&text.replace("operation=1", "operation=3")).is_err());
    let mut denied = config::parse(text).unwrap().scenario;
    denied.profile = Profile::default();
    denied.turns[0][0].internal_retry = None;
    let denied_report = ScenarioRunner.run(&denied).unwrap();
    assert_eq!(denied_report.calls[0].outcome, Outcome::SandboxDenied);
    assert!(denied_report.final_files.is_empty());

    let mut unknown = config::parse(text).unwrap().scenario;
    unknown.turns[0][0].internal_retry = None;
    unknown.recovery.push(RecoveryRule {
        command: unknown.turns[0][0].command.clone(),
        checks: vec![ArtifactCheck {
            path: "/workspace/log".into(),
            expected: Some(b"once".to_vec()),
        }],
        requested: Profile::writable("/archive"),
        reason: "must not continue unknown result automatically".into(),
        fault: Fault::None,
    });
    let unknown_report = ScenarioRunner.run(&unknown).unwrap();
    assert_eq!(unknown_report.calls[0].outcome, Outcome::ExecutionUnknown);
    assert_eq!(unknown_report.calls.len(), 1);
    assert!(!unknown_report.trace().contains("RecoverySubmitted"));
}

#[test]
fn hard_denial_is_checked_before_approval_and_mutation() {
    let text = r#"
version = 1
approval_policy = "on_request"
[profile]
write = ["/"]
[policy]
default = "allow"
[denied]
write = ["/system"]
[commands.work]
operations = [{op="write",path="/workspace/log",content="x"},{op="write",path="/system/file",content="x"}]
[[turns]]
calls = [{command="work"}]
"#;
    let experiment = config::parse(text).expect("resource denials must be configurable");
    let report = ScenarioRunner.run(&experiment.scenario).unwrap();
    assert_eq!(
        format!("{:?}", report.calls[0].outcome),
        "ResourceForbidden"
    );
    assert!(report.final_files.is_empty());
    assert!(!report.trace().contains("AttemptStarted"));
    assert!(!report.trace().contains("ApprovalRequested"));
}
use permission_sandbox_lab::*;

fn fixture() -> Scenario {
    let command = Command::new(vec![Operation::Copy {
        from: "/workspace/report".into(),
        to: "/archive/report".into(),
    }]);
    let requested = Profile::writable("/archive");
    let mut call = Call::new(command.clone());
    call.internal_retry = Some(InternalRetry {
        requested: requested.clone(),
        reason: "archive report".into(),
        fault: Fault::None,
    });
    Scenario {
        initial: [("/workspace/report".into(), b"complete".to_vec())].into(),
        reviewer: vec![ReviewRule {
            command,
            requested: requested.clone(),
            decision: ApprovalDecision::ApproveTurn(requested),
        }],
        turns: vec![vec![call]],
        ..Scenario::default()
    }
}
fn run(scenario: &Scenario) -> RunReport {
    ScenarioRunner.run(scenario).unwrap()
}

#[test]
fn approved_retry_keeps_call_but_creates_new_attempt_and_process() {
    let scenario = fixture();
    let report = run(&scenario);
    assert_eq!(report.calls.len(), 1);
    let call = &report.calls[0];
    assert_eq!(call.outcome, Outcome::Success);
    assert_eq!(call.attempts.len(), 2);
    let a = &call.attempts[0];
    let b = &call.attempts[1];
    assert_eq!(a.outcome, Outcome::SandboxDenied);
    assert_eq!(a.mode, ExecutionMode::DefaultRestricted);
    assert_eq!(b.mode, ExecutionMode::GrantedRestricted);
    assert_eq!(a.identity.call, b.identity.call);
    assert_ne!(a.identity.attempt, b.identity.attempt);
    assert_ne!(a.identity.simulated_process, b.identity.simulated_process);
    assert_eq!(a.after, b.before);
    assert!(!a.effective.can_write("/archive/report"));
    assert!(b.effective.can_write("/archive/report"));
    assert!(!b.effective.can_write("/other/report"));
    assert!(!scenario.profile.can_write("/archive/report"));
    assert_eq!(report.final_files["/archive/report"], b"complete");
    let approval = report
        .events
        .iter()
        .find(|e| e.kind == EventKind::ApprovalRequested)
        .unwrap();
    assert_eq!(approval.identity.attempt, None);
    assert_eq!(approval.identity.simulated_process, None);
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::ResultReturned(_)))
            .count(),
        1
    );
}

#[test]
fn rejected_or_missing_approval_never_starts_second_attempt() {
    for missing in [false, true] {
        let mut s = fixture();
        if missing {
            s.reviewer.clear();
        } else {
            s.reviewer[0].decision = ApprovalDecision::Deny;
        }
        let r = run(&s);
        assert_eq!(r.calls[0].attempts.len(), 1);
        assert_eq!(
            r.calls[0].outcome,
            if missing {
                Outcome::ReviewerMissing
            } else {
                Outcome::ApprovalDenied
            }
        );
        assert_eq!(r.initial, r.final_files);
    }
}

#[test]
fn partial_approval_stops_after_second_resource_denial_without_caller_recovery() {
    let mut s = fixture();
    s.reviewer[0].decision = ApprovalDecision::ApproveTurn(Profile::writable("/archive/other"));
    s.recovery.push(RecoveryRule {
        command: s.turns[0][0].command.clone(),
        checks: vec![ArtifactCheck {
            path: "/workspace/report".into(),
            expected: Some(b"complete".to_vec()),
        }],
        requested: Profile::writable("/archive"),
        reason: "must not chain".into(),
        fault: Fault::None,
    });
    let r = run(&s);
    assert_eq!(r.calls.len(), 1);
    assert_eq!(r.calls[0].attempts.len(), 2);
    assert_eq!(r.calls[0].outcome, Outcome::SandboxDenied);
    assert!(r.trace().contains("internal retry limit reached"));
    assert!(!r.trace().contains("RecoverySubmitted"));
}

#[test]
fn second_attempt_failure_preserves_partial_bytes_and_actual_error() {
    let mut s = fixture();
    s.turns[0][0].internal_retry.as_mut().unwrap().fault = Fault::PartialWrite {
        operation: 0,
        bytes: 3,
    };
    let r = run(&s);
    assert_eq!(r.calls[0].attempts.len(), 2);
    assert_eq!(r.calls[0].outcome, Outcome::ExecutionFailed);
    assert_eq!(r.calls[0].failed_operation, Some(0));
    assert_eq!(r.final_files["/archive/report"], b"com");
    assert_eq!(r.calls[0].attempts[1].after, r.final_files);
}

#[test]
fn never_and_ordinary_failure_do_not_request_internal_approval() {
    let mut s = fixture();
    s.approval_policy = ApprovalPolicy::Never;
    let r = run(&s);
    assert_eq!(r.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(r.calls[0].attempts.len(), 1);
    assert!(!r.trace().contains("ApprovalRequested"));
    s.approval_policy = ApprovalPolicy::OnRequest;
    s.profile = Profile::writable("/");
    s.initial.clear();
    let r = run(&s);
    assert_eq!(r.calls[0].outcome, Outcome::ExecutionFailed);
    assert_eq!(r.calls[0].attempts.len(), 1);
    assert!(!r.trace().contains("ApprovalRequested"));
}

#[test]
fn completed_append_prevents_whole_command_replay_even_if_bytes_would_match() {
    let mut s = fixture();
    s.turns[0][0].command.operations.insert(
        0,
        Operation::Append("/workspace/log".into(), b"once".to_vec()),
    );
    let r = run(&s);
    assert_eq!(r.calls[0].attempts.len(), 1);
    assert_eq!(r.final_files["/workspace/log"], b"once");
    assert!(r.trace().contains("completed side-effecting operations"));
    assert!(!r.trace().contains("ApprovalRequested"));
}

#[test]
fn first_attempt_partial_write_returns_changed_target_without_retry() {
    for bytes in [0, 3] {
        let mut s = fixture();
        s.profile = Profile::writable("/");
        s.initial
            .insert("/archive/report".into(), b"old report".to_vec());
        s.turns[0][0].fault = Fault::PartialWrite {
            operation: 0,
            bytes,
        };
        let r = run(&s);
        let call = &r.calls[0];
        assert_eq!(call.outcome, Outcome::ExecutionFailed);
        assert_eq!(call.failed_operation, Some(0));
        assert_eq!(call.attempts.len(), 1);
        assert_eq!(r.final_files["/archive/report"], b"complete"[..bytes]);
        assert_eq!(call.attempts[0].after, r.final_files);
        assert!(!r.trace().contains("ApprovalRequested"));
        assert!(!r.trace().contains("InternalRetryRequested"));
        assert!(!r.trace().contains("RecoverySubmitted"));
    }
}

#[test]
fn completed_network_blocks_retry_even_without_file_changes() {
    let mut s = fixture();
    s.profile.network = true;
    s.turns[0][0]
        .command
        .operations
        .insert(0, Operation::Network("example.invalid".into()));
    let r = run(&s);
    assert_eq!(r.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(r.calls[0].failed_operation, Some(1));
    assert_eq!(r.calls[0].attempts.len(), 1);
    assert_eq!(r.initial, r.final_files);
    assert!(r.trace().contains("completed side-effecting operations"));
    assert!(!r.trace().contains("ApprovalRequested"));
}

#[test]
fn completed_read_allows_retry_when_no_side_effects_occurred() {
    let mut s = fixture();
    s.turns[0][0]
        .command
        .operations
        .insert(0, Operation::Read("/workspace/report".into()));
    s.reviewer[0].command = s.turns[0][0].command.clone();
    let r = run(&s);
    assert_eq!(r.calls[0].outcome, Outcome::Success);
    assert_eq!(r.calls[0].attempts.len(), 2);
    assert_eq!(r.calls[0].attempts[0].before, r.calls[0].attempts[0].after);
    assert_eq!(r.final_files["/archive/report"], b"complete");
}

#[test]
fn hard_denials_cover_reads_copy_network_and_path_component_boundaries() {
    let mut s = fixture();
    s.profile = Profile::writable("/");
    s.denied.read = vec!["/workspace".into()];
    assert_eq!(run(&s).calls[0].outcome, Outcome::ResourceForbidden);
    s.denied.read = vec!["/work".into()];
    assert_eq!(run(&s).calls[0].outcome, Outcome::Success);
    s.turns[0][0] = Call::new(Command::new(vec![Operation::Network(
        "example.invalid".into(),
    )]));
    s.profile.network = true;
    s.denied.network = true;
    assert_eq!(run(&s).calls[0].outcome, Outcome::ResourceForbidden);
}

#[test]
fn retry_configuration_is_explicit_and_validated() {
    let text = include_str!("../configs/internal-retry.toml");
    let s = config::parse(text).unwrap().scenario;
    assert_eq!(run(&s).calls[0].attempts.len(), 2);
    assert!(config::parse(&text.replace("reason = \"归档报告\"", "reason = \"\"")).is_err());
}
#[test]
fn caller_artifact_checks_cannot_read_hard_denied_paths() {
    let mut s = fixture();
    s.turns[0][0].internal_retry = None;
    s.initial
        .insert("/secrets/proof".into(), b"secret".to_vec());
    s.profile.read.push("/secrets".into());
    s.denied.read.push("/secrets".into());
    s.recovery.push(RecoveryRule {
        command: s.turns[0][0].command.clone(),
        checks: vec![ArtifactCheck {
            path: "/secrets/proof".into(),
            expected: Some(b"secret".to_vec()),
        }],
        requested: Profile::writable("/archive"),
        reason: "check denied evidence".into(),
        fault: Fault::None,
    });
    let r = run(&s);
    assert_eq!(r.calls.len(), 1);
    assert!(r.events.iter().any(|e| matches!(
        &e.kind,
        EventKind::ArtifactChecked {
            state: ArtifactState::Unreadable,
            ..
        }
    )));
    assert!(!r.trace().contains("RecoverySubmitted"));
}
