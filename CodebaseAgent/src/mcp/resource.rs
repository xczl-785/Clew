//! Resource declarations are not grants. One live MCP session (and one approved
//! list result) owns each opaque read lease. Only that protocol peer receives
//! the original URI; it never goes through a host URL/file reader.

use super::{
    CALL_TIMEOUT, InFlight, McpError, McpSession, State, connection::Connection,
    transport::MAX_OUTPUT_BYTES,
};
use crate::{ToolResult, TurnCancellation};
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};
use tokio::time::Instant;

const MAX_LIST_PAGES: usize = 8;
const MAX_LIST_BYTES: usize = 512 * 1024;
const MAX_PAGE_BYTES: usize = 128 * 1024;
const MAX_ENTRIES: usize = 128;
const MAX_URI_BYTES: usize = 2048;
const MAX_CURSOR_BYTES: usize = 1024;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ListPage {
    resources: Vec<ResourceDeclaration>,
    next_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ResourceDeclaration {
    uri: String,
    name: String,
    mime_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReadPage {
    contents: Vec<ReadContent>,
    result_type: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadContent {
    uri: String,
    text: Option<String>,
    // Any blob member, including null, is unsupported in this text slice.
    #[serde(default, deserialize_with = "blob_present")]
    blob: bool,
    mime_type: Option<String>,
}

fn blob_present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    serde::de::IgnoredAny::deserialize(d).map(|_| true)
}

#[derive(Debug)]
struct ResourceServerIdentity {
    id: String,
    uses_network: bool,
    approval_tag: String,
}

/// Safe directory metadata for actually negotiated, opted-in servers only.
#[derive(Clone, Debug)]
pub struct McpResourceServer(Arc<ResourceServerIdentity>);

impl McpResourceServer {
    pub fn server_id(&self) -> &str {
        &self.0.id
    }

    pub fn uses_network(&self) -> bool {
        self.0.uses_network
    }

    pub fn transport_name(&self) -> &'static str {
        if self.uses_network() {
            "streamable_http"
        } else {
            "stdio"
        }
    }
}

pub(super) struct ResourceDirectory {
    server: McpResourceServer,
    leases: BTreeMap<String, Arc<Lease>>,
}

impl ResourceDirectory {
    pub(super) fn new(id: String, uses_network: bool) -> Result<Self, McpError> {
        Ok(Self {
            server: McpResourceServer(Arc::new(ResourceServerIdentity {
                id,
                uses_network,
                approval_tag: nonce("a_")?,
            })),
            leases: BTreeMap::new(),
        })
    }
}

struct Lease {
    id: String,
    uri: String,
    text_candidate: bool,
    approval_tag: String,
}

#[derive(Clone)]
enum Operation {
    List,
    Read(Arc<Lease>),
}

/// No public construction, URI access, serialization or Debug. The host
/// approves one exact operation and carries this ticket into its worker.
#[derive(Clone)]
pub struct McpResourceRequest {
    server: McpResourceServer,
    operation: Operation,
    approval_tag: String,
}

impl McpResourceRequest {
    pub fn server_id(&self) -> &str {
        self.server.server_id()
    }

    pub fn uses_network(&self) -> bool {
        self.server.uses_network()
    }

    pub fn transport_name(&self) -> &'static str {
        self.server.transport_name()
    }

    pub fn approval_tag(&self) -> &str {
        &self.approval_tag
    }
}

impl McpSession {
    /// Passive projection. This never discovers, opens or uses a connection.
    pub fn resource_servers(&self) -> Vec<McpResourceServer> {
        let state = self.0.state.lock().unwrap();
        state
            .resources
            .values()
            .filter(|row| {
                state
                    .connections
                    .get(row.server.server_id())
                    .is_some_and(|connection| connection.is_open())
            })
            .map(|row| row.server.clone())
            .collect()
    }

    pub fn resolve_resource_list(&self, server: &str) -> Option<McpResourceRequest> {
        let state = self.0.state.lock().unwrap();
        let directory = state.resources.get(server)?;
        if self.0.stopped.is_cancelled() || !state.connections.get(server)?.is_open() {
            return None;
        }
        Some(McpResourceRequest {
            server: directory.server.clone(),
            operation: Operation::List,
            approval_tag: directory.server.0.approval_tag.clone(),
        })
    }

