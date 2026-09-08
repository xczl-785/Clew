use permission_sandbox_lab::*;

fn write(path: &str) -> Call {
    Call::new(Command::new(vec![Operation::Write(
        path.into(),
        b"saved".to_vec(),
    )]))
}

fn session_scenario() -> Scenario {
    let mut first = write("/data/a");
    first.requested = Profile::writable("/data");
    Scenario {
        reviewer: vec![ReviewRule {
            command: first.command.clone(),
            requested: first.requested.clone(),
            decision: ApprovalDecision::ApproveSessionResources(first.requested.clone()),
        }],
        turns: vec![vec![first], vec![write("/data/b"), write("/other/c")]],
        ..Scenario::default()
    }
}

#[test]
fn session_resources_cross_turns_without_expanding_scope() {
    let report = ScenarioRunner.run(&session_scenario()).unwrap();
    assert_eq!(report.calls[1].outcome, Outcome::Success);
    assert_eq!(report.calls[2].outcome, Outcome::SandboxDenied);
    assert_eq!(report.final_files["/data/b"], b"saved");
    assert!(!report.final_files.contains_key("/other/c"));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| matches!(e.kind, EventKind::ApprovalRequested))
            .count(),
        1
    );
}

#[test]
fn new_session_keeps_supplied_files_but_not_authority() {
    let runner = ScenarioRunner;
    let first = runner.run(&session_scenario()).unwrap();
    let next = Scenario {
        initial: first.final_files.clone(),
        turns: vec![vec![write("/data/new")]],
        ..Scenario::default()
    };
    let report = runner.run(&next).unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(report.final_files, first.final_files);
    assert!(matches!(
        first.events.last().unwrap().kind,
        EventKind::SessionEnded { .. }
    ));
}

#[test]
fn session_resources_do_not_extend_command_approval_or_override_forbidden() {
    let mut scenario = session_scenario();
    let original = scenario.turns[0][0].clone();
    scenario
        .policy
        .rules
        .push((original.command.clone(), PolicyDecision::Prompt));
    let forbidden = write("/data/forbidden");
    scenario
        .policy
        .rules
        .push((forbidden.command.clone(), PolicyDecision::Forbidden));
    scenario.turns[0].push(original.clone());
    scenario.turns[1] = vec![original, forbidden];
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[1].identity.approval, None);
    assert!(report.calls[2].identity.approval.is_some());
    assert_eq!(report.calls[2].outcome, Outcome::Success);
    assert_eq!(report.calls[3].outcome, Outcome::PolicyDenied);
    assert_eq!(report.calls[3].identity.attempt, None);
    assert_eq!(report.calls[3].identity.approval, None);
}

#[test]
fn mixed_grants_expire_independently_and_trace_shows_sources() {
    let mut scenario = session_scenario();
    let mut temporary = write("/temporary/a");
    temporary.requested = Profile::writable("/temporary");
    scenario.reviewer.push(ReviewRule {
        command: temporary.command.clone(),
        requested: temporary.requested.clone(),
        decision: ApprovalDecision::ApproveTurn(temporary.requested.clone()),
    });
    scenario.turns[0].extend([temporary, write("/temporary/b")]);
    scenario.turns[1] = vec![write("/data/c"), write("/temporary/c")];
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(
        report
            .calls
            .iter()
            .map(|c| c.outcome.clone())
            .collect::<Vec<_>>(),
        vec![
            Outcome::Success,
            Outcome::Success,
            Outcome::Success,
            Outcome::Success,
            Outcome::SandboxDenied
        ]
    );
    assert!(report.events.iter().any(|e| matches!(&e.kind, EventKind::ResourceAuthority { session, turn, .. } if e.identity.turn == 2 && session.can_write("/data/c") && !turn.can_write("/temporary/c"))));
    assert!(report.events.iter().any(|e| matches!(&e.kind, EventKind::TurnEnded { expired_resources, .. } if expired_resources.can_write("/temporary") && !expired_resources.can_write("/data"))));
}

#[test]
fn session_grants_validate_scope_and_do_not_autoapprove_new_requests() {
    let mut scenario = session_scenario();
    scenario.reviewer[0].decision =
        ApprovalDecision::ApproveSessionResources(Profile::writable("/"));
    assert_eq!(
        ScenarioRunner.run(&scenario).unwrap().calls[0].outcome,
        Outcome::InvalidGrant
    );
    scenario = session_scenario();
    scenario.turns[1][0].requested = Profile::writable("/other");
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[1].outcome, Outcome::ReviewerMissing);
    assert_eq!(report.calls[1].identity.attempt, None);
}

#[test]
fn recovery_checks_and_continuation_use_session_authority() {
    let mut scenario = session_scenario();
    let command = Command::new(vec![Operation::Copy {
        from: "/data/a".into(),
        to: "/outside/a".into(),
    }]);
    let requested = Profile::writable("/outside");
    scenario.turns[1] = vec![Call::new(command.clone())];
    scenario.recovery.push(RecoveryRule {
        command: command.clone(),
        checks: vec![ArtifactCheck {
            path: "/data/a".into(),
            expected: Some(b"saved".to_vec()),
        }],
        requested: requested.clone(),
        reason: "verified source".into(),
        fault: Fault::None,
    });
    scenario.reviewer.push(ReviewRule {
        command,
        requested: requested.clone(),
        decision: ApprovalDecision::ApproveTurn(requested),
    });
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls.len(), 3);
    assert_eq!(report.calls[1].outcome, Outcome::SandboxDenied);
    assert_eq!(report.calls[2].outcome, Outcome::Success);
    assert_eq!(report.calls[2].identity.recovery_of, Some(2));
    assert_eq!(report.final_files["/outside/a"], b"saved");
}
