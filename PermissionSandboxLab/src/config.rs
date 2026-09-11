//! Human-edited TOML inputs resolve into the existing simulation model.
use crate::model::*;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const STARTER: &str = include_str!("../configs/playground.toml");

#[derive(Debug)]
pub struct Experiment {
    pub scenario: Scenario,
    pub rule_store: Option<PathBuf>,
    pub rules: Vec<OperationRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u32,
    #[serde(default = "default_name")]
    name: String,
    #[serde(default = "default_cwd")]
    cwd: String,
    profile: Profile,
    #[serde(default)]
    denied: ResourceDenials,
    policy: Policy,
    approval_policy: ApprovalPolicy,
    #[serde(default)]
    files: BTreeMap<String, Content>,
    commands: BTreeMap<String, CommandInput>,
    turns: Vec<Turn>,
    #[serde(default)]
    reviewers: Vec<Review>,
    #[serde(default)]
    recovery: Vec<Recovery>,
    #[serde(default)]
    rules: Vec<Rule>,
    rule_store: Option<String>,
}

fn default_name() -> String {
    "experiment".into()
}
fn default_cwd() -> String {
    "/workspace".into()
}

#[derive(Clone, Deserialize)]
#[serde(untagged)]
enum Content {
    Text(String),
    Bytes(Vec<u8>),
}
impl Content {
    fn bytes(&self) -> Vec<u8> {
        match self {
            Self::Text(s) => s.as_bytes().to_vec(),
            Self::Bytes(b) => b.clone(),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Policy {
    default: PolicyDecision,
    #[serde(default)]
    rules: Vec<CommandRule>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandRule {
    command: String,
    decision: PolicyDecision,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandInput {
    cwd: Option<String>,
    operations: Vec<OperationInput>,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum OperationInput {
    Read { path: String },
    Write { path: String, content: Content },
    Append { path: String, content: Content },
    Copy { from: String, to: String },
    Network { host: String },
}
impl OperationInput {
    fn operation(self) -> Operation {
        match self {
            Self::Read { path } => Operation::Read(path),
            Self::Write { path, content } => Operation::Write(path, content.bytes()),
            Self::Append { path, content } => Operation::Append(path, content.bytes()),
            Self::Copy { from, to } => Operation::Copy { from, to },
            Self::Network { host } => Operation::Network(host),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Turn {
    calls: Vec<CallInput>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CallInput {
    internal_retry: Option<RetryInput>,
    command: String,
    #[serde(default)]
    requested: Profile,
    #[serde(default)]
    reason: String,
    fault: Option<FaultInput>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetryInput {
    requested: Profile,
    reason: String,
    fault: Option<FaultInput>,
}
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
enum FaultInput {
    Spawn,
    BeforeOperation { operation: usize },
    LostResult { operation: usize },
    PartialWrite { operation: usize, bytes: usize },
}
fn fault(
    input: Option<FaultInput>,
    command: &Command,
    validate_kind: bool,
) -> Result<Fault, String> {
    let lost_result = matches!(&input, Some(FaultInput::LostResult { .. }));
    let (step, bytes) = match input {
        None => return Ok(Fault::None),
        Some(FaultInput::Spawn) => return Ok(Fault::Spawn),
        Some(FaultInput::BeforeOperation { operation }) => (operation, None),
        Some(FaultInput::LostResult { operation }) => (operation, None),
        Some(FaultInput::PartialWrite { operation, bytes }) => (operation, Some(bytes)),
    };
    let index = step
        .checked_sub(1)
        .filter(|i| *i < command.operations.len())
        .ok_or_else(|| {
            format!(
                "fault.operation: {step} is outside 1..={}",
                command.operations.len()
            )
        })?;
    if let Some(bytes) = bytes {
        if validate_kind
            && !matches!(
                command.operations[index],
                Operation::Write(..) | Operation::Append(..) | Operation::Copy { .. }
            )
        {
            return Err("partial_write requires write, append or copy".into());
        }
        Ok(Fault::PartialWrite {
            operation: index,
            bytes,
        })
    } else if lost_result {
        Ok(Fault::LostResult(index))
    } else {
        Ok(Fault::BeforeOperation(index))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Review {
    command: String,
    #[serde(default)]
    requested: Profile,
    answer: Answer,
}
#[derive(Deserialize)]
#[serde(tag = "decision", rename_all = "snake_case", deny_unknown_fields)]
enum Answer {
    Deny,
    Approve {
        resources: Profile,
        resource_scope: GrantScope,
        command_scope: GrantScope,
    },
    ApprovePersistent {
        resources: Profile,
        resource_scope: GrantScope,
        rules: Vec<Rule>,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    command: String,
    operations: Vec<usize>,
    decision: PolicyDecision,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recovery {
    command: String,
    checks: Vec<Check>,
    #[serde(default)]
    requested: Profile,
    #[serde(default)]
    reason: String,
    fault: Option<FaultInput>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Check {
    path: String,
    content: Option<Content>,
    #[serde(default)]
    absent: bool,
}

fn command(commands: &BTreeMap<String, Command>, name: &str) -> Result<Command, String> {
    commands
        .get(name)
        .cloned()
        .ok_or_else(|| format!("unknown command reference '{name}'"))
}
fn profile(value: &Profile, label: &str) -> Result<(), String> {
    if value.valid() {
        Ok(())
    } else {
        Err(format!(
            "{label}: use canonical virtual paths such as /workspace; no '..' or backslashes"
        ))
    }
}
fn rules(
    inputs: Vec<Rule>,
    commands: &BTreeMap<String, Command>,
) -> Result<Vec<OperationRule>, String> {
    let mut result = Vec::new();
    for input in inputs {
        let cmd = command(commands, &input.command)?;
        if input.operations.is_empty() {
            return Err("rule.operations must not be empty".into());
        }
        for step in input.operations {
            let operation = step
                .checked_sub(1)
                .and_then(|i| cmd.operations.get(i))
                .ok_or_else(|| {
                    format!(
                        "rule for '{}': operation {step} is outside 1..={}",
                        input.command,
                        cmd.operations.len()
                    )
                })?;
            let rule = OperationRule {
                cwd: cmd.cwd.clone(),
                operation: operation.clone(),
                decision: input.decision,
            };
            if !result.contains(&rule) {
                result.push(rule);
            }
        }
    }
    Ok(result)
}

/// Parses and resolves all inputs before the runtime or file rule store is used.
pub fn parse(text: &str) -> Result<Experiment, String> {
    let input: Config =
        toml::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| e.to_string())?;
    if input.version != 1 {
        return Err(format!("version: expected 1, found {}", input.version));
    }
    profile(&input.profile, "profile")?;
    if !input.denied.valid() {
        return Err("denied: invalid virtual path".into());
    }
    if !valid_path(&input.cwd) {
        return Err("cwd: invalid virtual path".into());
    }
    let mut commands = BTreeMap::new();
    for (name, value) in input.commands {
        if name.trim().is_empty() {
            return Err("command name must not be empty".into());
        }
        let cmd = Command {
            cwd: value.cwd.unwrap_or_else(|| input.cwd.clone()),
            operations: value
                .operations
                .into_iter()
                .map(OperationInput::operation)
                .collect(),
        };
        if !cmd.valid() {
            return Err(format!(
                "commands.{name}: empty operations, invalid virtual path or empty host"
            ));
        }
        commands.insert(name, cmd);
    }
    if input.turns.is_empty() {
        return Err("turns: provide at least one turn with calls".into());
    }
    let mut turns = Vec::new();
    for (index, turn) in input.turns.into_iter().enumerate() {
        if turn.calls.is_empty() {
            return Err(format!("turns[{}].calls: must not be empty", index + 1));
        }
        let mut calls = Vec::new();
        for call in turn.calls {
            let cmd = command(&commands, &call.command)?;
            profile(&call.requested, "call.requested")?;
            let injected = fault(call.fault, &cmd, true)?;
            let internal_retry = call
                .internal_retry
                .map(|retry| -> Result<InternalRetry, String> {
                    profile(&retry.requested, "internal_retry.requested")?;
                    if retry.reason.trim().is_empty() || retry.requested == Profile::default() {
                        return Err(
                            "internal_retry requires nonempty requested permissions and reason"
                                .into(),
                        );
                    }
                    Ok(InternalRetry {
                        requested: retry.requested,
                        reason: retry.reason,
                        fault: fault(retry.fault, &cmd, true)?,
                    })
                })
                .transpose()?;
            calls.push(Call {
                internal_retry,
                command: cmd,
                requested: call.requested,
                reason: call.reason,
                fault: injected,
            });
        }
        turns.push(calls);
    }
    let initial: Files = input
        .files
        .into_iter()
        .map(|(path, content)| (path, content.bytes()))
        .collect();
    if initial.keys().any(|p| !valid_path(p)) {
        return Err("files: invalid virtual path".into());
    }
    let mut policy = ExecPolicy {
        default: input.policy.default,
        rules: Vec::new(),
    };
    for rule in input.policy.rules {
        policy
            .rules
            .push((command(&commands, &rule.command)?, rule.decision));
    }
    let mut reviewer: Vec<ReviewRule> = Vec::new();
    for review in input.reviewers {
        let cmd = command(&commands, &review.command)?;
        profile(&review.requested, "reviewers.requested")?;
        let requested = Profile::default().merged(&review.requested);
        if reviewer
            .iter()
            .any(|r| r.command == cmd && r.requested == requested)
        {
            return Err(format!(
                "duplicate reviewer for '{}' and requested permissions",
                review.command
            ));
        }
        let decision = match review.answer {
            Answer::Deny => ApprovalDecision::Deny,
            Answer::Approve {
                resources,
                resource_scope,
                command_scope,
            } => ApprovalDecision::Approve {
                resources,
                resource_scope,
                command_scope,
            },
            Answer::ApprovePersistent {
                resources,
                resource_scope,
                rules: definitions,
            } => {
                let saved = rules(definitions, &commands)?;
                if saved.is_empty()
                    || saved.iter().any(|r| {
                        r.decision != PolicyDecision::Allow
                            || r.cwd != cmd.cwd
                            || !cmd.operations.contains(&r.operation)
                    })
                {
                    return Err("approve_persistent: provide nonempty allow rules belonging to the reviewed command".into());
                }
                ApprovalDecision::ApprovePersistent {
                    resources,
                    resource_scope,
                    rules: saved,
                }
            }
        };
        if let Some((grant, _, _)) = decision.grant() {
            profile(grant, "reviewers.answer.resources")?;
            if !requested.covers(grant) {
                return Err("reviewers.answer.resources exceeds requested permissions".into());
            }
        }
        reviewer.push(ReviewRule {
            command: cmd,
            requested,
            decision,
        });
    }
    let mut recovery: Vec<RecoveryRule> = Vec::new();
    for rule in input.recovery {
        let cmd = command(&commands, &rule.command)?;
        if recovery.iter().any(|r| r.command == cmd) {
            return Err("duplicate recovery command".into());
        }
        profile(&rule.requested, "recovery.requested")?;
        if rule.checks.is_empty() {
            return Err("recovery.checks: must not be empty".into());
        }
        let mut checks = Vec::new();
        for check in rule.checks {
            if !valid_path(&check.path) || check.absent == check.content.is_some() {
                return Err("recovery.checks: supply a valid path and exactly one of content or absent = true".into());
            }
            checks.push(ArtifactCheck {
                path: check.path,
                expected: check.content.map(|c| c.bytes()),
            });
        }
        // Future continuation length is only known after execution; runtime validates it.
        let injected = fault(rule.fault, &cmd, false)?;
        recovery.push(RecoveryRule {
            command: cmd,
            checks,
            requested: rule.requested,
            reason: rule.reason,
            fault: injected,
        });
    }
    let loaded = rules(input.rules, &commands)?;
    let rule_store = input.rule_store.map(|name| -> Result<PathBuf, String> {
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b)) || name.starts_with('.') || !name.ends_with(".rules") {
            return Err("rule_store: use a simple filename such as operation.rules; storage is under the project's .lab directory".into());
        }
        Ok(Path::new(env!("CARGO_MANIFEST_DIR")).join(".lab").join(name))
    }).transpose()?;
    if rule_store.is_some() && !loaded.is_empty() {
        return Err(
            "rules and rule_store cannot be combined; choose in-memory rules or file persistence"
                .into(),
        );
    }
    Ok(Experiment {
        scenario: Scenario {
            denied: input.denied,
            name: input.name,
            initial,
            profile: input.profile,
            policy,
            approval_policy: input.approval_policy,
            reviewer,
            recovery,
            turns,
        },
        rule_store,
        rules: loaded,
    })
}

pub fn load(path: &Path) -> Result<Experiment, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    parse(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Creates a commented starter without overwriting an existing experiment.
pub fn initialize(path: &Path) -> Result<(), String> {
    use std::io::Write;
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    file.write_all(STARTER.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))
}