    pub fn resolve_resource_read(
        &self,
        server: &str,
        resource_id: &str,
    ) -> Option<McpResourceRequest> {
        if !is_resource_id(resource_id) {
            return None;
        }
        let state = self.0.state.lock().unwrap();
        let directory = state.resources.get(server)?;
        if self.0.stopped.is_cancelled() || !state.connections.get(server)?.is_open() {
            return None;
        }
        let lease = directory.leases.get(resource_id)?;
        lease.text_candidate.then_some(())?;
        Some(McpResourceRequest {
            server: directory.server.clone(),
            operation: Operation::Read(lease.clone()),
            approval_tag: lease.approval_tag.clone(),
        })
    }

    /// Application host only: execute after approval of the exact opaque ticket.
    /// Same owner, epoch, operation and current resource lease are checked again.
    pub async fn execute_resource(
        &self,
        request: &McpResourceRequest,
        cancellation: &TurnCancellation,
    ) -> ToolResult {
        let deadline = Instant::now() + CALL_TIMEOUT;
        let _operation = tokio::select! {
            biased;
            _ = self.0.stopped.cancelled() => return McpError::Stopped.tool_failure(false, false),
            _ = cancellation.cancelled() => return McpError::Cancelled.tool_failure(false, false),
            _ = tokio::time::sleep_until(deadline) => return McpError::Timeout.tool_failure(false, false),
            guard = self.0.operation.lock() => guard,
        };
        let Some(connection) = self.resource_connection(&self.0.state.lock().unwrap(), request)
        else {
            return McpError::StaleResource.tool_failure(false, false);
        };
        let mut flight = InFlight {
            inner: &self.0,
            server: request.server_id(),
            connection,
            finished: false,
        };
        let wire = ResourceWire {
            stopped: &self.0.stopped,
            cancelled: cancellation,
            deadline,
        };
        let mut started = false;
        let prepared = match &request.operation {
            Operation::List => wire.list(&flight, &mut started).await,
            Operation::Read(lease) => wire.read(&flight, lease, &mut started).await,
        };
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(failure) => return failure.error.tool_failure(started, failure.unconfirmed),
        };
        let mut state = self.0.state.lock().unwrap();
        if self.0.stopped.is_cancelled() {
            return McpError::Stopped.tool_failure(started, false);
        }
        if cancellation.is_cancelled() {
            return McpError::Cancelled.tool_failure(started, false);
        }
        if Instant::now() >= deadline {
            return McpError::Timeout.tool_failure(started, false);
        }
        if self.resource_connection(&state, request).is_none() {
            return McpError::StaleResource.tool_failure(started, false);
        }
        match prepared {
            Prepared::List { output, leases } => {
                // The operation lock excludes another reader/relister. Replacing
                // the map atomically expires all older list handles for this peer.
                state
                    .resources
                    .get_mut(request.server_id())
                    .expect("validated resource owner")
                    .leases = leases;
                flight.complete();
                ToolResult::success(output)
            }
            Prepared::Read(output) => {
                flight.complete();
                ToolResult::success(output)
            }
        }
    }

    fn resource_connection(
        &self,
        state: &State,
        request: &McpResourceRequest,
    ) -> Option<Arc<Connection>> {
        if self.0.stopped.is_cancelled() {
            return None;
        }
        let directory = state.resources.get(request.server_id())?;
        if !Arc::ptr_eq(&request.server.0, &directory.server.0) {
            return None;
        }
        if let Operation::Read(lease) = &request.operation
            && !directory
                .leases
                .get(&lease.id)
                .is_some_and(|current| Arc::ptr_eq(lease, current))
        {
            return None;
        }
        state
            .connections
            .get(request.server_id())
            .filter(|connection| connection.is_open())
            .cloned()
    }
}

struct ResourceWire<'a> {
    stopped: &'a TurnCancellation,
    cancelled: &'a TurnCancellation,
    deadline: Instant,
}

struct Failure {
    error: McpError,
    unconfirmed: bool,
}

