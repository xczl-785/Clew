use crate::model::*;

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
