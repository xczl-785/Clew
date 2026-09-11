//! Caller-side local continuation. This does not change executor policy or replay a tool call.
use crate::model::*;

pub(crate) struct RecoveryEvaluation {
    pub checks: Vec<(String, ArtifactState)>,
    pub continuation: Result<Call, RecoveryStop>,
}

pub(crate) fn evaluate(
    rule: &RecoveryRule,
    result: &CallReport,
    permissions: &Profile,
    files: &Files,
    denied: &ResourceDenials,
) -> RecoveryEvaluation {
    let stop = if result.outcome == Outcome::Success {
        Some(RecoveryStop::OriginalSucceeded)
    } else if result.outcome != Outcome::SandboxDenied {
        Some(RecoveryStop::NotResourceDenial)
    } else if result.failed_operation.is_none() {
        Some(RecoveryStop::NoFailedOperation)
    } else {
        None
    };
    if let Some(reason) = stop {
        return RecoveryEvaluation {
            checks: Vec::new(),
            continuation: Err(reason),
        };
    }
    let checks: Vec<_> = rule
        .checks
        .iter()
        .map(|check| {
            let state = if denied.blocks_read(&check.path) || !permissions.can_read(&check.path) {
                // The observer's snapshots must not grant the simulated caller access.
                ArtifactState::Unreadable
            } else {
                match (&check.expected, files.get(&check.path)) {
                    (Some(expected), Some(actual)) if expected == actual => ArtifactState::Matched,
                    (Some(_), Some(_)) => ArtifactState::ContentMismatch,
                    (Some(_), None) => ArtifactState::Missing,
                    (None, Some(_)) => ArtifactState::UnexpectedFile,
                    (None, None) => ArtifactState::Matched,
                }
            };
            (check.path.clone(), state)
        })
        .collect();
    if checks
        .iter()
        .any(|(_, state)| *state != ArtifactState::Matched)
    {
        return RecoveryEvaluation {
            checks,
            continuation: Err(RecoveryStop::ArtifactCheckFailed),
        };
    }
    let index = result.failed_operation.expect("checked failed operation");
    let mut next = Call::new(Command {
        cwd: rule.command.cwd.clone(),
        operations: rule.command.operations[index..].to_vec(),
    });
    next.requested = rule.requested.clone();
    next.reason = rule.reason.clone();
    next.fault = rule.fault.clone();
    RecoveryEvaluation {
        checks,
        continuation: Ok(next),
    }
}
