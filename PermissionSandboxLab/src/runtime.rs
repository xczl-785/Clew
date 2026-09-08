use crate::model::*;

#[derive(Default)]
struct TurnContext {
    resources: Profile,
    commands: Vec<Command>,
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

impl ScenarioRunner {
    pub fn run(&self, scenario: &Scenario) -> Result<RunReport, String> {
        if !scenario.profile.valid()
            || scenario.initial.keys().any(|p| !valid_path(p))
            || scenario.policy.rules.iter().any(|(c, _)| !c.valid())
        {
            return Err("invalid initial virtual paths or policy command".into());
        }
        let mut files = scenario.initial.clone();
        let mut trace = TraceCollector::default();
        let mut reports = Vec::new();
        let mut next_call = 0;
        let mut next_approval = 0;
        let mut next_attempt = 0;
        let mut next_process = 0;
        for (turn_index, calls) in scenario.turns.iter().enumerate() {
            let turn_id = Identity {
                session: 1,
                turn: turn_index + 1,
                ..Identity::default()
            };
            let mut turn = TurnContext::default();
            trace.record(&turn_id, EventKind::TurnStarted);
            for call in calls {
                next_call += 1;
                let mut id = Identity {
                    call: Some(next_call),
                    ..turn_id.clone()
                };
                let before = files.clone();
                trace.record(
                    &id,
                    EventKind::CallReceived {
                        command: call.command.clone(),
                        requested: call.requested.clone(),
                        reason: call.reason.clone(),
                    },
                );
                let outcome = admit(
                    scenario,
                    call,
                    &mut turn,
                    &mut id,
                    &mut trace,
                    &mut next_approval,
                );
                let outcome = match outcome {
                    Err(outcome) => outcome,
                    Ok(effective) => {
                        trace.record(&id, EventKind::EffectivePermissions(effective.clone()));
                        next_attempt += 1;
                        id.attempt = Some(next_attempt);
                        trace.record(&id, EventKind::AttemptStarted);
                        if call.fault == Fault::Spawn {
                            Outcome::CreateFailed
                        } else {
                            next_process += 1;
                            id.simulated_process = Some(next_process);
                            trace.record(&id, EventKind::SimulatedProcessSpawned);
                            execute(call, &effective, &mut files, &id, &mut trace)
                        }
                    }
                };
                trace.record(&id, EventKind::ResultReturned(outcome.clone()));
                reports.push(CallReport {
                    identity: id,
                    outcome,
                    before,
                    after: files.clone(),
                });
            }
            trace.record(
                &turn_id,
                EventKind::TurnEnded {
                    expired_resources: turn.resources,
                    expired_commands: turn.commands.len(),
                },
            );
        }
        Ok(RunReport {
            events: trace.0,
            calls: reports,
            initial: scenario.initial.clone(),
            final_files: files,
        })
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
    turn: &mut TurnContext,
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
    let effective = scenario.profile.merged(&turn.resources);
    let command_covered = policy == PolicyDecision::Allow || turn.commands.contains(&call.command);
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
        ApprovalDecision::ApproveTurn(grant) => {
            if !grant.valid() || !call.requested.covers(grant) {
                return Err(Outcome::InvalidGrant);
            }
            turn.resources = turn.resources.merged(grant);
            if policy == PolicyDecision::Prompt && !turn.commands.contains(&call.command) {
                turn.commands.push(call.command.clone());
            }
            trace.record(id, EventKind::GrantStored(grant.clone()));
            // A reviewer may grant a subset. Execution still enforces that subset.
            Ok(scenario.profile.merged(&turn.resources))
        }
    }
}

fn execute(
    call: &Call,
    profile: &Profile,
    files: &mut Files,
    id: &Identity,
    trace: &mut TraceCollector,
) -> Outcome {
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
                return outcome;
            }
        }
    }
    Outcome::Success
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
