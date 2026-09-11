use std::collections::BTreeMap;

pub type Files = BTreeMap<String, Vec<u8>>;

/// Canonical, case-sensitive virtual POSIX paths, independent of the host OS.
pub fn valid_path(path: &str) -> bool {
    path == "/"
        || (path.starts_with('/')
            && path[1..]
                .split('/')
                .all(|p| !p.is_empty() && p != "." && p != "..")
            && !path.contains(['\\', '\0']))
}

fn within(path: &str, root: &str) -> bool {
    path == root || root == "/" || path.strip_prefix(root).is_some_and(|s| s.starts_with('/'))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub network: bool,
}

impl Profile {
    pub fn writable(root: &str) -> Self {
        Self {
            write: vec![root.into()],
            ..Self::default()
        }
    }
    pub fn valid(&self) -> bool {
        self.read.iter().chain(&self.write).all(|p| valid_path(p))
    }
    pub fn can_read(&self, path: &str) -> bool {
        self.read.iter().chain(&self.write).any(|r| within(path, r))
    }
    pub fn can_write(&self, path: &str) -> bool {
        self.write.iter().any(|r| within(path, r))
    }
    pub fn covers(&self, other: &Self) -> bool {
        (!other.network || self.network)
            && other.read.iter().all(|p| self.can_read(p))
            && other.write.iter().all(|p| self.can_write(p))
    }
    pub fn merged(&self, other: &Self) -> Self {
        let mut result = self.clone();
        result.read.extend(other.read.clone());
        result.write.extend(other.write.clone());
        result.read.sort();
        result.read.dedup();
        result.write.sort();
        result.write.dedup();
        result.network |= other.network;
        result
    }
}

/// Hard resource constraints, never merged with positive grants.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ResourceDenials {
    pub read: Vec<String>,
    pub write: Vec<String>,
    pub network: bool,
}
impl ResourceDenials {
    pub fn valid(&self) -> bool {
        self.read.iter().chain(&self.write).all(|p| valid_path(p))
    }
    pub fn blocks_read(&self, path: &str) -> bool {
        self.read.iter().any(|root| within(path, root))
    }
    pub fn blocks(&self, op: &Operation) -> bool {
        let write = |path: &str| self.write.iter().any(|root| within(path, root));
        match op {
            Operation::Read(p) => self.blocks_read(p),
            Operation::Write(p, _) | Operation::Append(p, _) => write(p),
            Operation::Copy { from, to } => self.blocks_read(from) || write(to),
            Operation::Network(_) => self.network,
        }
    }
}

