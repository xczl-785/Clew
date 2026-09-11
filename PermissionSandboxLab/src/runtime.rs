use crate::model::*;
use crate::recovery;

#[derive(Default)]
struct TurnContext {
    resources: Profile,
    commands: Vec<CommandApprovalKey>,
}

struct SessionContext<'a> {
    resources: Profile,
    commands: Vec<CommandApprovalKey>,
    turn: TurnContext,
    rules: Vec<OperationRule>,
    store: &'a mut dyn crate::rule_store::RuleStore,
}

impl SessionContext<'_> {
    fn effective(&self, base: &Profile) -> Profile {
        base.merged(&self.resources).merged(&self.turn.resources)
    }
}

/// A passive event sink. All decisions remain in the runtime and executor.
#[derive(Default)]
struct TraceCollector(Vec<Event>);

impl TraceCollector {
    fn record(&mut self, id: &Identity, kind: EventKind) {
        self.0.push(Event {
            sequence: self.0.len() + 1,
            identity: id.clone(),
            kind,
        });
    }
}

#[derive(Default)]
pub struct ScenarioRunner;

#[derive(Default)]
struct Counters {
    call: usize,
    approval: usize,
    attempt: usize,
    process: usize,
}

impl ScenarioRunner {
    pub fn run(&self, scenario: &Scenario) -> Result<RunReport, String> {
        self.run_with_rule_store(scenario, &mut crate::rule_store::MemoryRuleStore::default())
    }

    pub fn run_with_rule_store(
        &self,
        scenario: &Scenario,
        store: &mut dyn crate::rule_store::RuleStore,
    ) -> Result<RunReport, String> {
        let rules = store.load()?;
        if rules.iter().any(|r| !r.valid()) {
            return Err("invalid stored operation rule".into());
        }
        if !scenario.profile.valid()
            || scenario.initial.keys().any(|p| !valid_path(p))
            || scenario.policy.rules.iter().any(|(c, _)| !c.valid())
        {
            return Err("invalid initial virtual paths or policy command".into());
        }
        for (index, rule) in scenario.recovery.iter().enumerate() {
            if !rule.command.valid()
                || !rule.requested.valid()
                || rule.checks.is_empty()
                || rule.checks.iter().any(|c| !valid_path(&c.path))
                || scenario.recovery[..index]
                    .iter()
                    .any(|r| r.command == rule.command)
            {
                return Err(
                    "invalid or ambiguous recovery rule; provide explicit artifact checks".into(),
                );
            }
        }
        if !scenario.denied.valid() {
            return Err("invalid resource denial path".into());
        }
        let mut files = scenario.initial.clone();
        let mut trace = TraceCollector::default();
        let mut reports = Vec::new();
        let mut counters = Counters::default();
        let mut session = SessionContext {
            resources: Profile::default(),
            commands: vec![],
            turn: TurnContext::default(),
            rules,
            store,
        };
        let session_id = Identity {
            session: 1,
            ..Identity::default()
        };
        trace.record(&session_id, EventKind::SessionStarted);
        if !session.rules.is_empty() {
            trace.record(
                &session_id,
                EventKind::PersistentRulesLoaded(session.rules.clone()),
            );
        }
        for (turn_index, calls) in scenario.turns.iter().enumerate() {
            let turn_id = Identity {
                session: 1,
                turn: turn_index + 1,
                ..Identity::default()
            };
            session.turn = TurnContext::default();
            trace.record(&turn_id, EventKind::TurnStarted);
            for call in calls {
                let report = run_call(
                    scenario,
                    call,
                    &mut session,
                    turn_id.clone(),
                    &mut files,
                    &mut trace,
                    &mut counters,
                );
                if let Some(rule) = scenario
                    .recovery
                    .iter()
                    .find(|r| r.command == call.command && call.internal_retry.is_none())
                {
                    let evaluation = recovery::evaluate(
                        rule,
                        &report,
                        &session.effective(&scenario.profile),
                        &files,
                        &scenario.denied,
                    );
                    for (path, state) in evaluation.checks {
                        trace.record(&report.identity, EventKind::ArtifactChecked { path, state });
                    }
                    match evaluation.continuation {
                        Err(reason) => {
                            trace.record(&report.identity, EventKind::RecoveryStopped(reason))
                        }
                        Ok(next) => {
                            trace.record(
                                &report.identity,
                                EventKind::RecoverySubmitted {
                                    next_call: counters.call + 1,
                                    resume_at_operation: report
                                        .failed_operation
                                        .expect("recovery requires failed operation"),
                                },
                            );
                            let id = Identity {
                                recovery_of: report.identity.call,
                                ..turn_id.clone()
                            };
                            let retry = run_call(
                                scenario,
                                &next,
                                &mut session,
                                id,
                                &mut files,
                                &mut trace,
                                &mut counters,
                            );
                            trace.record(
                                &report.identity,
                                EventKind::RecoveryFinished {
                                    recovery_call: retry.identity.call.expect("call allocated"),
                                    outcome: retry.outcome.clone(),
                                    limit_reached: retry.outcome != Outcome::Success,
                                },
                            );
                            reports.push(report);
                            reports.push(retry);
                            // No recursive dispatch of recovery rules: one continuation per scheduled call.
                            continue;
                        }
                    }
                }
                reports.push(report);
            }
            trace.record(
                &turn_id,
                EventKind::TurnEnded {
                    expired_resources: session.turn.resources.clone(),
                    expired_commands: session.turn.commands.len(),
                },
            );
        }
        trace.record(
            &session_id,
            EventKind::SessionEnded {
                expired_resources: session.resources,
                expired_commands: session.commands.len(),
            },
        );
        Ok(RunReport {
            events: trace.0,
            calls: reports,
            initial: scenario.initial.clone(),
            final_files: files,
        })
    }
}

