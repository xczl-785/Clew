use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;
use std::io::{self, BufRead, Write};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt};

pub const VERSION: u64 = 1;
pub const MAX_FRAME: usize = 4 * 1024 * 1024;
pub const REQUEST_WINDOW: usize = 24;
pub const EVENT_WINDOW: usize = 12;
pub const APPROVAL_WINDOW: usize = 4;

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub id: u64,
    pub command: Command,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "method", rename_all = "snake_case", deny_unknown_fields)]
pub enum Command {
    Hello {
        version: u64,
    },
    /// Metadata-only handshake for UIs using the separate read-only history projection.
    HelloIdentity {
        version: u64,
    },
    /// Idle claim for the single Desktop writer behind its existing user outbox.
    ResumeCommandCompletion {
        session: String,
    },
    /// Claim the current ephemeral child-result offer on this Desktop writer.
    ResumeCollaborationResult {
        session: String,
        result_id: String,
    },
    /// Publish registered roots for a bound Desktop launch. A typed message
    /// is not a capability; an ordinary CLI cannot publish these grants.
    EnablePeerThreads {
        revision: u64,
        roots: Vec<PeerWorkspaceRoot>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        launch_id: Option<String>,
    },
    PeerThreadOffer {
        dispatch_id: String,
    },
    PeerThreadClaim {
        dispatch_id: String,
    },
    PeerThreadRouteResult {
        dispatch_id: String,
        status: PeerThreadRouteStatus,
    },
    DisablePeerThreads {
        revision: u64,
    },
    PeerThreadStatusReply {
        request_id: String,
        states: Vec<PeerThreadLiveState>,
    },
    PeerWorkspaceApprovalDecision {
        request_id: String,
        approve: bool,
    },
    PeerWorkspaceApprovalRegistered {
        request_id: String,
        revision: u64,
    },
    EnableDesktopDisplay {
        /// The Electron workbench supplies a real matching task for each
        /// manual Start; autonomous delivery has no presentation owner.
        #[serde(default, skip_serializing_if = "is_false")]
        manual_only: bool,
    },
    DesktopDisplayReply {
        request_id: u64,
        outcome: crate::desktop_display::DisplayOutcome,
    },
    DesktopBrowserReply {
        request_id: u64,
        outcome: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        capture_png: Option<crate::desktop_display::DesktopCapturePng>,
    },
    /// GUI path suggestions only; exposes no file body or model/tool input.
    FileCandidates {
        query: String,
        #[serde(default)]
        include_ignored: bool,
    },
    SelectModel {
        profile: String,
        revision: String,
        #[serde(default)]
        reasoning: Option<crate::ReasoningPolicy>,
    },
    PermissionState,
    /// Read the live MCP publication state without performing discovery.
    McpRuntimeStatus,
    ChildrenView {
        parent: String,
        child: Option<String>,
        before: Option<usize>,
    },
    McpPublishedTools,
    Rewind {
        request: crate::rewind::service::RewindCommand,
    },
    ForkPoints,
    ForkConversation {
        target_id: String,
        #[serde(default)]
        cutoff: Option<u64>,
    },
    RefreshSkills,
    SetSkillPolicy {
        id: String,
        enabled: bool,
    },
    SetPermissionMode {
        mode: crate::approvals::ApprovalMode,
        version: u64,
    },
    Ping,
    /// Explicit local compaction task; never a synthetic user message.
    Compact,
    Start {
        input_id: String,
        text: String,
        // Source statement by the attached Desktop UI, not a browser grant.
        #[serde(default, skip_serializing_if = "is_false")]
        desktop_user: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skills: Vec<SkillReference>,
    },
    /// User-selected, bounded and prepared picture bytes; only the attached
    /// session may accept them. Never returned by a history/event response.
    StartImages {
        input_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "is_false")]
        desktop_user: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skills: Vec<SkillReference>,
        images: Vec<WireUserImage>,
    },
    EditInput {
        anchor: Option<crate::EditInputAnchor>,
    },
    EditReceipt {
        operation_id: String,
        input_id: String,
    },
    EditStart(EditStart),
    MessageActions,
    Steer {
        turn: u64,
        input_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skills: Vec<SkillReference>,
    },
    /// Explicit images for the next safe request of this exact active Turn.
    SteerImages {
        turn: u64,
        input_id: String,
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        skills: Vec<SkillReference>,
        images: Vec<WireUserImage>,
    },
    Interrupt {
        turn: u64,
    },
    PolicySnapshot,
    ReadPolicyFile {
        name: String,
    },
    SavePolicyFile {
        name: String,
        revision: String,
        content: String,
    },
    SetPolicyRule {
        id: String,
        enabled: bool,
    },
    RemovePolicyRule {
        id: String,
    },
    Approval {
        request_id: u64,
        decision: HumanDecision,
    },
    Close,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerThreadRouteStatus {
    Offered,
    InUseElsewhere,
    Capacity,
    TargetUnavailable,
    AuthorityRevoked,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerThreadLiveStatus {
    Idle,
    Running,
}
impl PeerThreadLiveStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Running => "running",
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerThreadLiveState {
    pub thread_id: String,
    pub state: PeerThreadLiveStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub committed_bytes: Option<u64>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PeerWorkspaceRoot {
    pub project_id: String,
    pub repo: String,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EditStart {
    pub anchor: crate::EditInputAnchor,
    pub operation_id: String,
    pub input_id: String,
    pub text: String,
    #[serde(default)]
    pub retained_indexes: Vec<usize>,
    #[serde(default)]
    pub images: Vec<WireUserImage>,
    #[serde(default, skip_serializing_if = "is_false")]
    pub desktop_user: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
pub struct WireUserImage(pub String);

impl std::fmt::Debug for WireUserImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WireUserImage")
            .field("encoded_len", &self.0.len())
            .finish()
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillReference {
    pub id: String,
    pub name: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HumanDecision {
    Once,
    Session,
    Persistent,
    Deny,
    Abort,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Frame {
    Response {
        id: u64,
        result: Result<Value, String>,
    },
    Event {
        seq: u64,
        event: Value,
    },
    Approval {
        request: Value,
    },
    ApprovalFailed {
        request_id: u64,
        reason: String,
    },
    ApprovalInvalidated {
        request_id: u64,
    },
}

pub fn invalid(error: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error)
}

struct Line(Vec<u8>);
impl Line {
    fn new() -> Self {
        Self(Vec::new())
    }

    fn push(&mut self, buffer: &[u8]) -> io::Result<(usize, bool)> {
        let newline = buffer.iter().position(|byte| *byte == b'\n');
        let count = newline.unwrap_or(buffer.len());
        if self.0.len().saturating_add(count) > MAX_FRAME {
            return Err(invalid("frame_too_large"));
        }
        self.0.extend_from_slice(&buffer[..count]);
        Ok((count + usize::from(newline.is_some()), newline.is_some()))
    }

    fn eof<T>(&self) -> io::Result<Option<T>> {
        if self.0.is_empty() {
            Ok(None)
        } else {
            Err(invalid("truncated_frame"))
        }
    }

    fn parse<T: DeserializeOwned>(&self) -> io::Result<Option<T>> {
        serde_json::from_slice(&self.0)
            .map(Some)
            .map_err(|_| invalid("invalid_frame"))
    }
}

// Encode with an actual byte bound, before writing any partial frame.
fn encode(frame: &impl Serialize) -> io::Result<Vec<u8>> {
    struct Bounded(Vec<u8>);
    impl Write for Bounded {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if self.0.len().saturating_add(bytes.len()) > MAX_FRAME {
                return Err(invalid("frame_too_large"));
            }
            self.0.extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut result = Bounded(Vec::new());
    serde_json::to_writer(&mut result, frame).map_err(|_| invalid("frame_encode_failed"))?;
    result.0.push(b'\n');
    Ok(result.0)
}

pub fn read_blocking<T: DeserializeOwned>(input: &mut impl BufRead) -> io::Result<Option<T>> {
    let mut line = Line::new();
    loop {
        let buffer = input.fill_buf()?;
        if buffer.is_empty() {
            return line.eof();
        }
        let (used, complete) = line.push(buffer)?;
        input.consume(used);
        if complete {
            return line.parse();
        }
    }
}

pub fn write_blocking(output: &mut impl Write, frame: &impl Serialize) -> io::Result<()> {
    output.write_all(&encode(frame)?)?;
    output.flush()
}

pub async fn read_frame<T: DeserializeOwned>(
    input: &mut (impl AsyncBufRead + Unpin),
) -> io::Result<Option<T>> {
    let mut line = Line::new();
    loop {
        let buffer = input.fill_buf().await?;
        if buffer.is_empty() {
            return line.eof();
        }
        let (used, complete) = line.push(buffer)?;
        input.consume(used);
        if complete {
            return line.parse();
        }
    }
}

pub async fn write_frame(
    output: &mut (impl AsyncWrite + Unpin),
    frame: &impl Serialize,
) -> io::Result<()> {
    output.write_all(&encode(frame)?).await?;
    output.flush().await
}
