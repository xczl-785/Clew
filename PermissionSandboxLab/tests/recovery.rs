#[path = "support/scenarios.rs"]
mod scenarios;
use permission_sandbox_lab::*;

fn recovery_scenario() -> Scenario {
    let mut scenario = scenarios::partial_failure();
    let original = scenario.turns[0][0].command.clone();
    let retry = Command::new(original.operations[2..].to_vec());
    let requested = Profile::writable("/outside");
    scenario.reviewer.push(ReviewRule {
        command: retry,
        requested: requested.clone(),
        decision: ApprovalDecision::ApproveTurn(requested.clone()),
    });
    scenario.recovery.push(RecoveryRule {
        command: original,
        checks: vec![ArtifactCheck {
            path: "/workspace/data".into(),
            expected: Some(b"complete".to_vec()),
        }],
        requested,
        reason: "verified source; continue only unfinished operations".into(),
        fault: Fault::None,
    });
    scenario
}

#[test]
fn verified_resource_failure_submits_a_new_call_without_replaying_completed_work() {
    let report = ScenarioRunner.run(&recovery_scenario()).unwrap();
    assert_eq!(
        report.calls.len(),
        2,
        "a verified denial must produce a new continuation call"
    );
    assert_eq!(report.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(report.calls[0].failed_operation, Some(2));
    assert_eq!(report.calls[1].outcome, Outcome::Success);
    assert_eq!(
        report.calls[1].identity.recovery_of,
        report.calls[0].identity.call
    );
    assert_ne!(report.calls[0].identity.call, report.calls[1].identity.call);
    assert_ne!(
        report.calls[0].identity.attempt,
        report.calls[1].identity.attempt
    );
    assert_eq!(report.final_files["/workspace/log"], b"entry\n");
    assert_eq!(report.final_files["/outside/data"], b"complete");
    let returned = report
        .events
        .iter()
        .position(|e| e.kind == EventKind::ResultReturned(Outcome::SandboxDenied))
        .unwrap();
    let checked = report
        .events
        .iter()
        .position(|e| {
            matches!(
                e.kind,
                EventKind::ArtifactChecked {
                    state: ArtifactState::Matched,
                    ..
                }
            )
        })
        .unwrap();
    let submitted = report
        .events
        .iter()
        .position(|e| matches!(e.kind, EventKind::RecoverySubmitted { .. }))
        .unwrap();
    let approved = report
        .events
        .iter()
        .position(|e| e.kind == EventKind::ApprovalRequested)
        .unwrap();
    assert!(returned < checked && checked < submitted && submitted < approved);
}

#[test]
fn missing_incomplete_or_unreadable_artifacts_stop_before_requesting_permissions() {
    for (path, expected, state) in [
        (
            "/workspace/missing",
            b"complete".to_vec(),
            ArtifactState::Missing,
        ),
        (
            "/workspace/data",
            b"wrong".to_vec(),
            ArtifactState::ContentMismatch,
        ),
        (
            "/hidden/data",
            b"complete".to_vec(),
            ArtifactState::Unreadable,
        ),
    ] {
        let mut scenario = recovery_scenario();
        scenario
            .initial
            .insert("/hidden/data".into(), b"complete".to_vec());
        scenario.recovery[0].checks = vec![ArtifactCheck {
            path: path.into(),
            expected: Some(expected),
        }];
        let report = ScenarioRunner.run(&scenario).unwrap();
        assert_eq!(report.calls.len(), 1);
        assert!(report.events.iter().any(|e| e.kind
            == EventKind::ArtifactChecked {
                path: path.into(),
                state: state.clone()
            }));
        assert!(
            report
                .events
                .iter()
                .any(|e| e.kind == EventKind::RecoveryStopped(RecoveryStop::ArtifactCheckFailed))
        );
        assert!(
            !report
                .events
                .iter()
                .any(|e| e.kind == EventKind::ApprovalRequested)
        );
        assert!(!report.final_files.contains_key("/outside/data"));
    }
}

#[test]
fn only_complete_bytes_pass_even_when_length_matches() {
    let mut scenario = recovery_scenario();
    scenario.recovery[0].checks[0].expected = Some(b"Complete".to_vec());
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls.len(), 1);
    assert_eq!(report.final_files["/workspace/data"].len(), 8);
    assert!(report.events.iter().any(|e| matches!(
        e.kind,
        EventKind::ArtifactChecked {
            state: ArtifactState::ContentMismatch,
            ..
        }
    )));
}

#[test]
fn absence_guard_prevents_overwriting_an_existing_target() {
    let mut scenario = recovery_scenario();
    scenario.profile.read.push("/outside".into());
    scenario.recovery[0].checks.push(ArtifactCheck {
        path: "/outside/data".into(),
        expected: None,
    });
    let allowed = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(allowed.calls[1].outcome, Outcome::Success);
    scenario
        .initial
        .insert("/outside/data".into(), b"old".to_vec());
    let blocked = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(blocked.calls.len(), 1);
    assert_eq!(blocked.final_files["/outside/data"], b"old");
    assert!(blocked.events.iter().any(|e| matches!(
        e.kind,
        EventKind::ArtifactChecked {
            state: ArtifactState::UnexpectedFile,
            ..
        }
    )));
}