fn run_call(
    scenario: &Scenario,
    call: &Call,
    turn: &mut SessionContext,
    mut id: Identity,
    files: &mut Files,
    trace: &mut TraceCollector,
    counters: &mut Counters,
) -> CallReport {
    counters.call += 1;
    id.call = Some(counters.call);
    let before = files.clone();
    trace.record(
        &id,
        EventKind::CallReceived {
            command: call.command.clone(),
            requested: call.requested.clone(),
            reason: call.reason.clone(),
        },
    );
    let mut current = call.clone();
    let mut attempts = Vec::new();
    let mut retrying = false;
    let (outcome, failed_operation) = loop {
        let admitted = admit(
            scenario,
            &current,
            turn,
            &mut id,
            trace,
            &mut counters.approval,
            retrying,
        );
        let effective = match admitted {
            Err(outcome) => break (outcome, None),
            Ok(effective) => effective,
        };
        trace.record(&id, EventKind::EffectivePermissions(effective.clone()));
        counters.attempt += 1;
        id.attempt = Some(counters.attempt);
        trace.record(&id, EventKind::AttemptStarted);
        let attempt_before = files.clone();
        let (outcome, failed_operation) = if current.fault == Fault::Spawn {
            (Outcome::CreateFailed, None)
        } else {
            counters.process += 1;
            id.simulated_process = Some(counters.process);
            trace.record(&id, EventKind::SimulatedProcessSpawned);
            execute(&current, &effective, files, &id, trace)
        };
        attempts.push(AttemptReport {
            identity: id.clone(),
            mode: if scenario.profile.covers(&effective) {
                ExecutionMode::DefaultRestricted
            } else {
                ExecutionMode::GrantedRestricted
            },
            effective,
            outcome: outcome.clone(),
            failed_operation,
            before: attempt_before,
            after: files.clone(),
        });
        let Some(retry) = &call.internal_retry else {
            break (outcome, failed_operation);
        };
        let stop = if retrying {
            Some("internal retry limit reached")
        } else if outcome != Outcome::SandboxDenied {
            Some("only resource denial can trigger internal retry")
        } else if call.command.operations
            [..failed_operation.expect("resource denial has operation")]
            .iter()
            .any(|op| !matches!(op, Operation::Read(_)))
        {
            Some("completed side-effecting operations prevent whole-command replay")
        } else if scenario.approval_policy == ApprovalPolicy::Never {
            Some("approval policy forbids internal retry approval")
        } else {
            None
        };
        if let Some(reason) = stop {
            if outcome != Outcome::Success {
                trace.record(&id, EventKind::InternalRetryStopped(reason.into()));
            }
            break (outcome, failed_operation);
        }
        // End the old attempt before asking for authority for a new one.
        id.attempt = None;
        id.simulated_process = None;
        id.approval = None;
        current.requested = retry.requested.clone();
        current.reason = retry.reason.clone();
        current.fault = retry.fault.clone();
        current.internal_retry = None;
        trace.record(
            &id,
            EventKind::InternalRetryRequested {
                requested: current.requested.clone(),
                reason: current.reason.clone(),
            },
        );
        retrying = true;
    };
    trace.record(&id, EventKind::ResultReturned(outcome.clone()));
    CallReport {
        attempts,
        identity: id,
        outcome,
        failed_operation,
        before,
        after: files.clone(),
    }
}

