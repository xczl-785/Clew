#[path = "support/scenarios.rs"]
mod scenarios;
use permission_sandbox_lab::*;

fn write(path: &str) -> Command {
    Command::new(vec![Operation::Write(path.into(), b"hello".to_vec())])
}
fn run(call: Call) -> RunReport {
    ScenarioRunner
        .run(&Scenario {
            turns: vec![vec![call]],
            ..Scenario::default()
        })
        .unwrap()
}
fn approvals(report: &RunReport) -> usize {
    report
        .events
        .iter()
        .filter(|e| e.kind == EventKind::ApprovalRequested)
        .count()
}
fn approve(call: &Call, grant: Profile) -> ReviewRule {
    ReviewRule {
        command: call.command.clone(),
        requested: call.requested.clone(),
        decision: ApprovalDecision::ApproveTurn(grant),
    }
}

#[test]
fn default_write_has_ordered_events_and_real_virtual_mutation() {
    let report = run(Call::new(write("/workspace/a")));
    assert_eq!(report.calls[0].outcome, Outcome::Success);
    assert_eq!(report.final_files["/workspace/a"], b"hello");
    assert_eq!(approvals(&report), 0);
    let kinds: Vec<_> = report.events.iter().map(|e| &e.kind).collect();
    assert!(matches!(
        kinds.as_slice(),
        [
            EventKind::SessionStarted,
            EventKind::TurnStarted,
            EventKind::CallReceived { .. },
            EventKind::PolicyEvaluated(PolicyDecision::Allow),
            EventKind::ResourceAuthority { .. },
            EventKind::CommandAuthorizationChecked { .. },
            EventKind::AuthorizationChecked { .. },
            EventKind::EffectivePermissions(_),
            EventKind::AttemptStarted,
            EventKind::SimulatedProcessSpawned,
            EventKind::OperationCompleted { .. },
            EventKind::ResultReturned(Outcome::Success),
            EventKind::TurnEnded { .. },
            EventKind::SessionEnded { .. }
        ]
    ));
    for (index, event) in report.events.iter().enumerate() {
        assert_eq!(event.sequence, index + 1);
    }
    let snapshot = report.clone();
    assert!(report.trace().contains("SIMULATION"));
    assert_eq!(report, snapshot);
}

#[test]
fn resource_grant_reused_by_different_call_then_expires_without_rollback() {
    let scenario = scenarios::turn_grants();
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(
        report
            .calls
            .iter()
            .map(|c| c.outcome.clone())
            .collect::<Vec<_>>(),
        vec![Outcome::Success, Outcome::Success, Outcome::SandboxDenied]
    );
    assert_eq!(approvals(&report), 1);
    assert_eq!(report.calls[2].before, report.calls[2].after);
    assert_eq!(report.final_files["/archive/b"], b"second");
    assert!(!scenario.profile.can_write("/archive/b"));
    assert_ne!(report.calls[0].identity.call, report.calls[1].identity.call);
    assert_ne!(
        report.calls[0].identity.attempt,
        report.calls[1].identity.attempt
    );
    assert!(report.events.iter().any(|e| matches!(&e.kind, EventKind::TurnEnded { expired_resources, .. } if expired_resources.can_write("/archive/b"))));
}