#[derive(Clone, Debug)]
pub struct InternalRetry {
    pub requested: Profile,
    pub reason: String,
    pub fault: Fault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExecutionMode {
    DefaultRestricted,
    GrantedRestricted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttemptReport {
    pub identity: Identity,
    pub mode: ExecutionMode,
    pub effective: Profile,
    pub outcome: Outcome,
    pub failed_operation: Option<usize>,
    pub before: Files,
    pub after: Files,
}

/// The command IS the operation list: no misleading shell label with hidden actions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub cwd: String,
    pub operations: Vec<Operation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Operation {
    Read(String),
    Write(String, Vec<u8>),
    Append(String, Vec<u8>),
    Copy { from: String, to: String },
    Network(String),
}

impl Command {
    pub fn new(operations: Vec<Operation>) -> Self {
        Self {
            cwd: "/workspace".into(),
            operations,
        }
    }
    pub fn valid(&self) -> bool {
        valid_path(&self.cwd)
            && !self.operations.is_empty()
            && self.operations.iter().all(|op| match op {
                Operation::Read(p) | Operation::Write(p, _) | Operation::Append(p, _) => {
                    valid_path(p)
                }
                Operation::Copy { from, to } => valid_path(from) && valid_path(to),
                Operation::Network(host) => !host.is_empty(),
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PolicyDecision {
    Allow,
    Prompt,
    Forbidden,
}

/// An exact rule for one structured operation in a working directory, not a shell prefix.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OperationRule {
    pub cwd: String,
    pub operation: Operation,
    pub decision: PolicyDecision,
}

impl OperationRule {
    pub fn valid(&self) -> bool {
        Command {
            cwd: self.cwd.clone(),
            operations: vec![self.operation.clone()],
        }
        .valid()
    }
}

#[derive(Clone, Debug)]
pub struct ExecPolicy {
    pub default: PolicyDecision,
    pub rules: Vec<(Command, PolicyDecision)>,
}

impl Default for ExecPolicy {
    fn default() -> Self {
        Self {
            default: PolicyDecision::Allow,
            rules: Vec::new(),
        }
    }
}

impl ExecPolicy {
    pub fn evaluate(&self, command: &Command) -> PolicyDecision {
        // A deny cannot be shadowed by an earlier allow or prompt.
        let matches: Vec<_> = self
            .rules
            .iter()
            .filter(|(key, _)| key == command)
            .map(|(_, d)| *d)
            .collect();
        if matches.contains(&PolicyDecision::Forbidden) {
            PolicyDecision::Forbidden
        } else if matches.contains(&PolicyDecision::Prompt) {
            PolicyDecision::Prompt
        } else {
            matches.first().copied().unwrap_or(self.default)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalPolicy {
    OnRequest,
    Never,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ApprovalDecision {
    ApprovePersistent {
        rules: Vec<OperationRule>,
        resources: Profile,
        resource_scope: GrantScope,
    },
    Approve {
        resources: Profile,
        resource_scope: GrantScope,
        command_scope: GrantScope,
    },
    ApproveTurn(Profile),
    /// Resource authority lasts for the Session; Prompt command approval remains Turn-scoped.
    ApproveSessionResources(Profile),
    Deny,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantScope {
    Turn,
    Session,
}

impl ApprovalDecision {
    pub(crate) fn grant(&self) -> Option<(&Profile, GrantScope, GrantScope)> {
        match self {
            Self::ApprovePersistent {
                resources,
                resource_scope,
                ..
            } => Some((resources, *resource_scope, GrantScope::Turn)),
            Self::Deny => None,
            Self::ApproveTurn(resources) => Some((resources, GrantScope::Turn, GrantScope::Turn)),
            Self::ApproveSessionResources(resources) => {
                Some((resources, GrantScope::Session, GrantScope::Turn))
            }
            Self::Approve {
                resources,
                resource_scope,
                command_scope,
            } => Some((resources, *resource_scope, *command_scope)),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommandApprovalKey {
    pub command: Command,
    pub requested: Profile,
}

impl CommandApprovalKey {
    pub fn for_call(call: &Call) -> Self {
        Self {
            command: call.command.clone(),
            requested: Profile::default().merged(&call.requested),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandApprovalSource {
    Policy,
    Turn,
    Session,
    Missing,
}

#[derive(Clone, Debug)]
pub struct ReviewRule {
    pub command: Command,
    pub requested: Profile,
    pub decision: ApprovalDecision,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Fault {
    #[default]
    None,
    Spawn,
    BeforeOperation(usize),
    LostResult(usize),
    PartialWrite {
        operation: usize,
        bytes: usize,
    },
}

#[derive(Clone, Debug)]
pub struct Call {
    pub internal_retry: Option<InternalRetry>,
    pub command: Command,
    pub requested: Profile,
    pub reason: String,
    pub fault: Fault,
}

impl Call {
    pub fn new(command: Command) -> Self {
        Self {
            command,
            internal_retry: None,
            requested: Profile::default(),
            reason: String::new(),
            fault: Fault::None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Scenario {
    pub denied: ResourceDenials,
    pub name: String,
    pub initial: Files,
    pub profile: Profile,
    pub policy: ExecPolicy,
    pub approval_policy: ApprovalPolicy,
    pub reviewer: Vec<ReviewRule>,
    /// Caller-owned continuation rules, considered once after each scheduled call.
    pub recovery: Vec<RecoveryRule>,
    /// One run is one simulated Session. Each inner vector is one explicit Turn.
    pub turns: Vec<Vec<Call>>,
}

impl Default for Scenario {
    fn default() -> Self {
        Self {
            denied: ResourceDenials::default(),
            name: "experiment".into(),
            initial: Files::new(),
            profile: Profile::writable("/workspace"),
            policy: ExecPolicy::default(),
            approval_policy: ApprovalPolicy::OnRequest,
            reviewer: Vec::new(),
            recovery: Vec::new(),
            turns: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArtifactCheck {
    pub path: String,
    /// Exact bytes prove integrity; None requires the path to be absent.
    pub expected: Option<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct RecoveryRule {
    pub command: Command,
    pub checks: Vec<ArtifactCheck>,
    pub requested: Profile,
    pub reason: String,
    /// Failure injection for the new call, not the original call.
    pub fault: Fault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArtifactState {
    Matched,
    Missing,
    UnexpectedFile,
    ContentMismatch,
    Unreadable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryStop {
    OriginalSucceeded,
    NotResourceDenial,
    NoFailedOperation,
    ArtifactCheckFailed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    ResourceForbidden,
    RuleSaveFailed,
    Success,
    InvalidInput,
    PolicyDenied,
    ApprovalDisabled,
    ApprovalDenied,
    ReviewerMissing,
    InvalidGrant,
    CreateFailed,
    SandboxDenied,
    ExecutionFailed,
    ExecutionUnknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EventKind {
    ResourceForbidden {
        index: usize,
    },
    InternalRetryRequested {
        requested: Profile,
        reason: String,
    },
    InternalRetryStopped(String),
    PersistentRulesLoaded(Vec<OperationRule>),
    PersistentRulesSaved(Vec<OperationRule>),
    PersistentRuleSaveFailed(String),
    OperationPolicyChecked {
        index: usize,
        matched: Vec<OperationRule>,
        decision: PolicyDecision,
    },
    SessionStarted,
    SessionEnded {
        expired_resources: Profile,
        expired_commands: usize,
    },
    TurnStarted,
    CallReceived {
        command: Command,
        requested: Profile,
        reason: String,
    },
    PolicyEvaluated(PolicyDecision),
    AuthorizationChecked {
        command_covered: bool,
        resources_covered: bool,
    },
    ApprovalRequested,
    CommandAuthorizationChecked {
        key: CommandApprovalKey,
        source: CommandApprovalSource,
    },
    CommandApprovalStored {
        key: CommandApprovalKey,
        scope: GrantScope,
    },
    ApprovalDecided(ApprovalDecision),
    GrantStored(Profile),
    SessionResourcesStored(Profile),
    ResourceAuthority {
        default: Profile,
        session: Profile,
        turn: Profile,
    },
    EffectivePermissions(Profile),
    AttemptStarted,
    SimulatedProcessSpawned,
    OperationCompleted {
        index: usize,
        output: Option<Vec<u8>>,
    },
    OperationFailed {
        index: usize,
        outcome: Outcome,
        detail: String,
    },
    ResultReturned(Outcome),
    ArtifactChecked {
        path: String,
        state: ArtifactState,
    },
    RecoveryStopped(RecoveryStop),
    RecoverySubmitted {
        next_call: usize,
        resume_at_operation: usize,
    },
    /// Exactly one continuation is allowed, regardless of the returned failure kind.
    RecoveryFinished {
        recovery_call: usize,
        outcome: Outcome,
        limit_reached: bool,
    },
    TurnEnded {
        expired_resources: Profile,
        expired_commands: usize,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub session: usize,
    pub turn: usize,
    pub call: Option<usize>,
    pub recovery_of: Option<usize>,
    pub approval: Option<usize>,
    pub attempt: Option<usize>,
    pub simulated_process: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Event {
    pub sequence: usize,
    pub identity: Identity,
    pub kind: EventKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallReport {
    pub attempts: Vec<AttemptReport>,
    pub identity: Identity,
    pub outcome: Outcome,
    /// Index into this call's virtual operation list; None means it did not fail in an operation.
    pub failed_operation: Option<usize>,
    pub before: Files,
    pub after: Files,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunReport {
    pub events: Vec<Event>,
    pub calls: Vec<CallReport>,
    pub initial: Files,
    pub final_files: Files,
}

impl RunReport {
    pub fn trace(&self) -> String {
        let mut text = String::from(
            "SIMULATION: command operations and process IDs are simulated; explicit rule-store I/O is separate.\n",
        );
        for event in &self.events {
            let id = &event.identity;
            let optional =
                |value: Option<usize>| value.map_or_else(|| "-".into(), |n| n.to_string());
            text.push_str(&format!(
                "{:03} S{} T{} C{} recovery-of={} approval={} attempt={} sim-process={} {:?}\n",
                event.sequence,
                id.session,
                id.turn,
                optional(id.call),
                optional(id.recovery_of),
                optional(id.approval),
                optional(id.attempt),
                optional(id.simulated_process),
                event.kind
            ));
        }
        text
    }
}