fn valid_fault(call: &Call) -> bool {
    match call.fault {
        Fault::None | Fault::Spawn => true,
        Fault::BeforeOperation(i) | Fault::LostResult(i) => i < call.command.operations.len(),
        Fault::PartialWrite { operation, .. } => matches!(
            call.command.operations.get(operation),
            Some(Operation::Write(..) | Operation::Append(..) | Operation::Copy { .. })
        ),
    }
}

fn admit(
    scenario: &Scenario,
    call: &Call,
    turn: &mut SessionContext,
    id: &mut Identity,
    trace: &mut TraceCollector,
    next_approval: &mut usize,
    force_approval: bool,
) -> Result<Profile, Outcome> {
    if !call.command.valid() || !call.requested.valid() || !valid_fault(call) {
        return Err(Outcome::InvalidInput);
    }
    if let Some(retry) = &call.internal_retry {
        let mut proposed = Call::new(call.command.clone());
        proposed.fault = retry.fault.clone();
        if !retry.requested.valid()
            || retry.requested == Profile::default()
            || retry.reason.trim().is_empty()
            || !valid_fault(&proposed)
        {
            return Err(Outcome::InvalidInput);
        }
    }
    let policy = if turn.rules.is_empty() {
        scenario.policy.evaluate(&call.command)
    } else {
        let explicit = scenario
            .policy
            .rules
            .iter()
            .filter(|(command, _)| command == &call.command)
            .map(|(_, decision)| *decision)
            .max();
        let mut combined = PolicyDecision::Allow;
        for (index, operation) in call.command.operations.iter().enumerate() {
            let matched: Vec<_> = turn
                .rules
                .iter()
                .filter(|r| r.cwd == call.command.cwd && r.operation == *operation)
                .cloned()
                .collect();
            let rule_decision = matched.iter().map(|r| r.decision).max();
            let decision = match (explicit, rule_decision) {
                (Some(a), Some(b)) => a.max(b),
                (Some(a), None) | (None, Some(a)) => a,
                (None, None) => scenario.policy.default,
            };
            trace.record(
                id,
                EventKind::OperationPolicyChecked {
                    index,
                    matched,
                    decision,
                },
            );
            combined = combined.max(decision);
        }
        combined
    };
    trace.record(id, EventKind::PolicyEvaluated(policy));
    if policy == PolicyDecision::Forbidden {
        return Err(Outcome::PolicyDenied);
    }
    if let Some(index) = call
        .command
        .operations
        .iter()
        .position(|op| scenario.denied.blocks(op))
    {
        trace.record(id, EventKind::ResourceForbidden { index });
        return Err(Outcome::ResourceForbidden);
    }
    let effective = turn.effective(&scenario.profile);
    trace.record(
        id,
        EventKind::ResourceAuthority {
            default: scenario.profile.clone(),
            session: turn.resources.clone(),
            turn: turn.turn.resources.clone(),
        },
    );
    let key = CommandApprovalKey::for_call(call);
    let source = if policy == PolicyDecision::Allow {
        CommandApprovalSource::Policy
    } else if turn.turn.commands.contains(&key) {
        CommandApprovalSource::Turn
    } else if turn.commands.contains(&key) {
        CommandApprovalSource::Session
    } else {
        CommandApprovalSource::Missing
    };
    let command_covered = source != CommandApprovalSource::Missing;
    trace.record(
        id,
        EventKind::CommandAuthorizationChecked {
            key: key.clone(),
            source,
        },
    );
    let resources_covered = effective.covers(&call.requested);
    trace.record(
        id,
        EventKind::AuthorizationChecked {
            command_covered,
            resources_covered,
        },
    );
    if command_covered && resources_covered && !force_approval {
        return Ok(effective);
    }
    if scenario.approval_policy == ApprovalPolicy::Never {
        return Err(Outcome::ApprovalDisabled);
    }
    *next_approval += 1;
    id.approval = Some(*next_approval);
    trace.record(id, EventKind::ApprovalRequested);
    let reply = scenario
        .reviewer
        .iter()
        .find(|r| {
            r.command == call.command && Profile::default().merged(&r.requested) == key.requested
        })
        .ok_or(Outcome::ReviewerMissing)?;
    trace.record(id, EventKind::ApprovalDecided(reply.decision.clone()));
    match reply.decision.grant() {
        None => Err(Outcome::ApprovalDenied),
        Some((grant, resource_scope, command_scope)) => {
            if !grant.valid() || !call.requested.covers(grant) {
                return Err(Outcome::InvalidGrant);
            }
            if let ApprovalDecision::ApprovePersistent { rules, .. } = &reply.decision {
                if rules.is_empty()
                    || rules.iter().any(|rule| {
                        !rule.valid()
                            || rule.decision != PolicyDecision::Allow
                            || rule.cwd != call.command.cwd
                            || !call.command.operations.contains(&rule.operation)
                    })
                {
                    return Err(Outcome::InvalidGrant);
                }
                let mut updated = turn.rules.clone();
                for rule in rules {
                    if !updated.contains(rule) {
                        updated.push(rule.clone());
                    }
                }
                if let Err(detail) = turn.store.save(&updated) {
                    trace.record(id, EventKind::PersistentRuleSaveFailed(detail));
                    return Err(Outcome::RuleSaveFailed);
                }
                turn.rules = updated;
                trace.record(id, EventKind::PersistentRulesSaved(rules.clone()));
            }
            if resource_scope == GrantScope::Session {
                turn.resources = turn.resources.merged(grant);
                trace.record(id, EventKind::SessionResourcesStored(grant.clone()));
            } else {
                turn.turn.resources = turn.turn.resources.merged(grant);
                trace.record(id, EventKind::GrantStored(grant.clone()));
            }
            if policy == PolicyDecision::Prompt {
                let commands = match command_scope {
                    GrantScope::Turn => &mut turn.turn.commands,
                    GrantScope::Session => &mut turn.commands,
                };
                if !commands.contains(&key) {
                    commands.push(key.clone());
                    trace.record(
                        id,
                        EventKind::CommandApprovalStored {
                            key,
                            scope: command_scope,
                        },
                    );
                }
            }
            // A reviewer may grant a subset. Execution still enforces that subset.
            Ok(turn.effective(&scenario.profile))
        }
    }
}