#[test]
fn explicit_request_prompts_again_in_new_turn() {
    let mut call = Call::new(write("/archive/a"));
    call.requested = Profile::writable("/archive");
    let scenario = Scenario {
        reviewer: vec![approve(&call, call.requested.clone())],
        turns: vec![vec![call.clone(), call.clone()], vec![call]],
        ..Scenario::default()
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(approvals(&report), 2);
    assert!(report.calls.iter().all(|c| c.outcome == Outcome::Success));
    let approval_index = report
        .events
        .iter()
        .position(|e| e.kind == EventKind::ApprovalRequested)
        .unwrap();
    let spawn_index = report
        .events
        .iter()
        .position(|e| e.kind == EventKind::SimulatedProcessSpawned)
        .unwrap();
    assert!(approval_index < spawn_index);
    assert!(report.events[approval_index].identity.attempt.is_none());
}

#[test]
fn forbidden_with_permission_request_never_asks_or_starts() {
    let mut call = Call::new(write("/outside/a"));
    call.requested = Profile::writable("/outside");
    let scenario = Scenario {
        policy: ExecPolicy {
            default: PolicyDecision::Allow,
            rules: vec![
                (call.command.clone(), PolicyDecision::Allow),
                (call.command.clone(), PolicyDecision::Forbidden),
            ],
        },
        reviewer: vec![approve(&call, call.requested.clone())],
        turns: vec![vec![call]],
        ..Scenario::default()
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::PolicyDenied);
    assert_eq!(approvals(&report), 0);
    assert!(report.calls[0].identity.attempt.is_none());
    assert!(report.calls[0].identity.simulated_process.is_none());
    assert!(report.final_files.is_empty());
}

#[test]
fn already_granted_resources_do_not_override_forbidden_command() {
    let mut scenario = scenarios::turn_grants();
    scenario.policy.rules.push((
        scenario.turns[0][1].command.clone(),
        PolicyDecision::Forbidden,
    ));
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::Success);
    assert_eq!(report.calls[1].outcome, Outcome::PolicyDenied);
    assert!(report.calls[1].identity.attempt.is_none());
    assert_eq!(approvals(&report), 1);
}

#[test]
fn never_denial_and_missing_reviewer_are_distinct_and_pre_execution() {
    let mut call = Call::new(write("/outside/a"));
    call.requested = Profile::writable("/outside");
    for (policy, rules, expected, count) in [
        (ApprovalPolicy::Never, vec![], Outcome::ApprovalDisabled, 0),
        (
            ApprovalPolicy::OnRequest,
            vec![],
            Outcome::ReviewerMissing,
            1,
        ),
        (
            ApprovalPolicy::OnRequest,
            vec![ReviewRule {
                command: call.command.clone(),
                requested: call.requested.clone(),
                decision: ApprovalDecision::Deny,
            }],
            Outcome::ApprovalDenied,
            1,
        ),
    ] {
        let scenario = Scenario {
            approval_policy: policy,
            reviewer: rules,
            turns: vec![vec![call.clone()]],
            ..Scenario::default()
        };
        let report = ScenarioRunner.run(&scenario).unwrap();
        assert_eq!(report.calls[0].outcome, expected);
        assert_eq!(approvals(&report), count);
        assert!(report.calls[0].identity.attempt.is_none());
        assert!(report.final_files.is_empty());
    }
}

#[test]
fn scope_is_not_a_string_prefix_and_reviewer_cannot_expand_request() {
    let mut call = Call::new(write("/archive-other/a"));
    call.requested = Profile::writable("/archive");
    for (grant, outcome) in [
        (Profile::writable("/archive"), Outcome::SandboxDenied),
        (Profile::writable("/"), Outcome::InvalidGrant),
    ] {
        let scenario = Scenario {
            reviewer: vec![approve(&call, grant)],
            turns: vec![vec![call.clone()]],
            ..Scenario::default()
        };
        let report = ScenarioRunner.run(&scenario).unwrap();
        assert_eq!(report.calls[0].outcome, outcome);
        assert!(report.final_files.is_empty());
    }
}