#[test]
fn ordinary_failure_does_not_escalate_even_with_intact_source_and_partial_target() {
    let mut scenario = recovery_scenario();
    scenario.profile.write.push("/outside".into());
    scenario.turns[0][0].fault = Fault::PartialWrite {
        operation: 2,
        bytes: 3,
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls.len(), 1);
    assert_eq!(report.calls[0].outcome, Outcome::ExecutionFailed);
    assert_eq!(report.calls[0].failed_operation, Some(2));
    assert_eq!(report.final_files["/workspace/data"], b"complete");
    assert_eq!(report.final_files["/outside/data"], b"com");
    assert!(
        report
            .events
            .iter()
            .any(|e| e.kind == EventKind::RecoveryStopped(RecoveryStop::NotResourceDenial))
    );
    assert!(
        !report
            .events
            .iter()
            .any(|e| e.kind == EventKind::ApprovalRequested)
    );
}

#[test]
fn new_call_still_obeys_policy_and_approval_denial() {
    for forbid in [false, true] {
        let mut scenario = recovery_scenario();
        let command = scenario.reviewer[0].command.clone();
        scenario.reviewer[0].decision = ApprovalDecision::Deny;
        if forbid {
            scenario
                .policy
                .rules
                .push((command, PolicyDecision::Forbidden));
        }
        let report = ScenarioRunner.run(&scenario).unwrap();
        assert_eq!(report.calls.len(), 2);
        assert_eq!(
            report.calls[1].outcome,
            if forbid {
                Outcome::PolicyDenied
            } else {
                Outcome::ApprovalDenied
            }
        );
        assert!(report.calls[1].identity.attempt.is_none());
        assert!(report.calls[1].identity.simulated_process.is_none());
        assert_eq!(report.final_files["/workspace/log"], b"entry\n");
    }
}

#[test]
fn a_second_sandbox_denial_stops_at_one_continuation() {
    let mut scenario = recovery_scenario();
    scenario.reviewer[0].decision = ApprovalDecision::ApproveTurn(Profile::default());
    // Even if a rule matches the generated continuation, it must not be recursively dispatched.
    let mut second_rule = scenario.recovery[0].clone();
    second_rule.command = scenario.reviewer[0].command.clone();
    scenario.recovery.push(second_rule);
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls.len(), 2);
    assert!(
        report
            .calls
            .iter()
            .all(|c| c.outcome == Outcome::SandboxDenied)
    );
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::RecoverySubmitted { .. }))
            .count(),
        1
    );
    assert!(report.events.iter().any(|e| matches!(
        e.kind,
        EventKind::RecoveryFinished {
            outcome: Outcome::SandboxDenied,
            limit_reached: true,
            ..
        }
    )));
}

#[test]
fn failure_during_continuation_keeps_partial_target_and_stops() {
    let mut scenario = recovery_scenario();
    scenario.recovery[0].fault = Fault::PartialWrite {
        operation: 0,
        bytes: 2,
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls.len(), 2);
    assert_eq!(report.calls[1].outcome, Outcome::ExecutionFailed);
    assert_eq!(report.calls[1].failed_operation, Some(0));
    assert_eq!(report.final_files["/outside/data"], b"co");
    assert_eq!(report.final_files["/workspace/log"], b"entry\n");
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.kind == EventKind::ApprovalRequested)
            .count(),
        1
    );
}

#[test]
fn successful_call_and_creation_failure_do_not_start_recovery() {
    for fault in [Fault::None, Fault::Spawn] {
        let mut scenario = recovery_scenario();
        scenario.profile.write.push("/outside".into());
        scenario.turns[0][0].fault = fault.clone();
        let report = ScenarioRunner.run(&scenario).unwrap();
        assert_eq!(report.calls.len(), 1);
        let reason = if fault == Fault::None {
            RecoveryStop::OriginalSucceeded
        } else {
            RecoveryStop::NotResourceDenial
        };
        assert!(
            report
                .events
                .iter()
                .any(|e| e.kind == EventKind::RecoveryStopped(reason.clone()))
        );
    }
}

#[test]
fn all_unfinished_operations_continue_in_order_without_completed_prefix() {
    let mut scenario = recovery_scenario();
    let last = Operation::Append("/workspace/done".into(), b"done".to_vec());
    scenario.turns[0][0].command.operations.push(last.clone());
    scenario.recovery[0].command.operations.push(last.clone());
    scenario.reviewer[0].command.operations.push(last);
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[1].outcome, Outcome::Success);
    assert_eq!(report.final_files["/workspace/done"], b"done");
    assert_eq!(report.final_files["/workspace/log"], b"entry\n");
    assert!(!report.calls[0].after.contains_key("/workspace/done"));
}

#[test]
fn invalid_and_duplicate_recovery_rules_are_reported_as_scenario_errors() {
    let mut scenario = recovery_scenario();
    scenario.recovery[0].checks.clear();
    assert!(ScenarioRunner.run(&scenario).is_err());
    let mut scenario = recovery_scenario();
    scenario.recovery[0].checks[0].path = "/workspace/../hidden".into();
    assert!(ScenarioRunner.run(&scenario).is_err());
    let mut scenario = recovery_scenario();
    scenario.recovery.push(scenario.recovery[0].clone());
    assert!(ScenarioRunner.run(&scenario).is_err());
}
