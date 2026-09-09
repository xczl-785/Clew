// Historical input fixtures used only to verify configuration migration.
#![allow(dead_code)]
use permission_sandbox_lab::*;

pub fn persistent_save() -> Scenario {
    let operation = Operation::Write("/workspace/a".into(), b"saved".to_vec());
    let call = Call::new(Command::new(vec![operation.clone()]));
    Scenario {
        name: "persistent-save".into(),
        policy: ExecPolicy {
            default: PolicyDecision::Prompt,
            rules: vec![],
        },
        reviewer: vec![ReviewRule {
            command: call.command.clone(),
            requested: Profile::default(),
            decision: ApprovalDecision::ApprovePersistent {
                rules: vec![OperationRule {
                    cwd: call.command.cwd.clone(),
                    operation,
                    decision: PolicyDecision::Allow,
                }],
                resources: Profile::default(),
                resource_scope: GrantScope::Turn,
            },
        }],
        turns: vec![vec![call]],
        ..Scenario::default()
    }
}

pub fn persistent_reload() -> Scenario {
    let mut scenario = persistent_save();
    scenario.name = "persistent-reload".into();
    let mut combined = scenario.turns[0][0].clone();
    combined
        .command
        .operations
        .push(Operation::Write("/workspace/b".into(), b"new".to_vec()));
    scenario.reviewer = vec![ReviewRule {
        command: combined.command.clone(),
        requested: Profile::default(),
        decision: ApprovalDecision::Deny,
    }];
    scenario.turns[0].push(combined);
    scenario
}

pub fn command_session() -> Scenario {
    let mut call = Call::new(Command::new(vec![Operation::Write(
        "/data/a".into(),
        b"saved".to_vec(),
    )]));
    call.requested = Profile::writable("/data");
    call.reason = "approve this command and resources for the session".into();
    let mut changed = call.clone();
    changed.requested.write.push("/other".into());
    changed.reason = "same command with a broader explicit request".into();
    Scenario {
        name: "command-session".into(),
        policy: ExecPolicy {
            default: PolicyDecision::Prompt,
            rules: vec![],
        },
        reviewer: vec![
            ReviewRule {
                command: call.command.clone(),
                requested: call.requested.clone(),
                decision: ApprovalDecision::Approve {
                    resources: call.requested.clone(),
                    resource_scope: GrantScope::Session,
                    command_scope: GrantScope::Session,
                },
            },
            ReviewRule {
                command: changed.command.clone(),
                requested: changed.requested.clone(),
                decision: ApprovalDecision::Deny,
            },
        ],
        turns: vec![vec![call.clone()], vec![call, changed]],
        ..Scenario::default()
    }
}

pub fn session_grants() -> Scenario {
    let mut first = Call::new(Command::new(vec![Operation::Write(
        "/data/a".into(),
        b"first".to_vec(),
    )]));
    first.requested = Profile::writable("/data");
    first.reason = "allow data writes for this runtime session".into();
    Scenario {
        name: "session-grants".into(),
        reviewer: vec![ReviewRule {
            command: first.command.clone(),
            requested: first.requested.clone(),
            decision: ApprovalDecision::ApproveSessionResources(first.requested.clone()),
        }],
        turns: vec![
            vec![first],
            vec![
                Call::new(Command::new(vec![Operation::Write(
                    "/data/b".into(),
                    b"second".to_vec(),
                )])),
                Call::new(Command::new(vec![Operation::Write(
                    "/other/c".into(),
                    b"outside".to_vec(),
                )])),
            ],
        ],
        ..Scenario::default()
    }
}

pub fn turn_grants() -> Scenario {
    let command = Command::new(vec![Operation::Write(
        "/archive/a".into(),
        b"first".to_vec(),
    )]);
    let mut first = Call::new(command.clone());
    first.requested = Profile::writable("/archive");
    first.reason = "write archive for this turn".into();
    let second = Call::new(Command::new(vec![Operation::Write(
        "/archive/b".into(),
        b"second".to_vec(),
    )]));
    Scenario {
        name: "turn-grants".into(),
        reviewer: vec![ReviewRule {
            command,
            requested: first.requested.clone(),
            decision: ApprovalDecision::ApproveTurn(first.requested.clone()),
        }],
        turns: vec![vec![first, second.clone()], vec![second]],
        ..Scenario::default()
    }
}

pub fn partial_failure() -> Scenario {
    let command = Command::new(vec![
        Operation::Append("/workspace/log".into(), b"entry\n".to_vec()),
        Operation::Write("/workspace/data".into(), b"complete".to_vec()),
        Operation::Copy {
            from: "/workspace/data".into(),
            to: "/outside/data".into(),
        },
    ]);
    Scenario {
        name: "partial-failure".into(),
        turns: vec![vec![Call::new(command)]],
        ..Scenario::default()
    }
}

pub fn verified_recovery() -> Scenario {
    let mut scenario = partial_failure();
    scenario.name = "recovery".into();
    let command = scenario.turns[0][0].command.clone();
    let requested = Profile::writable("/outside");
    scenario.recovery.push(RecoveryRule {
        command: command.clone(),
        checks: vec![ArtifactCheck {
            path: "/workspace/data".into(),
            expected: Some(b"complete".to_vec()),
        }],
        requested: requested.clone(),
        reason: "source bytes verified; request permission for unfinished copy".into(),
        fault: Fault::None,
    });
    scenario.reviewer.push(ReviewRule {
        command: Command {
            cwd: command.cwd,
            operations: command.operations[2..].to_vec(),
        },
        requested: requested.clone(),
        decision: ApprovalDecision::ApproveTurn(requested),
    });
    scenario
}

pub fn bad_artifact() -> Scenario {
    let mut scenario = verified_recovery();
    scenario.name = "recovery-bad-artifact".into();
    // A caller's independently supplied integrity contract does not match the produced bytes.
    scenario.recovery[0].checks[0].expected = Some(b"expected complete version".to_vec());
    scenario
}

pub fn disk_full() -> Scenario {
    let mut scenario = verified_recovery();
    scenario.name = "recovery-disk-full".into();
    scenario.profile.write.push("/outside".into());
    scenario.turns[0][0].fault = Fault::PartialWrite {
        operation: 2,
        bytes: 3,
    };
    scenario
}
