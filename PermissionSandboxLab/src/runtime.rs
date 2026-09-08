use crate::model::*;
use crate::recovery;

#[derive(Default)]
struct TurnContext {
    resources: Profile,
    commands: Vec<Command>,
}

#[derive(Default)]
struct SessionContext {
    resources: Profile,
    turn: TurnContext,
}

impl SessionContext {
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
        let mut files = scenario.initial.clone();
        let mut trace = TraceCollector::default();
        let mut reports = Vec::new();
        let mut counters = Counters::default();
        let mut session = SessionContext::default();
        let session_id = Identity {
            session: 1,
            ..Identity::default()
        };
        trace.record(&session_id, EventKind::SessionStarted);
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
                if let Some(rule) = scenario.recovery.iter().find(|r| r.command == call.command) {
                    let evaluation = recovery::evaluate(
                        rule,
                        &report,
                        &session.effective(&scenario.profile),
                        &files,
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
    let admitted = admit(scenario, call, turn, &mut id, trace, &mut counters.approval);
    let (outcome, failed_operation) = match admitted {
        Err(outcome) => (outcome, None),
        Ok(effective) => {
            trace.record(&id, EventKind::EffectivePermissions(effective.clone()));
            counters.attempt += 1;
            id.attempt = Some(counters.attempt);
            trace.record(&id, EventKind::AttemptStarted);
            if call.fault == Fault::Spawn {
                (Outcome::CreateFailed, None)
            } else {
                counters.process += 1;
                id.simulated_process = Some(counters.process);
                trace.record(&id, EventKind::SimulatedProcessSpawned);
                execute(call, &effective, files, &id, trace)
            }
        }
    };
    trace.record(&id, EventKind::ResultReturned(outcome.clone()));
    CallReport {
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
        Fault::BeforeOperation(i) => i < call.command.operations.len(),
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
) -> Result<Profile, Outcome> {
    if !call.command.valid() || !call.requested.valid() || !valid_fault(call) {
        return Err(Outcome::InvalidInput);
    }
    let policy = scenario.policy.evaluate(&call.command);
    trace.record(id, EventKind::PolicyEvaluated(policy));
    if policy == PolicyDecision::Forbidden {
        return Err(Outcome::PolicyDenied);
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
    let command_covered =
        policy == PolicyDecision::Allow || turn.turn.commands.contains(&call.command);
    let resources_covered = effective.covers(&call.requested);
    trace.record(
        id,
        EventKind::AuthorizationChecked {
            command_covered,
            resources_covered,
        },
    );
    if command_covered && resources_covered {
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
        .find(|r| r.command == call.command && r.requested == call.requested)
        .ok_or(Outcome::ReviewerMissing)?;
    trace.record(id, EventKind::ApprovalDecided(reply.decision.clone()));
    match &reply.decision {
        ApprovalDecision::Deny => Err(Outcome::ApprovalDenied),
        ApprovalDecision::ApproveTurn(grant) | ApprovalDecision::ApproveSessionResources(grant) => {
            if !grant.valid() || !call.requested.covers(grant) {
                return Err(Outcome::InvalidGrant);
            }
            if matches!(reply.decision, ApprovalDecision::ApproveSessionResources(_)) {
                turn.resources = turn.resources.merged(grant);
                trace.record(id, EventKind::SessionResourcesStored(grant.clone()));
            } else {
                turn.turn.resources = turn.turn.resources.merged(grant);
                trace.record(id, EventKind::GrantStored(grant.clone()));
            }
            if policy == PolicyDecision::Prompt && !turn.turn.commands.contains(&call.command) {
                turn.turn.commands.push(call.command.clone());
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
