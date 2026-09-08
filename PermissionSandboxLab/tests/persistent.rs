use permission_sandbox_lab::rule_store::*;
use permission_sandbox_lab::*;

fn operation(path: &str) -> Operation {
    Operation::Write(path.into(), b"saved".to_vec())
}

fn fixture() -> Scenario {
    let call = Call::new(Command::new(vec![operation("/workspace/a")]));
    let rule = OperationRule {
        cwd: call.command.cwd.clone(),
        operation: call.command.operations[0].clone(),
        decision: PolicyDecision::Allow,
    };
    Scenario {
        policy: ExecPolicy {
            default: PolicyDecision::Prompt,
            rules: vec![],
        },
        reviewer: vec![ReviewRule {
            command: call.command.clone(),
            requested: Profile::default(),
            decision: ApprovalDecision::ApprovePersistent {
                rules: vec![rule],
                resources: Profile::default(),
                resource_scope: GrantScope::Turn,
            },
        }],
        turns: vec![vec![call]],
        ..Scenario::default()
    }
}

#[test]
fn approved_rule_survives_a_new_session_without_session_cache() {
    let mut store = MemoryRuleStore::default();
    let mut scenario = fixture();
    let first = ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    assert_eq!(first.calls[0].outcome, Outcome::Success);
    scenario.reviewer.clear();
    let next = ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    assert_eq!(next.calls[0].outcome, Outcome::Success);
    assert_eq!(next.calls[0].identity.approval, None);
}

#[test]
fn composed_request_checks_unmatched_operation_before_any_execution() {
    let mut store = MemoryRuleStore::default();
    let mut scenario = fixture();
    ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    scenario.turns[0][0]
        .command
        .operations
        .push(operation("/workspace/b"));
    scenario.reviewer = vec![ReviewRule {
        command: scenario.turns[0][0].command.clone(),
        requested: Profile::default(),
        decision: ApprovalDecision::Deny,
    }];
    let report = ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    assert_eq!(report.calls[0].outcome, Outcome::ApprovalDenied);
    assert_eq!(report.calls[0].identity.attempt, None);
    assert!(report.final_files.is_empty());
    let decisions: Vec<_> = report
        .events
        .iter()
        .filter_map(|e| match e.kind {
            EventKind::OperationPolicyChecked { decision, .. } => Some(decision),
            _ => None,
        })
        .collect();
    assert_eq!(
        decisions,
        vec![PolicyDecision::Allow, PolicyDecision::Prompt]
    );
    store.0.push(OperationRule {
        cwd: "/workspace".into(),
        operation: operation("/workspace/b"),
        decision: PolicyDecision::Allow,
    });
    let allowed = ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    assert_eq!(allowed.calls[0].outcome, Outcome::Success);
    assert_eq!(allowed.calls[0].identity.approval, None);
}

#[test]
fn strictest_rule_wins_and_cwd_and_operation_contents_must_match() {
    let mut scenario = fixture();
    let mut store = MemoryRuleStore::default();
    ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    for modified in [
        Command {
            cwd: "/elsewhere".into(),
            operations: vec![operation("/workspace/a")],
        },
        Command::new(vec![Operation::Write(
            "/workspace/a".into(),
            b"different".to_vec(),
        )]),
    ] {
        let mut changed = scenario.clone();
        changed.turns[0][0].command = modified;
        changed.approval_policy = ApprovalPolicy::Never;
        assert_eq!(
            ScenarioRunner
                .run_with_rule_store(&changed, &mut store)
                .unwrap()
                .calls[0]
                .outcome,
            Outcome::ApprovalDisabled
        );
    }
    scenario.policy.rules.push((
        scenario.turns[0][0].command.clone(),
        PolicyDecision::Forbidden,
    ));
    assert_eq!(
        ScenarioRunner
            .run_with_rule_store(&scenario, &mut store)
            .unwrap()
            .calls[0]
            .outcome,
        Outcome::PolicyDenied
    );
    scenario.policy.rules.clear();
    let mut forbidden = store.0[0].clone();
    forbidden.decision = PolicyDecision::Forbidden;
    store.0.push(forbidden);
    assert_eq!(
        ScenarioRunner
            .run_with_rule_store(&scenario, &mut store)
            .unwrap()
            .calls[0]
            .outcome,
        Outcome::PolicyDenied
    );
}

struct FailingStore;
impl RuleStore for FailingStore {
    fn load(&self) -> Result<Vec<OperationRule>, String> {
        Ok(vec![])
    }
    fn save(&mut self, _: &[OperationRule]) -> Result<(), String> {
        Err("injected storage failure".into())
    }
}