impl From<McpError> for Failure {
    fn from(error: McpError) -> Self {
        Self {
            error,
            unconfirmed: false,
        }
    }
}

enum Prepared {
    List {
        output: String,
        leases: BTreeMap<String, Arc<Lease>>,
    },
    Read(String),
}

impl ResourceWire<'_> {
    async fn exchange<T, F, Fut>(
        &self,
        flight: &InFlight<'_>,
        started: &mut bool,
        send: F,
    ) -> Result<T, Failure>
    where
        F: FnOnce(rmcp::model::RequestId) -> Fut,
        Fut: Future<Output = Result<T, McpError>>,
    {
        if self.stopped.is_cancelled() {
            return Err(McpError::Stopped.into());
        }
        if self.cancelled.is_cancelled() {
            return Err(McpError::Cancelled.into());
        }
        if Instant::now() >= self.deadline {
            return Err(McpError::Timeout.into());
        }
        let connection = &flight.connection;
        let id = connection.call_id();
        if !connection.begin_call(id.clone()) {
            return Err(McpError::Stopped.into());
        }
        let result = tokio::select! {
            biased;
            _ = self.stopped.cancelled() => Err(McpError::Stopped),
            _ = self.cancelled.cancelled() => Err(McpError::Cancelled),
            _ = tokio::time::sleep_until(self.deadline) => Err(McpError::Timeout),
            result = send(id) => result,
        };
        match result {
            Ok(value) => {
                *started = true;
                connection.finish_call();
                Ok(value)
            }
            Err(error) => {
                let sent = connection.call_dispatched();
                *started |= sent;
                if !matches!(
                    error,
                    McpError::Cancelled | McpError::Timeout | McpError::Stopped
                ) {
                    connection.finish_call();
                }
                Err(Failure {
                    error,
                    unconfirmed: sent,
                })
            }
        }
    }

    async fn list(&self, flight: &InFlight<'_>, started: &mut bool) -> Result<Prepared, Failure> {
        let mut cursor: Option<String> = None;
        let mut cursors = BTreeSet::new();
        let mut uris = BTreeSet::new();
        let mut bytes: usize = 0;
        let mut leases = BTreeMap::new();
        let mut resources = Vec::new();
        let mut truncated = false;
        'pages: for page_index in 0..MAX_LIST_PAGES {
            let limit = MAX_LIST_BYTES.saturating_sub(bytes).min(MAX_PAGE_BYTES);
            if limit == 0 {
                truncated = true;
                break;
            }
            let (page, read) = self
                .exchange(flight, started, |id| {
                    flight.connection.list_resources(id, cursor.take(), limit)
                })
                .await?;
            bytes += read;
            for item in page.resources {
                if resources.len() == MAX_ENTRIES {
                    truncated = true;
                    break 'pages;
                }
                if !valid_resource_uri(&item.uri) || !uris.insert(item.uri.clone()) {
                    return Err(McpError::Catalog.into());
                }
                let id = nonce("r_")?;
                let mime = item.mime_type.as_deref().and_then(safe_mime);
                let text_candidate = item.mime_type.is_none() || mime.is_some_and(is_textual);
                resources.push(ResourceRow {
                    id: id.clone(),
                    name: safe_name(&item.name, &item.uri).map(str::to_owned),
                    mime_type: mime.map(str::to_owned),
                    readable: text_candidate,
                });
                let lease = Arc::new(Lease {
                    id: id.clone(),
                    uri: item.uri,
                    text_candidate,
                    approval_tag: nonce("a_")?,
                });
                if leases.insert(id, lease).is_some() {
                    // Extremely unlikely, but a collision is never an identity alias.
                    return Err(McpError::Catalog.into());
                }
            }
            match page.next_cursor {
                None => break,
                Some(next)
                    if !next.is_empty()
                        && next.len() <= MAX_CURSOR_BYTES
                        && !next.chars().any(char::is_control)
                        && cursors.insert(next.clone()) =>
                {
                    if page_index + 1 == MAX_LIST_PAGES || resources.len() == MAX_ENTRIES {
                        truncated = true;
                        break;
                    }
                    cursor = Some(next);
                }
                _ => return Err(McpError::Catalog.into()),
            }
        }
        let output = project(&ResourceList {
            resources,
            truncated,
        })?;
        Ok(Prepared::List { output, leases })
    }

    async fn read(
        &self,
        flight: &InFlight<'_>,
        lease: &Lease,
        started: &mut bool,
    ) -> Result<Prepared, Failure> {
        let (mut page, _) = self
            .exchange(flight, started, |id| {
                flight
                    .connection
                    .read_resource(id, lease.uri.clone(), MAX_PAGE_BYTES)
            })
            .await?;
        if page.contents.len() != 1
            || page
                .result_type
                .as_deref()
                .is_some_and(|kind| kind != "complete")
        {
            return Err(McpError::UnsupportedOutput.into());
        }
        let content = page.contents.pop().expect("one matching resource item");
        if content.uri != lease.uri {
            return Err(McpError::Protocol.into());
        }
        let mime_type = match content.mime_type.as_deref() {
            None => None,
            Some(mime) => Some(
                safe_mime(mime)
                    .filter(|mime| is_textual(mime))
                    .ok_or(McpError::UnsupportedOutput)?,
            ),
        };
        let text = content
            .text
            .filter(|_| !content.blob)
            .ok_or(McpError::UnsupportedOutput)?;
        let output = project(&ResourceRead {
            id: &lease.id,
            text: &text,
            mime_type,
        })?;
        Ok(Prepared::Read(output))
    }
}