fn execute(
    call: &Call,
    profile: &Profile,
    files: &mut Files,
    id: &Identity,
    trace: &mut TraceCollector,
) -> (Outcome, Option<usize>) {
    for (index, operation) in call.command.operations.iter().enumerate() {
        let result = execute_operation(operation, index, &call.fault, profile, files);
        // The observer retains actual state, but execution control receives no success proof.
        let result = if result.is_ok() && call.fault == Fault::LostResult(index) {
            Err((
                Outcome::ExecutionUnknown,
                "operation result unavailable; effects must not be assumed absent".into(),
            ))
        } else {
            result
        };
        match result {
            Ok(output) => trace.record(id, EventKind::OperationCompleted { index, output }),
            Err((outcome, detail)) => {
                trace.record(
                    id,
                    EventKind::OperationFailed {
                        index,
                        outcome: outcome.clone(),
                        detail,
                    },
                );
                return (outcome, Some(index));
            }
        }
    }
    (Outcome::Success, None)
}

fn execute_operation(
    op: &Operation,
    index: usize,
    fault: &Fault,
    profile: &Profile,
    files: &mut Files,
) -> Result<Option<Vec<u8>>, (Outcome, String)> {
    let allowed = match op {
        Operation::Read(path) => profile.can_read(path),
        Operation::Write(path, _) | Operation::Append(path, _) => profile.can_write(path),
        Operation::Copy { from, to } => profile.can_read(from) && profile.can_write(to),
        Operation::Network(_) => profile.network,
    };
    if !allowed {
        return Err((
            Outcome::SandboxDenied,
            format!("resource boundary rejected {op:?}"),
        ));
    }
    if *fault == Fault::BeforeOperation(index) {
        return Err((
            Outcome::ExecutionFailed,
            "injected operation failure before mutation".into(),
        ));
    }
    let read = |path: &String| {
        files.get(path).cloned().ok_or_else(|| {
            (
                Outcome::ExecutionFailed,
                format!("missing virtual file: {path}"),
            )
        })
    };
    let (target, data, append) = match op {
        Operation::Read(path) => return read(path).map(Some),
        Operation::Network(host) => {
            return Ok(Some(
                format!("simulated network access: {host}").into_bytes(),
            ));
        }
        Operation::Write(path, data) => (path, data.clone(), false),
        Operation::Append(path, data) => (path, data.clone(), true),
        Operation::Copy { from, to } => (to, read(from)?, false),
    };
    let partial = match fault {
        Fault::PartialWrite { operation, bytes } if *operation == index => {
            Some((*bytes).min(data.len()))
        }
        _ => None,
    };
    let bytes = &data[..partial.unwrap_or(data.len())];
    if append {
        files
            .entry(target.clone())
            .or_default()
            .extend_from_slice(bytes);
    } else {
        files.insert(target.clone(), bytes.to_vec());
    }
    if partial.is_some() {
        Err((
            Outcome::ExecutionFailed,
            "injected disk-full; target may be partial".into(),
        ))
    } else {
        Ok(None)
    }
}