#[test]
fn partial_resource_grant_is_enforced_per_operation() {
    let mut call = Call::new(Command::new(vec![
        Operation::Write("/archive/a".into(), b"ok".to_vec()),
        Operation::Write("/other/b".into(), b"no".to_vec()),
    ]));
    call.requested = Profile::writable("/archive").merged(&Profile::writable("/other"));
    let scenario = Scenario {
        reviewer: vec![approve(&call, Profile::writable("/archive"))],
        turns: vec![vec![call]],
        ..Scenario::default()
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(report.final_files["/archive/a"], b"ok");
    assert!(!report.final_files.contains_key("/other/b"));
}

#[test]
fn prompt_command_reuse_requires_full_command_and_cwd() {
    let call = Call::new(write("/workspace/a"));
    let mut changed = call.clone();
    changed.command.cwd = "/elsewhere".into();
    let mut changed_action = call.clone();
    changed_action.command.operations = vec![Operation::Write(
        "/workspace/a".into(),
        b"different".to_vec(),
    )];
    let scenario = Scenario {
        policy: ExecPolicy {
            default: PolicyDecision::Prompt,
            rules: vec![],
        },
        reviewer: vec![approve(&call, Profile::default())],
        turns: vec![
            vec![call.clone(), call.clone(), changed, changed_action],
            vec![call],
        ],
        ..Scenario::default()
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(approvals(&report), 4);
    assert_eq!(report.calls[1].outcome, Outcome::Success);
    assert_eq!(report.calls[2].outcome, Outcome::ReviewerMissing);
    assert_eq!(report.calls[3].outcome, Outcome::ReviewerMissing);
    assert_eq!(report.calls[4].outcome, Outcome::Success);
}

#[test]
fn partial_failure_keeps_prior_writes_and_does_not_retry() {
    let report = ScenarioRunner.run(&scenarios::partial_failure()).unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(report.final_files["/workspace/log"], b"entry\n");
    assert_eq!(report.final_files["/workspace/data"], b"complete");
    assert!(!report.final_files.contains_key("/outside/data"));
    assert_eq!(
        report
            .events
            .iter()
            .filter(|e| e.kind == EventKind::AttemptStarted)
            .count(),
        1
    );
    assert!(report.events.iter().any(|e| matches!(
        e.kind,
        EventKind::OperationFailed {
            index: 2,
            outcome: Outcome::SandboxDenied,
            ..
        }
    )));
}

#[test]
fn disk_full_retains_partial_target_without_more_approval() {
    let mut call = Call::new(write("/archive/a"));
    call.requested = Profile::writable("/archive");
    call.fault = Fault::PartialWrite {
        operation: 0,
        bytes: 2,
    };
    let scenario = Scenario {
        reviewer: vec![approve(&call, call.requested.clone())],
        turns: vec![vec![call]],
        ..Scenario::default()
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::ExecutionFailed);
    assert_eq!(report.final_files["/archive/a"], b"he");
    assert_eq!(approvals(&report), 1);
}

#[test]
fn creation_failure_has_attempt_but_no_simulated_process() {
    let mut call = Call::new(write("/workspace/a"));
    call.fault = Fault::Spawn;
    let report = run(call);
    assert_eq!(report.calls[0].outcome, Outcome::CreateFailed);
    assert!(report.calls[0].identity.attempt.is_some());
    assert!(report.calls[0].identity.simulated_process.is_none());
    assert!(report.final_files.is_empty());
}

#[test]
fn invalid_paths_rejected_before_approval_and_missing_file_is_not_sandbox_failure() {
    for path in [
        "relative",
        "/workspace/../outside/a",
        "/workspace//a",
        "/workspace/./a",
        "/workspace\\a",
    ] {
        let report = run(Call::new(write(path)));
        assert_eq!(report.calls[0].outcome, Outcome::InvalidInput);
        assert_eq!(approvals(&report), 0);
        assert!(report.calls[0].identity.attempt.is_none());
    }
    let report = run(Call::new(Command::new(vec![Operation::Read(
        "/workspace/missing".into(),
    )])));
    assert_eq!(report.calls[0].outcome, Outcome::ExecutionFailed);
}

#[test]
fn read_only_and_network_capabilities_are_independent() {
    let read = Call::new(Command::new(vec![Operation::Read("/data/a".into())]));
    let mut network = Call::new(Command::new(vec![Operation::Network(
        "example.test".into(),
    )]));
    network.requested.network = true;
    let scenario = Scenario {
        profile: Profile {
            read: vec!["/data".into()],
            ..Profile::default()
        },
        initial: Files::from([("/data/a".into(), b"input".to_vec())]),
        reviewer: vec![approve(&network, network.requested.clone())],
        turns: vec![vec![read, Call::new(write("/data/a")), network]],
        ..Scenario::default()
    };
    let report = ScenarioRunner.run(&scenario).unwrap();
    assert_eq!(
        report
            .calls
            .iter()
            .map(|c| c.outcome.clone())
            .collect::<Vec<_>>(),
        vec![Outcome::Success, Outcome::SandboxDenied, Outcome::Success]
    );
    assert_eq!(report.final_files["/data/a"], b"input");
}

#[test]
fn scenario_names_do_not_control_results_and_runs_are_deterministic() {
    let mut scenario = scenarios::turn_grants();
    let first = ScenarioRunner.run(&scenario).unwrap();
    scenario.name = "arbitrary-name-not-a-runtime-switch".into();
    assert_eq!(first, ScenarioRunner.run(&scenario).unwrap());
}