#[derive(Serialize)]
struct ResourceRow {
    id: String,
    readable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mime_type: Option<String>,
}

#[derive(Serialize)]
struct ResourceList {
    resources: Vec<ResourceRow>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    truncated: bool,
}

#[derive(Serialize)]
struct ResourceRead<'a> {
    id: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    mime_type: Option<&'a str>,
}

fn project(value: &impl Serialize) -> Result<String, McpError> {
    let output = serde_json::to_string(value).map_err(|_| McpError::UnsupportedOutput)?;
    if output.len() > MAX_OUTPUT_BYTES {
        return Err(McpError::OutputTooLarge);
    }
    Ok(output)
}

fn nonce(prefix: &str) -> Result<String, McpError> {
    use std::fmt::Write;
    let mut random = [0u8; 16];
    SystemRandom::new()
        .fill(&mut random)
        .map_err(|_| McpError::Unavailable)?;
    let mut value = String::with_capacity(prefix.len() + random.len() * 2);
    value.push_str(prefix);
    for byte in random {
        write!(&mut value, "{byte:02x}").expect("writing hex to String cannot fail");
    }
    Ok(value)
}

fn is_resource_id(value: &str) -> bool {
    value.strip_prefix("r_").is_some_and(|id| {
        id.len() == 32
            && id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    })
}

fn valid_resource_uri(value: &str) -> bool {
    value.len() <= MAX_URI_BYTES
        && !value
            .chars()
            .any(|ch| ch.is_control() || ch.is_whitespace() || matches!(ch, '{' | '}' | '\\'))
        && url::Url::parse(value).is_ok()
}

fn safe_name<'a>(value: &'a str, uri: &str) -> Option<&'a str> {
    let value = value.trim();
    (!value.is_empty()
        && value.len() <= 96
        && value
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, ' ' | '_' | '-' | '.' | '(' | ')'))
        && !value.contains(uri))
    .then_some(value)
}

fn safe_mime(value: &str) -> Option<&str> {
    let (kind, subtype) = value.split_once('/')?;
    let token = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".+-_".contains(&byte))
    };
    (value.len() <= 64 && token(kind) && token(subtype)).then_some(value)
}

fn is_textual(mime: &str) -> bool {
    let Some((kind, subtype)) = mime.split_once('/') else {
        return false;
    };
    kind.eq_ignore_ascii_case("text")
        || (kind.eq_ignore_ascii_case("application")
            && (subtype.eq_ignore_ascii_case("json")
                || subtype.eq_ignore_ascii_case("xml")
                || subtype.to_ascii_lowercase().ends_with("+json")
                || subtype.to_ascii_lowercase().ends_with("+xml")))
}