#[test]
fn failed_save_does_not_activate_rule_grants_or_execution() {
    let mut scenario = fixture();
    let repeated = scenario.turns[0][0].clone();
    scenario.turns[0].push(repeated);
    let report = ScenarioRunner
        .run_with_rule_store(&scenario, &mut FailingStore)
        .unwrap();
    assert!(
        report
            .calls
            .iter()
            .all(|c| c.outcome == Outcome::RuleSaveFailed && c.identity.attempt.is_none())
    );
    assert!(!report.events.iter().any(|e| matches!(
        e.kind,
        EventKind::PersistentRulesSaved(_)
            | EventKind::GrantStored(_)
            | EventKind::CommandApprovalStored { .. }
    )));
    assert!(report.final_files.is_empty());
}

#[test]
fn approval_cannot_persist_unrelated_operations_or_empty_rules() {
    for rules in [
        vec![],
        vec![OperationRule {
            cwd: "/workspace".into(),
            operation: operation("/workspace/other"),
            decision: PolicyDecision::Allow,
        }],
    ] {
        let mut scenario = fixture();
        scenario.reviewer[0].decision = ApprovalDecision::ApprovePersistent {
            rules,
            resources: Profile::default(),
            resource_scope: GrantScope::Turn,
        };
        let mut store = MemoryRuleStore::default();
        let report = ScenarioRunner
            .run_with_rule_store(&scenario, &mut store)
            .unwrap();
        assert_eq!(report.calls[0].outcome, Outcome::InvalidGrant);
        assert!(store.0.is_empty());
    }
}

fn temporary_store() -> FileRuleStore {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    FileRuleStore(std::env::temp_dir().join(format!(
        "permission-lab-rules-{}-{}.txt",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    )))
}

#[test]
fn disk_reload_preserves_rules_but_not_resource_authority() {
    let mut store = temporary_store();
    let path = store.0.clone();
    let mut scenario = fixture();
    let call = &mut scenario.turns[0][0];
    call.command.operations = vec![operation("/data/a")];
    call.requested = Profile::writable("/data");
    scenario.reviewer[0] = ReviewRule {
        command: call.command.clone(),
        requested: call.requested.clone(),
        decision: ApprovalDecision::ApprovePersistent {
            rules: vec![OperationRule {
                cwd: call.command.cwd.clone(),
                operation: call.command.operations[0].clone(),
                decision: PolicyDecision::Allow,
            }],
            resources: call.requested.clone(),
            resource_scope: GrantScope::Session,
        },
    };
    let first = ScenarioRunner
        .run_with_rule_store(&scenario, &mut store)
        .unwrap();
    assert_eq!(first.calls[0].outcome, Outcome::Success);
    drop(store);
    let mut reloaded = FileRuleStore(path.clone());
    scenario.initial = first.final_files.clone();
    scenario.turns[0][0].requested = Profile::default();
    scenario.reviewer.clear();
    let next = ScenarioRunner
        .run_with_rule_store(&scenario, &mut reloaded)
        .unwrap();
    assert_eq!(next.calls[0].outcome, Outcome::SandboxDenied);
    assert_eq!(next.calls[0].identity.approval, None);
    assert_eq!(next.final_files, first.final_files);
    std::fs::remove_file(path).unwrap();
}

#[test]
fn file_codec_roundtrips_operations_and_rejects_corruption() {
    let mut store = temporary_store();
    let operations = vec![
        Operation::Read("/a".into()),
        Operation::Write("/a".into(), vec![0, 255, 9, 10]),
        Operation::Append("/a".into(), vec![]),
        Operation::Copy {
            from: "/a".into(),
            to: "/b".into(),
        },
        Operation::Network("host\tname".into()),
    ];
    let rules: Vec<_> = operations
        .into_iter()
        .map(|operation| OperationRule {
            cwd: "/workspace".into(),
            operation,
            decision: PolicyDecision::Prompt,
        })
        .collect();
    store.save(&rules).unwrap();
    assert_eq!(store.load().unwrap(), rules);
    store.save(&rules[..1]).unwrap();
    assert_eq!(store.load().unwrap(), rules[..1]);
    for corrupt in [
        "",
        "unknown-v2\n",
        "permission-lab-rules-v1\nallow\tzz\tread\t2f61\n",
        "permission-lab-rules-v1\nallow\t2f\texec\t2f61\n",
    ] {
        std::fs::write(&store.0, corrupt).unwrap();
        assert!(
            ScenarioRunner
                .run_with_rule_store(&fixture(), &mut store)
                .is_err()
        );
    }
    std::fs::remove_file(store.0).unwrap();
}
