use permission_sandbox_lab::*;

fn fixture(command_scope: GrantScope, resource_scope: GrantScope) -> Scenario {
    let mut call = Call::new(Command::new(vec![Operation::Write(
        "/data/a".into(),
        b"ok".to_vec(),
    )]));
    call.requested = Profile::writable("/data");
    Scenario {
        policy: ExecPolicy {
            default: PolicyDecision::Prompt,
            rules: vec![],
        },
        reviewer: vec![ReviewRule {
            command: call.command.clone(),
            requested: call.requested.clone(),
            decision: ApprovalDecision::Approve {
                resources: call.requested.clone(),
                command_scope,
                resource_scope,
            },
        }],
        turns: vec![vec![call.clone()], vec![call]],
        ..Scenario::default()
    }
}

#[test]
fn same_request_reuses_session_command_and_resource_authority() {
    let report = ScenarioRunner
        .run(&fixture(GrantScope::Session, GrantScope::Session))
        .unwrap();
    assert_eq!(report.calls[1].outcome, Outcome::Success);
    assert_eq!(report.calls[1].identity.approval, None);
}

fn source(report: &RunReport, call: usize) -> CommandApprovalSource {
    report
        .events
        .iter()
        .find_map(|event| match event.kind {
            EventKind::CommandAuthorizationChecked { source, .. }
                if event.identity.call == Some(call) =>
            {
                Some(source)
            }
            _ => None,
        })
        .unwrap()
}

#[test]
fn command_and_resource_scopes_expire_independently() {
    for (command_scope, resource_scope, expected_source, resources_covered) in [
        (
            GrantScope::Session,
            GrantScope::Turn,
            CommandApprovalSource::Session,
            false,
        ),
        (
            GrantScope::Turn,
            GrantScope::Session,
            CommandApprovalSource::Missing,
            true,
        ),
    ] {
        let report = ScenarioRunner
            .run(&fixture(command_scope, resource_scope))
            .unwrap();
        assert_eq!(source(&report, 2), expected_source);
        assert!(report.calls[1].identity.approval.is_some());
        assert!(report.events.iter().any(|e| e.identity.call == Some(2) && matches!(e.kind, EventKind::AuthorizationChecked { resources_covered: actual, .. } if actual == resources_covered)));
    }
}

#[test]
fn changed_context_misses_even_when_resource_permissions_are_available() {
    for same_turn in [false, true] {
        for change in 0..4 {
            let mut scenario = fixture(GrantScope::Session, GrantScope::Session);
            scenario.profile = Profile::writable("/");
            let mut changed = scenario.turns[1][0].clone();
            match change {
                0 => changed.command.cwd = "/another".into(),
                1 => {
                    changed.command.operations =
                        vec![Operation::Write("/data/a".into(), b"changed".to_vec())]
                }
                2 => changed.requested.write.push("/other".into()),
                _ => changed.requested = Profile::default(),
            }
            scenario.reviewer.push(ReviewRule {
                command: changed.command.clone(),
                requested: changed.requested.clone(),
                decision: ApprovalDecision::Deny,
            });
            if same_turn {
                scenario.turns = vec![vec![scenario.turns[0][0].clone(), changed]];
            } else {
                scenario.turns[1] = vec![changed];
            }
            let report = ScenarioRunner.run(&scenario).unwrap();
            assert_eq!(source(&report, 2), CommandApprovalSource::Missing);
            assert_eq!(report.calls[1].outcome, Outcome::ApprovalDenied);
            assert_eq!(report.calls[1].identity.attempt, None);
        }
    }
}

#[test]
fn reordered_requests_and_non_authority_metadata_reuse_the_key() {
    let mut scenario = fixture(GrantScope::Session, GrantScope::Session);
    let requested = Profile {
        write: vec!["/data".into(), "/extra".into()],
        ..Profile::default()
    };
    scenario.turns[0][0].requested = requested.clone();
    scenario.reviewer[0].requested = requested.clone();
    scenario.reviewer[0].decision = ApprovalDecision::Approve {
        resources: requested,
        resource_scope: GrantScope::Session,
        command_scope: GrantScope::Session,
    };
    scenario.turns[1][0].requested.write = vec!["/extra".into(), "/data".into(), "/data".into()];
    scenario.turns[1][0].reason = "another explanation".into();
    scenario.turns[1][0].fault = Fault::Spawn;
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(source(&report, 2), CommandApprovalSource::Session);
    assert_eq!(report.calls[1].identity.approval, None);
    assert_eq!(report.calls[1].outcome, Outcome::CreateFailed);
}

#[test]
fn cached_command_does_not_fill_a_partial_resource_grant() {
    let mut scenario = fixture(GrantScope::Session, GrantScope::Session);
    for turn in &mut scenario.turns {
        turn[0]
            .command
            .operations
            .push(Operation::Write("/other/a".into(), b"no".to_vec()));
        turn[0].requested.write.push("/other".into());
    }
    scenario.reviewer[0].command = scenario.turns[0][0].command.clone();
    scenario.reviewer[0].requested = scenario.turns[0][0].requested.clone();
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(source(&report, 2), CommandApprovalSource::Session);
    assert!(report.calls[1].identity.approval.is_some());
    assert!(
        report
            .calls
            .iter()
            .all(|c| c.outcome == Outcome::SandboxDenied)
    );
    assert!(!report.final_files.contains_key("/other/a"));
    assert_eq!(report.final_files["/data/a"], b"ok");
}

#[test]
fn new_session_has_no_command_cache_and_forbidden_still_wins() {
    let scenario = fixture(GrantScope::Session, GrantScope::Session);
    let runner = ScenarioRunner;
    let first = runner.run(&scenario).unwrap();
    let mut next = scenario.clone();
    next.initial = first.final_files.clone();
    next.approval_policy = ApprovalPolicy::Never;
    let report = runner.run(&next).unwrap();
    assert_eq!(source(&report, 1), CommandApprovalSource::Missing);
    assert_eq!(report.calls[0].outcome, Outcome::ApprovalDisabled);
    assert_eq!(report.final_files, first.final_files);
    next.policy
        .rules
        .push((next.turns[0][0].command.clone(), PolicyDecision::Forbidden));
    let denied = runner.run(&next).unwrap();
    assert_eq!(denied.calls[0].outcome, Outcome::PolicyDenied);
    assert_eq!(denied.calls[0].identity.attempt, None);
    assert!(matches!(
        first.events.last().unwrap().kind,
        EventKind::SessionEnded {
            expired_commands: 1,
            ..
        }
    ));
}
