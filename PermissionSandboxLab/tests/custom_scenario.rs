//! Regression coverage for independent inputs and policy variations.
use permission_sandbox_lab::*;

#[test]
fn custom_copy_configuration_matrix() {
    let source = "/custom-input/message";
    let target = "/custom-output/copied";
    let bytes = b"custom payload".to_vec();
    let command = Command::new(vec![Operation::Copy {
        from: source.into(),
        to: target.into(),
    }]);
    let base = Scenario {
        initial: Files::from([(source.into(), bytes.clone())]),
        profile: Profile {
            read: vec!["/custom-input".into()],
            write: vec!["/custom-output".into()],
            network: false,
        },
        turns: vec![vec![Call::new(command.clone())]],
        ..Scenario::default()
    };

    let mut blocked = base.clone();
    blocked.profile.write.clear();

    let mut approved = blocked.clone();
    approved.policy.default = PolicyDecision::Prompt;
    approved.turns[0][0].requested = Profile::writable("/custom-output");
    approved.turns[0][0].reason = "copy into the selected output directory".into();
    approved.reviewer.push(ReviewRule {
        command: command.clone(),
        requested: Profile::writable("/custom-output"),
        decision: ApprovalDecision::Approve {
            resources: Profile::writable("/custom-output"),
            resource_scope: GrantScope::Session,
            command_scope: GrantScope::Turn,
        },
    });

    let mut missing_reply = approved.clone();
    missing_reply.reviewer.clear();
    let mut never = approved.clone();
    never.approval_policy = ApprovalPolicy::Never;
    let mut forbidden = approved.clone();
    forbidden
        .policy
        .rules
        .push((command, PolicyDecision::Forbidden));

    for (label, mut scenario, expected) in [
        ("profile allows copy", base, Outcome::Success),
        (
            "no write permission, no request",
            blocked,
            Outcome::SandboxDenied,
        ),
        ("explicit request and approval", approved, Outcome::Success),
        (
            "explicit request, missing reply",
            missing_reply,
            Outcome::ReviewerMissing,
        ),
        ("approval policy Never", never, Outcome::ApprovalDisabled),
        ("exec policy Forbidden", forbidden, Outcome::PolicyDenied),
    ] {
        scenario.name = label.into();
        // Expected outcomes live here, outside Scenario and the runtime.
        let report = ScenarioRunner.run(&scenario).expect("valid scenario");
        let call = &report.calls[0];
        assert_eq!(call.outcome, expected);
        assert_eq!(report.final_files[source], bytes);
        if expected == Outcome::Success {
            assert_eq!(report.final_files[target], bytes);
        } else {
            assert!(!report.final_files.contains_key(target));
        }
        if matches!(
            expected,
            Outcome::ReviewerMissing | Outcome::ApprovalDisabled | Outcome::PolicyDenied
        ) {
            assert!(call.identity.attempt.is_none());
        }
        println!(
            "{label}: {:?}; approval={:?}; attempt={:?}",
            call.outcome, call.identity.approval, call.identity.attempt
        );
        // For the complete causal chain: println!("{}", report.trace());
    }
}
